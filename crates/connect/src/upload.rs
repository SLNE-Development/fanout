//! Uploads a local file to the Fanout Hub (Studio and CLI share this).
//!
//! The Hub's upload sessions (`POST /api/uploads`, see docs/api.md) split a file into parts of a few MiB, each its
//! own short request. That keeps every request well below proxy read timeouts (Traefik v3: 60 s) and size limits
//! (Cloudflare: 100 MB), and a failed part is simply sent again: network errors, `5xx`, `408` and `429` are
//! retried with exponential backoff; before a retry the session state (`GET /api/uploads/{id}`) tells whether
//! the part arrived after all. A Hub without upload sessions (`404`/`405` on `POST /api/uploads`) gets the
//! whole file in one request, as before.

use std::future::Future;
use std::io::SeekFrom;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE};
use reqwest::{Method, StatusCode};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

/// Bytes per progress step inside one request.
const STREAM_CHUNK: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Post media (`POST /api/media`): video, cover, subtitles.
    Media,
    /// Asset library (`POST /api/assets`).
    Asset,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Media => "media",
            Kind::Asset => "asset",
        }
    }

    fn single_endpoint(self) -> &'static str {
        match self {
            Kind::Media => "/api/media",
            Kind::Asset => "/api/assets",
        }
    }
}

/// What to upload.
pub struct Upload<'a> {
    pub kind: Kind,
    pub path: &'a Path,
    pub filename: String,
    pub content_type: String,
    /// Metadata as the single-request endpoints take it as query parameters: `duration_ms`, `width`, `height`,
    /// `folder_id`, `tags` (comma-separated), `license_note`. Empty values are left out.
    pub params: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Bytes per part (the Hub accepts 5–16 MiB).
    pub part_size: u64,
    /// Attempts per request (part, session, completion) before giving up.
    pub attempts: u32,
    /// Timeout of each part request (and of the session calls).
    pub part_timeout: Duration,
    /// Timeout of the completion request (joins the parts, may probe the file).
    pub complete_timeout: Duration,
    /// Wait before the first retry; doubles with every further attempt (at most 30 s).
    pub backoff: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            part_size: 8 * 1024 * 1024,
            attempts: 5,
            part_timeout: Duration::from_secs(120),
            complete_timeout: Duration::from_secs(300),
            backoff: Duration::from_secs(1),
        }
    }
}

/// The Hub's answer to the upload (the created media/asset on success, its error body otherwise).
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

impl Reply {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Debug)]
pub enum UploadError {
    Canceled,
    Io(std::io::Error),
    /// The Hub could not be reached (after all retries).
    Network(String),
}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UploadError::Canceled => f.write_str("Upload abgebrochen."),
            UploadError::Io(e) => write!(f, "Die Datei konnte nicht gelesen werden: {e}"),
            UploadError::Network(e) => write!(f, "Der Hub ist nicht erreichbar: {e}"),
        }
    }
}

impl std::error::Error for UploadError {}

impl From<std::io::Error> for UploadError {
    fn from(e: std::io::Error) -> Self {
        UploadError::Io(e)
    }
}

/// Bearer token for the Hub. `refresh` gets one chance after a `401` (CLI OAuth logins); return `false` when
/// there is nothing to refresh.
pub trait Auth: Send + Sync {
    fn token(&self) -> impl Future<Output = Option<String>> + Send;
    fn refresh(&self) -> impl Future<Output = bool> + Send;
}

/// A fixed token (the Studio's login).
pub struct StaticToken(pub String);

impl Auth for StaticToken {
    async fn token(&self) -> Option<String> {
        Some(self.0.clone())
    }

    async fn refresh(&self) -> bool {
        false
    }
}

pub type Progress = Arc<dyn Fn(u64, u64) + Send + Sync>;

struct Ctx<'a, A: Auth> {
    http: &'a reqwest::Client,
    hub: String,
    auth: &'a A,
    opts: &'a Options,
    cancel: Arc<AtomicBool>,
}

/// One HTTP attempt's outcome.
enum Sent {
    Reply(Reply),
    /// Transport error (connection, timeout); retryable.
    Failed(String),
}

fn parse_body(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(bytes).into_owned()))
}

