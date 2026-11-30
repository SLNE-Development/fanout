//! Tauri commands that talk to the Fanout Hub. Every request goes through here so the bearer token never
//! reaches JavaScript and the webview needs no CORS access to the Hub.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use fanout_connect::upload as hub_upload;
use futures_util::StreamExt;
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::AsyncWriteExt;

use crate::engine::{EngineState, PathGate, Trust};
use crate::error::{AppError, AppResult};
use crate::session::{self, Session};

const API_TIMEOUT: Duration = Duration::from_secs(60);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(120);

pub struct AppState {
    client: reqwest::Client,
    session: Mutex<Option<Session>>,
    /// Whether the credential store has been consulted since start.
    loaded: AtomicBool,
    uploads: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl AppState {
    pub fn new() -> reqwest::Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!("FanoutStudio/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self { client, session: Mutex::new(None), loaded: AtomicBool::new(false), uploads: Mutex::new(HashMap::new()) })
    }

    fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn current(&self) -> AppResult<Option<Session>> {
        if !self.loaded.swap(true, Ordering::SeqCst) {
            match session::load() {
                Ok(stored) => {
                    let mut guard = self.lock();
                    if guard.is_none() {
                        *guard = stored;
                    }
                }
                Err(err) => {
                    self.loaded.store(false, Ordering::SeqCst);
                    return Err(err);
                }
            }
        }
        Ok(self.lock().clone())
    }

    fn require(&self) -> AppResult<Session> {
        self.current()?.ok_or_else(AppError::no_session)
    }

    /// Forgets the session in memory and in the credential store (token rejected or logout).
    fn forget(&self) {
        *self.lock() = None;
        self.loaded.store(true, Ordering::SeqCst);
        let _ = session::clear();
    }

    fn cancel_flag(&self, id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.uploads.lock().unwrap_or_else(|p| p.into_inner()).insert(id.to_owned(), flag.clone());
        flag
    }

    fn drop_flag(&self, id: &str) {
        self.uploads.lock().unwrap_or_else(|p| p.into_inner()).remove(id);
    }
}

#[derive(Serialize)]
pub struct ApiResponse {
    status: u16,
    body: Value,
}

#[derive(Serialize)]
pub struct SessionInfo {
    hub_url: String,
    me: Value,
}

#[derive(Clone, Serialize)]
struct UploadProgress<'a> {
    upload_id: &'a str,
    sent: u64,
    total: u64,
}

fn parse_body(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(bytes).into_owned()))
}

/// Only relative Hub API paths are allowed through the proxy.
fn check_api_path(path: &str) -> AppResult<()> {
    let ok = path.starts_with("/api/") && !path.contains("..") && !path.contains('#') && !path.chars().any(char::is_whitespace);
    if ok { Ok(()) } else { Err(AppError::invalid("Ungültiger API-Pfad.")) }
}

fn parse_method(method: &str) -> AppResult<Method> {
    match method.to_ascii_uppercase().as_str() {
        "GET" => Ok(Method::GET),
        "POST" => Ok(Method::POST),
        "PUT" => Ok(Method::PUT),
        "PATCH" => Ok(Method::PATCH),
        "DELETE" => Ok(Method::DELETE),
        _ => Err(AppError::invalid("Nicht unterstützte HTTP-Methode.")),
    }
}

