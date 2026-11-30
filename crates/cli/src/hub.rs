//! HTTP client for the Fanout Hub (docs/api.md): `/api/me`, the command registry, proposals, uploads.
//! OAuth logins are refreshed transparently (access tokens live one hour, refresh tokens rotate).

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fanout_connect::upload as hub_upload;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::session::{self, Session};

/// One entry of `GET /api/commands`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandInfo {
    pub name: String,
    pub title: String,
    pub description: String,
    pub risk: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub approval: String,
    #[serde(default)]
    pub human_only: bool,
    #[serde(default)]
    pub input_schema: Value,
    #[serde(default)]
    pub output_schema: Value,
}

impl CommandInfo {
    pub fn needs_approval(&self) -> bool {
        !self.approval.is_empty() && self.approval != "never"
    }
}

/// Result of `POST /api/commands/:name`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Done { result: Value },
    Proposed { proposal: Value },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UploadTarget {
    /// `POST /api/media` – video, cover or subtitles for a post.
    #[default]
    Media,
    /// `POST /api/assets` – asset library.
    Asset,
}

pub struct HubClient {
    http: reqwest::Client,
    session: Mutex<Session>,
}

const USER_AGENT: &str = concat!("fanout-cli/", env!("CARGO_PKG_VERSION"));

pub fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

fn hub_error(status: StatusCode, body: &Value) -> Error {
    let e = body.get("error");
    let code = e
        .and_then(|e| e.get("code"))
        .and_then(Value::as_str)
        .unwrap_or("http");
    let message = e
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Der Hub hat mit Status {} geantwortet.", status.as_u16()));
    let mut err = Error::new(code, message);
    err.status = Some(status.as_u16());
    if status == StatusCode::UNAUTHORIZED {
        err = err.with_hint("Die Anmeldung ist abgelaufen oder wurde widerrufen – `fanout login <hub-adresse>` erneut ausführen.");
    }
    err
}

fn parse_body(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(bytes).into_owned()))
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Content type for an upload by extension (the Hub checks it).
pub fn content_type_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "m4v" => "video/x-m4v",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "vtt" => "text/vtt",
        "srt" => "application/x-subrip",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

impl HubClient {
    pub fn new(session: Session) -> Result<HubClient> {
        Ok(HubClient {
            http: http_client()?,
            session: Mutex::new(session),
        })
    }

    /// The stored login, or an error telling the user to log in.
    pub fn from_stored() -> Result<HubClient> {
        let s = session::load()?.ok_or_else(Error::not_logged_in)?;
        HubClient::new(s)
    }

    pub fn session(&self) -> Session {
        self.session
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn hub_url(&self) -> String {
        self.session().hub_url
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.hub_url(), path)
    }