fn retryable(status: u16) -> bool {
    status >= 500 || status == 408 || status == 429
}

/// Session JSON from the single-request query parameters.
fn session_body(upload: &Upload<'_>, size: u64, part_size: u64) -> Value {
    let mut body = Map::new();
    body.insert("kind".into(), json!(upload.kind.as_str()));
    body.insert("filename".into(), json!(upload.filename));
    body.insert("content_type".into(), json!(upload.content_type));
    body.insert("size".into(), json!(size));
    body.insert("part_size".into(), json!(part_size));
    for (key, value) in upload
        .params
        .iter()
        .filter(|(k, v)| !v.trim().is_empty() && k != "filename")
    {
        let value = match key.as_str() {
            "duration_ms" | "width" | "height" => match value.trim().parse::<i64>() {
                Ok(n) => json!(n),
                Err(_) => continue,
            },
            "tags" => json!(
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
            ),
            _ => json!(value),
        };
        body.insert(key.clone(), value);
    }
    Value::Object(body)
}

impl<A: Auth> Ctx<'_, A> {
    fn canceled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    async fn send_once(
        &self,
        method: Method,
        path: &str,
        timeout: Duration,
        body: Option<RequestBody>,
    ) -> Sent {
        let mut refreshed = false;
        loop {
            let mut req = self
                .http
                .request(method.clone(), format!("{}{}", self.hub, path))
                .timeout(timeout);
            if let Some(token) = self.auth.token().await {
                req = req.bearer_auth(token);
            }
            req = match &body {
                None => req,
                Some(RequestBody::Json(v)) => req.json(v),
                Some(RequestBody::Part {
                    bytes,
                    done,
                    progress,
                    total,
                }) => {
                    let stream = part_stream(
                        bytes.clone(),
                        done.clone(),
                        progress.clone(),
                        *total,
                        self.cancel.clone(),
                    );
                    req.header(CONTENT_TYPE, "application/octet-stream")
                        .header(CONTENT_LENGTH, bytes.len())
                        .body(reqwest::Body::wrap_stream(stream))
                }
            };
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => return Sent::Failed(e.to_string()),
            };
            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED && !refreshed && self.auth.refresh().await {
                refreshed = true;
                continue;
            }
            return match resp.bytes().await {
                Ok(bytes) => Sent::Reply(Reply {
                    status: status.as_u16(),
                    body: parse_body(&bytes),
                }),
                Err(e) => Sent::Failed(e.to_string()),
            };
        }
    }

    /// Waits before attempt `attempt` (2, 3, …); `Err` when canceled meanwhile.
    async fn backoff(&self, attempt: u32) -> Result<(), UploadError> {
        let wait = self
            .opts
            .backoff
            .saturating_mul(1 << (attempt - 2).min(5))
            .min(Duration::from_secs(30));
        let step = Duration::from_millis(50);
        let mut waited = Duration::ZERO;
        while waited < wait {
            if self.canceled() {
                return Err(UploadError::Canceled);
            }
            let next = step.min(wait - waited);
            tokio::time::sleep(next).await;
            waited += next;
        }
        Ok(())
    }

    /// A request with retries. Gives the last reply (also a retryable error status) or a network error.
    async fn send(
        &self,
        method: Method,
        path: &str,
        timeout: Duration,
        body: Option<Value>,
    ) -> Result<Reply, UploadError> {
        let mut last = String::new();
        for attempt in 1..=self.opts.attempts.max(1) {
            if attempt > 1 {
                self.backoff(attempt).await?;
            }
            if self.canceled() {
                return Err(UploadError::Canceled);
            }
            match self
                .send_once(
                    method.clone(),
                    path,
                    timeout,
                    body.clone().map(RequestBody::Json),
                )
                .await
            {
                Sent::Reply(r) if retryable(r.status) && attempt < self.opts.attempts => {
                    last = format!("HTTP {}", r.status)
                }
                Sent::Reply(r) => return Ok(r),
                Sent::Failed(e) => last = e,
            }
        }
        Err(UploadError::Network(last))
    }

    async fn abort(&self, id: &str) {
        let _ = self
            .send_once(
                Method::DELETE,
                &format!("/api/uploads/{id}"),
                Duration::from_secs(10),
                None,
            )
            .await;
    }
}