fn content_type_for(path: &Path) -> String {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    let known = match ext.as_str() {
        "mp4" | "m4v" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "webm" => Some("video/webm"),
        "vtt" => Some("text/vtt"),
        "srt" => Some("application/x-subrip"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "otf" => Some("font/otf"),
        "ttf" => Some("font/ttf"),
        "woff" => Some("font/woff"),
        "woff2" => Some("font/woff2"),
        _ => None,
    };
    known
        .map(str::to_owned)
        .unwrap_or_else(|| mime_guess::from_path(path).first_raw().unwrap_or("application/octet-stream").to_owned())
}

/// Sends a GET to the Hub and returns the successful response, turning errors into `AppError`.
async fn get_ok(state: &AppState, session: &Session, path: &str) -> AppResult<reqwest::Response> {
    check_api_path(path)?;
    let resp = state.client.get(format!("{}{}", session.hub_url, path)).bearer_auth(&session.token).send().await?;
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    if status == StatusCode::UNAUTHORIZED {
        state.forget();
    }
    let bytes = resp.bytes().await.unwrap_or_default();
    Err(AppError::from_hub(status.as_u16(), &parse_body(&bytes)))
}

async fn download_to(state: &AppState, path: &str, target: &Path) -> AppResult<u64> {
    let session = state.require()?;
    let resp = get_ok(state, &session, path).await?;
    if let Some(dir) = target.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let partial = PathBuf::from(format!("{}.part", target.display()));
    let result: AppResult<u64> = async {
        let mut file = tokio::fs::File::create(&partial).await?;
        let mut stream = resp.bytes_stream();
        let mut written = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            file.write_all(&chunk).await?;
            written += chunk.len() as u64;
        }
        file.flush().await?;
        drop(file);
        if tokio::fs::try_exists(target).await.unwrap_or(false) {
            tokio::fs::remove_file(target).await?;
        }
        tokio::fs::rename(&partial, target).await?;
        Ok(written)
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&partial).await;
    }
    result
}

/// Checks whether a Hub answers at the given address (`GET /health`, no auth).
#[tauri::command]
pub async fn hub_probe(state: State<'_, AppState>, hub_url: String) -> AppResult<Value> {
    let base = session::normalize_hub_url(&hub_url)?;
    let resp = state.client.get(format!("{base}/health")).timeout(Duration::from_secs(5)).send().await?;
    let status = resp.status();
    let body = parse_body(&resp.bytes().await.unwrap_or_default());
    let ok = status.is_success() && body.get("status").and_then(Value::as_str) == Some("ok");
    Ok(json!({ "hub_url": base, "ok": ok, "status": status.as_u16() }))
}