    /// Exchanges the refresh token for a new access token and stores the rotated pair.
    async fn refresh(&self) -> Result<bool> {
        let s = self.session();
        let (Some(refresh), Some(client_id)) = (s.refresh_token.clone(), s.client_id.clone())
        else {
            return Ok(false);
        };
        let resp = self
            .http
            .post(format!("{}/oauth2/token", s.hub_url))
            .form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh.as_str()),
                ("client_id", client_id.as_str()),
            ])
            .send()
            .await?;
        if !resp.status().is_success() {
            return Ok(false);
        }
        let t: crate::oauth::TokenResponse = resp.json().await?;
        let mut next = s.clone();
        next.token = t.access_token;
        next.refresh_token = t.refresh_token.or(Some(refresh));
        next.expires_at = t.expires_in.map(|e| now() + e);
        session::store(&next)?;
        *self.session.lock().unwrap_or_else(|p| p.into_inner()) = next;
        Ok(true)
    }

    async fn token(&self) -> Result<String> {
        let s = self.session();
        if s.expires_at.is_some_and(|e| e - 60 <= now()) && s.refresh_token.is_some() {
            self.refresh().await?;
        }
        Ok(self.session().token)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        query: &[(&str, String)],
    ) -> Result<reqwest::Response> {
        let mut retried = false;
        loop {
            let token = self.token().await?;
            let mut req = self
                .http
                .request(method.clone(), self.url(path))
                .bearer_auth(&token)
                .query(query);
            if let Some(b) = body {
                req = req.json(b);
            }
            let resp = req.send().await?;
            if resp.status() == StatusCode::UNAUTHORIZED && !retried && self.refresh().await? {
                retried = true;
                continue;
            }
            return Ok(resp);
        }
    }

    /// JSON request; non-2xx → `Error` with the Hub's German message.
    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        query: &[(&str, String)],
    ) -> Result<(StatusCode, Value)> {
        let resp = self.send(method, path, body, query).await?;
        let status = resp.status();
        let value = parse_body(&resp.bytes().await?);
        if !status.is_success() {
            return Err(hub_error(status, &value));
        }
        Ok((status, value))
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        Ok(self.request(Method::GET, path, None, &[]).await?.1)
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        Ok(self.request(Method::POST, path, Some(body), &[]).await?.1)
    }

    pub async fn delete(&self, path: &str) -> Result<Value> {
        Ok(self.request(Method::DELETE, path, None, &[]).await?.1)
    }

    pub async fn me(&self) -> Result<Value> {
        self.get("/api/me").await
    }

    pub async fn commands(&self) -> Result<Vec<CommandInfo>> {
        Ok(serde_json::from_value(self.get("/api/commands").await?)?)
    }

    pub async fn run_command(
        &self,
        name: &str,
        input: Value,
        reason: Option<&str>,
    ) -> Result<Outcome> {
        let mut body = json!({ "input": input });
        if let Some(r) = reason.filter(|r| !r.trim().is_empty()) {
            body["reason"] = json!(r);
        }
        let (status, value) = self
            .request(
                Method::POST,
                &format!("/api/commands/{name}"),
                Some(&body),
                &[],
            )
            .await?;
        if status == StatusCode::ACCEPTED
            || value.get("status").and_then(Value::as_str) == Some("proposed")
        {
            return Ok(Outcome::Proposed {
                proposal: value.get("proposal").cloned().unwrap_or(Value::Null),
            });
        }
        Ok(Outcome::Done {
            result: value.get("result").cloned().unwrap_or(value),
        })
    }

    /// Uploads a file as post media or asset: in 8 MiB parts through the Hub's upload sessions (each part its
    /// own request, retried on network errors and `5xx`), or in one request to `POST /api/media` /
    /// `/api/assets` on Hubs without sessions. `extra` adds metadata (`duration_ms`, `width`, `height`,
    /// `folder_id`). `progress(sent, total)` is called while bytes go out.
    pub async fn upload(
        &self,
        path: &Path,
        target: UploadTarget,
        extra: &[(&str, String)],
        progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> Result<Value> {
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("upload")
            .to_owned();
        let spec = hub_upload::Upload {
            kind: match target {
                UploadTarget::Media => hub_upload::Kind::Media,
                UploadTarget::Asset => hub_upload::Kind::Asset,
            },
            path,
            filename,
            content_type: content_type_for(path).to_owned(),
            params: extra
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        };
        let reply = hub_upload::upload(
            &self.http,
            &self.hub_url(),
            self,
            &spec,
            &hub_upload::Options::default(),
            Arc::new(progress),
            Arc::default(),
        )
        .await
        .map_err(|e| match e {
            hub_upload::UploadError::Io(err) => Error::from(err),
            hub_upload::UploadError::Canceled => Error::new("canceled", "Upload abgebrochen."),
            other @ hub_upload::UploadError::Network(_) => Error::new("network", other.to_string()),
        })?;
        if !reply.is_success() {
            let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::BAD_GATEWAY);
            return Err(hub_error(status, &reply.body));
        }
        Ok(reply.body)
    }
}

impl hub_upload::Auth for HubClient {
    async fn token(&self) -> Option<String> {
        HubClient::token(self).await.ok()
    }

    async fn refresh(&self) -> bool {
        HubClient::refresh(self).await.unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types() {
        assert_eq!(content_type_for(Path::new("a.MP4")), "video/mp4");
        assert_eq!(content_type_for(Path::new("a.srt")), "application/x-subrip");
        assert_eq!(content_type_for(Path::new("a")), "application/octet-stream");
    }

    #[test]
    fn hub_errors_carry_the_german_message() {
        let e = hub_error(
            StatusCode::FORBIDDEN,
            &json!({"error": {"code": "forbidden", "message": "Keine Berechtigung"}}),
        );
        assert_eq!(e.code, "forbidden");
        assert_eq!(e.message, "Keine Berechtigung");
        assert_eq!(e.status, Some(403));
    }
}