enum RequestBody {
    Json(Value),
    Part {
        bytes: Bytes,
        done: Arc<AtomicU64>,
        progress: Progress,
        total: u64,
    },
}

/// The part as a stream of small chunks, reporting progress (`done` = bytes of earlier parts) and stopping
/// when the upload is canceled.
fn part_stream(
    bytes: Bytes,
    done: Arc<AtomicU64>,
    progress: Progress,
    total: u64,
    cancel: Arc<AtomicBool>,
) -> impl futures_util::Stream<Item = std::io::Result<Bytes>> + Send + 'static {
    let len = bytes.len();
    let mut sent = 0u64;
    let base = done.load(Ordering::SeqCst);
    futures_util::stream::iter((0..len).step_by(STREAM_CHUNK)).map(move |offset| {
        if cancel.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("Upload abgebrochen"));
        }
        let chunk = bytes.slice(offset..(offset + STREAM_CHUNK).min(len));
        sent += chunk.len() as u64;
        // Monotonic: a retried part does not move the bar backwards.
        let now = base + sent;
        if now > done.load(Ordering::SeqCst) {
            progress(now.min(total), total);
        }
        Ok(chunk)
    })
}

async fn read_part(file: &mut tokio::fs::File, offset: u64, len: usize) -> std::io::Result<Bytes> {
    file.seek(SeekFrom::Start(offset)).await?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf).await?;
    Ok(Bytes::from(buf))
}