#[tauri::command]
pub async fn login(
    state: State<'_, AppState>,
    hub_url: String,
    email: String,
    password: String,
    remember: Option<bool>,
) -> AppResult<Value> {
    let base = session::normalize_hub_url(&hub_url)?;
    let resp = state
        .client
        .post(format!("{base}/api/auth/login"))
        .timeout(API_TIMEOUT)
        .json(&json!({ "email": email.trim(), "password": password }))
        .send()
        .await?;
    let status = resp.status();
    let body = parse_body(&resp.bytes().await?);
    if !status.is_success() {
        return Err(AppError::from_hub(status.as_u16(), &body));
    }
    let token = body.get("token").and_then(Value::as_str).filter(|t| !t.is_empty());
    let (Some(token), Some(user)) = (token, body.get("user")) else {
        return Err(AppError::new("internal", "Unerwartete Antwort des Hubs bei der Anmeldung."));
    };
    let new_session = Session { hub_url: base, token: token.to_owned() };
    if remember.unwrap_or(true) {
        session::store(&new_session)?;
    } else {
        session::clear()?;
    }
    *state.lock() = Some(new_session);
    state.loaded.store(true, Ordering::SeqCst);
    Ok(user.clone())
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> AppResult<()> {
    let current = state.current().ok().flatten();
    if let Some(s) = current {
        // Best effort: the local session is dropped even if the Hub is unreachable.
        let _ = state
            .client
            .post(format!("{}/api/auth/logout", s.hub_url))
            .bearer_auth(&s.token)
            .timeout(Duration::from_secs(5))
            .send()
            .await;
    }
    *state.lock() = None;
    state.loaded.store(true, Ordering::SeqCst);
    session::clear()
}

/// Returns the stored session with a fresh `Me`, or `None` if there is none or the token was rejected.
#[tauri::command]
pub async fn session(state: State<'_, AppState>) -> AppResult<Option<SessionInfo>> {
    let Some(s) = state.current()? else {
        return Ok(None);
    };
    let resp = state.client.get(format!("{}/api/me", s.hub_url)).bearer_auth(&s.token).timeout(API_TIMEOUT).send().await?;
    let status = resp.status();
    let body = parse_body(&resp.bytes().await?);
    if status == StatusCode::UNAUTHORIZED {
        state.forget();
        return Ok(None);
    }
    if !status.is_success() {
        return Err(AppError::from_hub(status.as_u16(), &body));
    }
    Ok(Some(SessionInfo { hub_url: s.hub_url, me: body }))
}

/// Generic JSON proxy: adds the bearer token and returns status and parsed body (errors included).
#[tauri::command]
pub async fn api(state: State<'_, AppState>, method: String, path: String, body: Option<Value>) -> AppResult<ApiResponse> {
    check_api_path(&path)?;
    let method = parse_method(&method)?;
    let s = state.require()?;
    let mut req = state.client.request(method, format!("{}{}", s.hub_url, path)).bearer_auth(&s.token).timeout(API_TIMEOUT);
    if let Some(body) = body.filter(|b| !b.is_null()) {
        req = req.json(&body);
    }
    let resp = req.send().await?;
    let status = resp.status();
    let body = parse_body(&resp.bytes().await?);
    if status == StatusCode::UNAUTHORIZED {
        state.forget();
    }
    Ok(ApiResponse { status: status.as_u16(), body })
}

/// Raw bytes of a Hub resource (media previews, asset content). Arrives in JS as an `ArrayBuffer`.
#[tauri::command]
pub async fn api_bytes(state: State<'_, AppState>, path: String) -> AppResult<tauri::ipc::Response> {
    let s = state.require()?;
    let resp = get_ok(&state, &s, &path).await?;
    let bytes = resp.bytes().await?;
    Ok(tauri::ipc::Response::new(bytes.to_vec()))
}

/// Uploads a local file as post media or asset, emitting `upload-progress` events. Uses the Hub's chunked upload
/// sessions (8 MiB parts, each its own request with retries), so proxies with request timeouts or size limits
/// cannot cut large videos; Hubs without sessions get the whole file in one request as before.
#[tauri::command]
pub async fn upload(
    app: AppHandle,
    state: State<'_, AppState>,
    upload_id: String,
    kind: String,
    file_path: String,
    query: Option<HashMap<String, String>>,
) -> AppResult<ApiResponse> {
    let kind = match kind.as_str() {
        "media" => hub_upload::Kind::Media,
        "asset" => hub_upload::Kind::Asset,
        _ => return Err(AppError::invalid("Unbekanntes Upload-Ziel.")),
    };
    let s = state.require()?;
    crate::engine::plain_local_path(&file_path)?;
    let path = PathBuf::from(&file_path);
    let meta = tokio::fs::metadata(&path).await?;
    if !meta.is_file() {
        return Err(AppError::invalid("Das ist keine Datei."));
    }
    let total = meta.len();

    let mut query = query.unwrap_or_default();
    let filename = query
        .remove("filename")
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| path.file_name().and_then(|n| n.to_str()).unwrap_or("upload").to_owned());
    let mut params: Vec<(String, String)> = query.into_iter().filter(|(_, v)| !v.is_empty()).collect();
    params.sort();
    let spec = hub_upload::Upload { kind, path: &path, filename, content_type: content_type_for(&path), params };

    let cancel = state.cancel_flag(&upload_id);
    let progress_app = app.clone();
    let progress_id = upload_id.clone();
    let last_emit = Mutex::new(Instant::now() - PROGRESS_INTERVAL);
    let progress: hub_upload::Progress = Arc::new(move |sent, total| {
        let mut last = last_emit.lock().unwrap_or_else(|p| p.into_inner());
        if sent >= total || last.elapsed() >= PROGRESS_INTERVAL {
            *last = Instant::now();
            let _ = progress_app.emit("upload-progress", UploadProgress { upload_id: &progress_id, sent, total });
        }
    });
    let result = hub_upload::upload(
        &state.client,
        &s.hub_url,
        &hub_upload::StaticToken(s.token.clone()),
        &spec,
        &hub_upload::Options::default(),
        progress,
        cancel,
    )
    .await;
    state.drop_flag(&upload_id);
    let reply = match result {
        Ok(reply) => reply,
        Err(hub_upload::UploadError::Canceled) => return Err(AppError::new("canceled", "Upload abgebrochen.")),
        Err(hub_upload::UploadError::Io(err)) => return Err(err.into()),
        Err(err @ hub_upload::UploadError::Network(_)) => return Err(AppError::new("network", err.to_string())),
    };
    if reply.status == StatusCode::UNAUTHORIZED.as_u16() {
        state.forget();
    }
    let _ = app.emit("upload-progress", UploadProgress { upload_id: &upload_id, sent: total, total });
    Ok(ApiResponse { status: reply.status, body: reply.body })
}

#[tauri::command]
pub fn cancel_upload(state: State<'_, AppState>, upload_id: String) {
    if let Some(flag) = state.uploads.lock().unwrap_or_else(|p| p.into_inner()).get(&upload_id) {
        flag.store(true, Ordering::SeqCst);
    }
}

/// Streams a Hub resource into a file the user picked in a save dialog. Returns the number of bytes.
#[tauri::command]
pub async fn save_download(state: State<'_, AppState>, path: String, target_file: String) -> AppResult<u64> {
    let target = PathBuf::from(target_file);
    if target.file_name().is_none() {
        return Err(AppError::invalid("Ungültiger Zielpfad."));
    }
    download_to(&state, &path, &target).await
}

/// Downloads a Hub resource once into the app cache (e.g. a post's video for the preview player) and
/// returns the local path, which the asset protocol may serve.
#[tauri::command]
pub async fn cache_media(app: AppHandle, state: State<'_, AppState>, path: String, cache_key: String) -> AppResult<String> {
    let key: String = cache_key.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).collect();
    if key.is_empty() || key.starts_with('.') {
        return Err(AppError::invalid("Ungültiger Cache-Schlüssel."));
    }
    let dir = crate::engine::media_cache(&app, crate::engine::HUB_DOWNLOADS)?;
    let target = dir.join(&key);
    let cached = tokio::fs::metadata(&target).await.map(|m| m.is_file() && m.len() > 0).unwrap_or(false);
    if !cached {
        download_to(&state, &path, &target).await?;
    }
    app.asset_protocol_scope().allow_file(&target)?;
    Ok(target.to_string_lossy().into_owned())
}

/// Lets the webview read a local file (video preview, metadata, cover frames, editor sources).
///
/// `trusted`: a file the user picked or dropped on this computer - it only has to be a plain local path.
/// `restricted` (the default): a path that came from a project of the Hub or an agent - it must also lie in an
/// allowed media folder, the Fanout cache or be a file the user picked (same gate as the media engine), so a
/// shared project cannot expose arbitrary files to the webview.
#[tauri::command]
pub async fn register_local_file(app: AppHandle, engine: State<'_, EngineState>, path: String, trust: Option<Trust>) -> AppResult<()> {
    PathGate::new(&app, &engine, trust.unwrap_or_default())?.check(&path)?;
    let meta = tokio::fs::metadata(&path).await?;
    if !meta.is_file() {
        return Err(AppError::invalid("Das ist keine Datei."));
    }
    app.asset_protocol_scope().allow_file(&path)?;
    Ok(())
}

/// Size of a local file in bytes (shown before an upload starts).
#[tauri::command]
pub async fn file_size(path: String) -> AppResult<u64> {
    crate::engine::plain_local_path(&path)?;
    Ok(tokio::fs::metadata(&path).await?.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_paths_are_restricted() {
        assert!(check_api_path("/api/posts?status=draft").is_ok());
        assert!(check_api_path("/health").is_err());
        assert!(check_api_path("/api/../admin").is_err());
        assert!(check_api_path("https://evil.example/api/").is_err());
    }

    #[test]
    fn guesses_content_types() {
        assert_eq!(content_type_for(Path::new("a/clip.MOV")), "video/quicktime");
        assert_eq!(content_type_for(Path::new("de.vtt")), "text/vtt");
        assert_eq!(content_type_for(Path::new("cover.png")), "image/png");
    }
}