fn present_parts(session: &Value) -> Vec<(u64, u64)> {
    session["parts"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| Some((p["number"].as_u64()?, p["size"].as_u64()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Uploads `upload.path` and returns the Hub's reply to the final request. `progress(sent, total)` is called
/// while bytes go out; setting `cancel` stops the upload (the session is aborted) with [`UploadError::Canceled`].
pub async fn upload<A: Auth>(
    http: &reqwest::Client,
    hub_url: &str,
    auth: &A,
    upload: &Upload<'_>,
    opts: &Options,
    progress: Progress,
    cancel: Arc<AtomicBool>,
) -> Result<Reply, UploadError> {
    let mut file = tokio::fs::File::open(upload.path).await?;
    let meta = file.metadata().await?;
    if !meta.is_file() {
        return Err(UploadError::Io(std::io::Error::other(
            "Das ist keine Datei.",
        )));
    }
    let total = meta.len();
    let ctx = Ctx {
        http,
        hub: hub_url.trim_end_matches('/').to_owned(),
        auth,
        opts,
        cancel,
    };

    let created = ctx
        .send(
            Method::POST,
            "/api/uploads",
            opts.part_timeout,
            Some(session_body(upload, total, opts.part_size)),
        )
        .await?;
    if created.status == 404 || created.status == 405 {
        // An older Hub without upload sessions.
        return single_request(&ctx, upload, file, total, progress).await;
    }
    if !created.is_success() {
        return Ok(created);
    }
    let session = created.body;
    let (Some(id), Some(part_size), Some(count)) = (
        session["id"].as_str().map(str::to_owned),
        session["part_size"].as_u64(),
        session["part_count"].as_u64(),
    ) else {
        return Ok(Reply {
            status: 500,
            body: json!({ "error": { "code": "internal", "message": "Unerwartete Antwort des Hubs." } }),
        });
    };

    let result = send_parts(&ctx, &id, &mut file, total, part_size, count, &progress).await;
    match result {
        Ok(None) => {}
        Ok(Some(reply)) => {
            ctx.abort(&id).await;
            return Ok(reply);
        }
        Err(e) => {
            ctx.abort(&id).await;
            return Err(e);
        }
    }
    let reply = match ctx
        .send(
            Method::POST,
            &format!("/api/uploads/{id}/complete"),
            opts.complete_timeout,
            None,
        )
        .await
    {
        Ok(r) => r,
        Err(UploadError::Canceled) => {
            ctx.abort(&id).await;
            return Err(UploadError::Canceled);
        }
        Err(e) => return Err(e),
    };
    if reply.is_success() {
        progress(total, total);
    }
    Ok(reply)
}

/// Sends every part that is not on the Hub yet. `Ok(Some(reply))` = the Hub refused a part for good.
async fn send_parts<A: Auth>(
    ctx: &Ctx<'_, A>,
    id: &str,
    file: &mut tokio::fs::File,
    total: u64,
    part_size: u64,
    count: u64,
    progress: &Progress,
) -> Result<Option<Reply>, UploadError> {
    let done = Arc::new(AtomicU64::new(0));
    let state_path = format!("/api/uploads/{id}");
    let mut present: Vec<(u64, u64)> = Vec::new();
    for number in 1..=count {
        let offset = (number - 1) * part_size;
        let len = part_size.min(total - offset);
        if present.contains(&(number, len)) {
            let now = done.fetch_add(len, Ordering::SeqCst) + len;
            progress(now, total);
            continue;
        }
        let bytes = read_part(file, offset, len as usize).await?;
        let path = format!("/api/uploads/{id}/parts/{number}");
        let mut last = String::new();
        let mut stored = false;
        for attempt in 1..=ctx.opts.attempts.max(1) {
            if attempt > 1 {
                ctx.backoff(attempt).await?;
                // Did the failed attempt arrive after all (lost response)? Then skip it.
                if let Ok(state) = ctx
                    .send(Method::GET, &state_path, ctx.opts.part_timeout, None)
                    .await
                    && state.is_success()
                {
                    present = present_parts(&state.body);
                    if present.contains(&(number, len)) {
                        stored = true;
                        break;
                    }
                }
            }
            if ctx.canceled() {
                return Err(UploadError::Canceled);
            }
            let body = RequestBody::Part {
                bytes: bytes.clone(),
                done: done.clone(),
                progress: progress.clone(),
                total,
            };
            match ctx
                .send_once(Method::PUT, &path, ctx.opts.part_timeout, Some(body))
                .await
            {
                Sent::Reply(r) if r.is_success() => {
                    stored = true;
                    break;
                }
                Sent::Reply(r) if retryable(r.status) => last = format!("HTTP {}", r.status),
                Sent::Reply(r) => return Ok(Some(r)),
                Sent::Failed(_) if ctx.canceled() => return Err(UploadError::Canceled),
                Sent::Failed(e) => last = e,
            }
        }
        if !stored {
            return Err(UploadError::Network(last));
        }
        let now = done.fetch_add(len, Ordering::SeqCst) + len;
        progress(now, total);
    }
    Ok(None)
}

/// The whole file in one request to `POST /api/media` / `POST /api/assets` (Hubs without upload sessions).
async fn single_request<A: Auth>(
    ctx: &Ctx<'_, A>,
    upload: &Upload<'_>,
    file: tokio::fs::File,
    total: u64,
    progress: Progress,
) -> Result<Reply, UploadError> {
    let mut url = reqwest::Url::parse(&format!("{}{}", ctx.hub, upload.kind.single_endpoint()))
        .map_err(|e| UploadError::Network(e.to_string()))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("filename", &upload.filename);
        for (key, value) in upload
            .params
            .iter()
            .filter(|(k, v)| !v.is_empty() && k != "filename")
        {
            pairs.append_pair(key, value);
        }
    }
    if ctx.canceled() {
        return Err(UploadError::Canceled);
    }
    let mut sent = 0u64;
    let stream_cancel = ctx.cancel.clone();
    let stream = ReaderStream::with_capacity(file, STREAM_CHUNK).map(move |chunk| {
        if stream_cancel.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("Upload abgebrochen"));
        }
        if let Ok(bytes) = &chunk {
            sent += bytes.len() as u64;
            progress(sent, total);
        }
        chunk
    });
    let mut req = ctx
        .http
        .post(url)
        .header(CONTENT_TYPE, &upload.content_type)
        .header(CONTENT_LENGTH, total)
        .body(reqwest::Body::wrap_stream(stream));
    if let Some(token) = ctx.auth.token().await {
        req = req.bearer_auth(token);
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(_) if ctx.canceled() => return Err(UploadError::Canceled),
        Err(e) => return Err(UploadError::Network(e.to_string())),
    };
    let status = resp.status().as_u16();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| UploadError::Network(e.to_string()))?;
    Ok(Reply {
        status,
        body: parse_body(&bytes),
    })
}
