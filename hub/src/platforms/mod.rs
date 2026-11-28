//! YouTube, TikTok and Instagram: OAuth, token refresh, publishing and metrics.

pub mod instagram;
pub mod tiktok;
pub mod youtube;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    YouTube,
    TikTok,
    Instagram,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::YouTube, Platform::TikTok, Platform::Instagram];

    pub fn as_str(self) -> &'static str {
        match self {
            Platform::YouTube => "youtube",
            Platform::TikTok => "tiktok",
            Platform::Instagram => "instagram",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Platform::YouTube => "YouTube",
            Platform::TikTok => "TikTok",
            Platform::Instagram => "Instagram",
        }
    }

    pub fn parse(s: &str) -> AppResult<Platform> {
        match s {
            "youtube" => Ok(Platform::YouTube),
            "tiktok" => Ok(Platform::TikTok),
            "instagram" => Ok(Platform::Instagram),
            _ => Err(AppError::NotFound),
        }
    }
}

/// Base URLs of the platform APIs. Production uses the defaults; tests point them at a mock server.
#[derive(Clone, Debug)]
pub struct Endpoints {
    pub youtube_api: String,
    pub youtube_upload: String,
    pub youtube_analytics: String,
    /// Graph API host without version (`https://graph.facebook.com`).
    pub graph: String,
    pub tiktok_api: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            youtube_api: youtube::API.into(),
            youtube_upload: youtube::UPLOAD_API.into(),
            youtube_analytics: youtube::ANALYTICS.into(),
            graph: instagram::GRAPH.into(),
            tiktok_api: tiktok::API.into(),
        }
    }
}

impl Endpoints {
    /// Every API on one mock server: `{base}/youtube/v3`, `{base}/upload/youtube/v3`, `{base}/v2/reports`,
    /// `{base}` (Graph, versioned paths) and `{base}/v2` (TikTok).
    pub fn mock(base: &str) -> Self {
        Endpoints {
            youtube_api: format!("{base}/youtube/v3"),
            youtube_upload: format!("{base}/upload/youtube/v3"),
            youtube_analytics: format!("{base}/v2/reports"),
            graph: base.to_owned(),
            tiktok_api: format!("{base}/v2"),
        }
    }
}

/// OAuth client of one platform app, as entered by an admin (stored encrypted in `platform_apps`).
#[derive(Clone, Debug)]
pub struct OAuthApp {
    pub client_id: String,
    pub client_secret: String,
    /// Facebook Login for Business configuration id (Instagram only).
    pub config_id: Option<String>,
}

/// The OAuth app credentials of `platform`, decrypted from `platform_apps`; `None` when an admin has not entered any.
pub async fn app(state: &AppState, platform: Platform) -> AppResult<Option<OAuthApp>> {
    let row: Option<(Vec<u8>, Vec<u8>, Option<Vec<u8>>)> =
        sqlx::query_as("select client_id_enc, client_secret_enc, config_id_enc from platform_apps where platform = $1")
            .bind(platform.as_str())
            .fetch_optional(&state.db)
            .await?;
    row.map(|(id, secret, config)| {
        Ok(OAuthApp {
            client_id: state.crypto.decrypt(&id)?,
            client_secret: state.crypto.decrypt(&secret)?,
            config_id: config.map(|c| state.crypto.decrypt(&c)).transpose()?,
        })
    })
    .transpose()
}

/// Like [`app`], but a missing (or, for Instagram, incomplete) configuration is a conflict with a hint where to enter it.
pub async fn require_app(state: &AppState, platform: Platform) -> AppResult<OAuthApp> {
    let app = app(state, platform).await?.ok_or_else(|| {
        AppError::Conflict(format!(
            "Für {} sind keine Zugangsdaten hinterlegt – bitte im Admin-Bereich unter Kanäle hinterlegen",
            platform.label()
        ))
    })?;
    if platform == Platform::Instagram && app.config_id.is_none() {
        return Err(AppError::Conflict(
            "Für Instagram fehlt die Konfigurations-ID (Facebook Login for Business) – bitte im Admin-Bereich unter Kanäle hinterlegen"
                .into(),
        ));
    }
    Ok(app)
}

/// A failed platform call. `retryable` errors (network, 429, 5xx) are retried by the scheduler.
#[derive(Debug)]
pub struct PlatformError {
    pub message: String,
    pub retryable: bool,
}

impl PlatformError {
    pub fn fatal(message: impl Into<String>) -> Self {
        PlatformError { message: message.into(), retryable: false }
    }
    pub fn retry(message: impl Into<String>) -> Self {
        PlatformError { message: message.into(), retryable: true }
    }
}

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<reqwest::Error> for PlatformError {
    fn from(err: reqwest::Error) -> Self {
        // Without the URL: it can carry `access_token` / `client_secret` query parameters.
        let err = err.without_url();
        PlatformError::retry(format!("Netzwerkfehler: {err}"))
    }
}

impl From<AppError> for PlatformError {
    fn from(err: AppError) -> Self {
        let retryable = matches!(err, AppError::Internal(_));
        let message = match &err {
            AppError::Internal(detail) => detail.clone(),
            other => other.to_string(),
        };
        PlatformError { message, retryable }
    }
}

impl From<PlatformError> for AppError {
    fn from(err: PlatformError) -> Self {
        AppError::Platform(err.message)
    }
}

pub type PResult<T> = Result<T, PlatformError>;

/// Turns a non-2xx response into a `PlatformError` with the platform's own error text.
pub async fn check(platform: Platform, response: reqwest::Response) -> PResult<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let detail = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .or_else(|| v.pointer("/error_description"))
                .or_else(|| v.pointer("/error/error_user_msg"))
                .or_else(|| v.pointer("/error"))
                .and_then(|m| m.as_str().map(str::to_owned))
        })
        .unwrap_or_else(|| body.chars().take(300).collect());
    let detail = match (platform, serde_json::from_str::<Value>(&body).ok().and_then(|v| v.pointer("/error/code").and_then(Value::as_str).map(str::to_owned))) {
        (Platform::TikTok, Some(code)) => tiktok::hint(&code).map(str::to_owned).unwrap_or(detail),
        _ => detail,
    };
    let message = format!("{} antwortet mit {}: {}", platform.label(), status.as_u16(), detail);
    let retryable = status.as_u16() == 429 || status.is_server_error();
    Err(PlatformError { message, retryable })
}

pub async fn json(platform: Platform, response: reqwest::Response) -> PResult<Value> {
    let response = check(platform, response).await?;
    let value: Value = response.json().await?;
    // TikTok wraps errors in a 200 response: {"error": {"code": "…", "message": "…"}}
    if let Some(code) = value.pointer("/error/code").and_then(Value::as_str)
        && code != "ok"
    {
        let message = tiktok::hint(code)
            .or_else(|| value.pointer("/error/message").and_then(Value::as_str).filter(|m| !m.is_empty()))
            .unwrap_or(code);
        let retryable = code == "rate_limit_exceeded" || code == "internal_error";
        return Err(PlatformError { message: format!("{}: {message}", platform.label()), retryable });
    }
    // OAuth endpoints (TikTok /v2/oauth/token/) answer with a flat {"error": "…", "error_description": "…"}.
    if let Some(code) = value.get("error").and_then(Value::as_str).filter(|c| !c.is_empty()) {
        let message = value.get("error_description").and_then(Value::as_str).filter(|m| !m.is_empty()).unwrap_or(code);
        return Err(PlatformError::fatal(format!("{}: {message}", platform.label())));
    }
    Ok(value)
}

/// Tokens as returned by an OAuth exchange or refresh.
#[derive(Debug, Clone)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub refresh_expires_at: Option<DateTime<Utc>>,
    pub scopes: Vec<String>,
}

pub fn expires_in(value: &Value, key: &str) -> Option<DateTime<Utc>> {
    value.get(key).and_then(Value::as_i64).map(|s| Utc::now() + Duration::seconds(s))
}

/// The connected account behind a channel.
#[derive(Debug, Clone)]
pub struct Account {
    pub external_id: String,
    pub display_name: String,
}

pub fn authorize_url(platform: Platform, app: &OAuthApp, redirect_uri: &str, state: &str) -> String {
    match platform {
        Platform::YouTube => youtube::authorize_url(app, redirect_uri, state),
        Platform::TikTok => tiktok::authorize_url(app, redirect_uri, state),
        Platform::Instagram => instagram::authorize_url(app, redirect_uri, state),
    }
}

pub async fn exchange_code(
    state: &AppState,
    platform: Platform,
    code: &str,
) -> PResult<(TokenSet, Vec<Account>)> {
    let app = require_app(state, platform).await?;
    let redirect = state.cfg.redirect_uri(platform.as_str());
    // One token may grant several accounts (Instagram: every account the business shared); each becomes a channel.
    match platform {
        Platform::YouTube => youtube::exchange(&state.http, &app, &redirect, code).await.map(|(t, a)| (t, vec![a])),
        Platform::TikTok => tiktok::exchange(&state.http, &app, &redirect, code).await.map(|(t, a)| (t, vec![a])),
        Platform::Instagram => instagram::exchange(&state.http, &app, &redirect, code).await,
    }
}

/// A channel with a usable access token.
#[derive(Debug, Clone)]
pub struct ChannelAuth {
    pub id: Uuid,
    pub platform: Platform,
    pub external_id: String,
    pub display_name: String,
    pub access_token: String,
}

type ChannelTokenRow = (String, String, String, Option<Vec<u8>>, Option<Vec<u8>>, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

async fn load_channel_tokens(state: &AppState, channel_id: Uuid) -> PResult<ChannelTokenRow> {
    let row: Option<ChannelTokenRow> = sqlx::query_as(
        "select platform, external_id, display_name, access_token, refresh_token, token_expires_at, connected_at
         from channels where id = $1 and disconnected_at is null",
    )
    .bind(channel_id)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::from)?;
    row.ok_or_else(|| PlatformError::fatal("Der Kanal ist nicht mehr verbunden"))
}

/// Loads a channel's access token, refreshing (and storing) it first when it is about to expire.
/// No row lock is held across the refresh call: the new tokens are only stored if nobody else stored
/// newer ones in the meantime (`token_expires_at` unchanged); otherwise the stored tokens win.
pub async fn channel_auth(state: &AppState, channel_id: Uuid) -> PResult<ChannelAuth> {
    let (platform, external_id, display_name, access, refresh, expires_at, _) = load_channel_tokens(state, channel_id).await?;
    let platform = Platform::parse(&platform)?;
    let access = access.ok_or_else(|| PlatformError::fatal("Der Kanal hat kein Token – bitte neu verbinden"))?;
    let access_token = state.crypto.decrypt(&access)?;
    let refresh_token = refresh.map(|r| state.crypto.decrypt(&r)).transpose()?;
    let now = Utc::now();
    let auth = |access_token: String| ChannelAuth {
        id: channel_id,
        platform,
        external_id: external_id.clone(),
        display_name: display_name.clone(),
        access_token,
    };

    // Instagram system user tokens (Facebook Login for Business) do not expire and cannot be refreshed;
    // should a configuration ever issue an expiring one, the channel has to be connected again.
    if platform == Platform::Instagram {
        if expires_at.is_some_and(|t| t <= now) {
            return Err(PlatformError::fatal("Das Instagram-Token ist abgelaufen – bitte den Kanal neu verbinden"));
        }
        return Ok(auth(access_token));
    }
    if !expires_at.is_some_and(|t| t - now < Duration::minutes(5)) {
        return Ok(auth(access_token));
    }

    let refreshed = match platform {
        Platform::YouTube => {
            let rt = refresh_token.as_deref().ok_or_else(|| PlatformError::fatal("Kein Refresh-Token – bitte neu verbinden"))?;
            let app = require_app(state, platform).await?;
            youtube::refresh(&state.http, &app, rt).await
        }
        Platform::TikTok => {
            let rt = refresh_token.as_deref().ok_or_else(|| PlatformError::fatal("Kein Refresh-Token – bitte neu verbinden"))?;
            let app = require_app(state, platform).await?;
            tiktok::refresh(&state.http, &app, rt).await
        }
        Platform::Instagram => unreachable!("handled above"),
    };
    let tokens = match refreshed {
        Ok(tokens) => tokens,
        Err(err) => {
            // A parallel job may have refreshed first (TikTok invalidates the old refresh token at once).
            let (.., access, _, new_expires, _) = load_channel_tokens(state, channel_id).await?;
            if new_expires != expires_at
                && let Some(access) = access
            {
                return Ok(auth(state.crypto.decrypt(&access)?));
            }
            return Err(err);
        }
    };
    let enc_access = state.crypto.encrypt(&tokens.access_token)?;
    let enc_refresh = tokens.refresh_token.as_deref().map(|r| state.crypto.encrypt(r)).transpose()?;
    let updated = sqlx::query(
        "update channels set access_token = $2, refresh_token = coalesce($3, refresh_token),
                token_expires_at = $4, refresh_expires_at = coalesce($5, refresh_expires_at)
         where id = $1 and disconnected_at is null and token_expires_at is not distinct from $6",
    )
    .bind(channel_id)
    .bind(enc_access)
    .bind(enc_refresh)
    .bind(tokens.expires_at)
    .bind(tokens.refresh_expires_at)
    .bind(expires_at)
    .execute(&state.db)
    .await
    .map_err(AppError::from)?
    .rows_affected();
    if updated == 0 {
        // Someone else stored newer tokens (or the channel was disconnected): use what is stored now.
        let (.., access, _, _, _) = load_channel_tokens(state, channel_id).await?;
        let access = access.ok_or_else(|| PlatformError::fatal("Der Kanal hat kein Token – bitte neu verbinden"))?;
        return Ok(auth(state.crypto.decrypt(&access)?));
    }
    Ok(auth(tokens.access_token))
}

/// Per-request timeout for an upload of `bytes`: 5 minutes plus 256 KiB/s worst-case throughput.
/// Overrides the shared client's short default for large transfers.
pub fn upload_timeout(bytes: u64) -> std::time::Duration {
    std::time::Duration::from_secs(300 + bytes / (256 * 1024))
}

/// What one publish attempt achieved.
#[derive(Debug)]
pub enum Outcome {
    /// Live on the platform.
    Done { remote_id: String, remote_url: Option<String> },
    /// Still processing (or waiting for its release time); check again at `at`. `progress` is kept for that run.
    Pending { progress: Value, status: &'static str, at: DateTime<Utc>, remote_id: Option<String>, remote_url: Option<String> },
}

/// Everything a platform needs to publish one target.
#[derive(Debug, Clone)]
pub struct PublishInput {
    pub target_id: Uuid,
    pub title: String,
    pub description: String,
    pub options: Value,
    pub media_id: Uuid,
    pub media_key: String,
    pub media_size: u64,
    pub media_type: String,
    pub cover: Option<Value>,
    pub cover_image: Option<(String, String)>, // storage key, content type
    pub publish_at: DateTime<Utc>,
    pub progress: Value,
    /// `video` (media_* is the video) or `gallery` (media_* is the first of `items`).
    pub kind: String,
    /// Gallery entries in order (empty for video posts).
    pub items: Vec<PublishItem>,
}

/// One image or video of a gallery post.
#[derive(Debug, Clone)]
pub struct PublishItem {
    pub media_id: Uuid,
    pub key: String,
    pub size: u64,
    pub content_type: String,
    pub alt_text: String,
}

impl PublishItem {
    pub fn is_video(&self) -> bool {
        self.content_type.starts_with("video/")
    }
}

/// A signed URL from which a platform downloads a stored media file itself (valid for a day).
/// Instagram and TikTok (PULL_FROM_URL) fetch from `PUBLIC_BASE_URL/public/media/…`.
pub fn public_media_url(state: &AppState, media_id: &str) -> String {
    let expires = (Utc::now() + Duration::hours(24)).timestamp();
    let sig = state.crypto.sign_media(media_id, expires);
    let mut url = state.cfg.public_base_url.clone();
    url.set_path(&format!("/public/media/{media_id}"));
    url.query_pairs_mut().append_pair("exp", &expires.to_string()).append_pair("sig", &sig);
    url.to_string()
}

pub async fn publish(state: &AppState, auth: &ChannelAuth, input: &PublishInput) -> PResult<Outcome> {
    match auth.platform {
        Platform::YouTube => youtube::publish(state, auth, input).await,
        Platform::TikTok => tiktok::publish(state, auth, input).await,
        Platform::Instagram => instagram::publish(state, auth, input).await,
    }
}

/// Metrics of one published item; `None` where the platform has no such number.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Metrics {
    pub views: i64,
    pub likes: i64,
    pub comments: i64,
    pub shares: i64,
    pub saves: Option<i64>,
    pub reach: Option<i64>,
    pub watch_time_minutes: Option<f64>,
    pub avg_view_duration_s: Option<f64>,
}

pub fn opt_str<'a>(options: &'a Value, key: &str) -> Option<&'a str> {
    options.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

pub fn opt_bool(options: &Value, key: &str, default: bool) -> bool {
    options.get(key).and_then(Value::as_bool).unwrap_or(default)
}

pub fn opt_strings(options: &Value, key: &str) -> Vec<String> {
    options
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Caption for a platform: the per-platform override, else the post description.
pub fn caption(input: &PublishInput) -> String {
    opt_str(&input.options, "description").map(str::to_owned).unwrap_or_else(|| input.description.clone())
}

/// A top-level comment as read from a platform for the comment inbox.
#[derive(Debug, Clone)]
pub struct RemoteComment {
    pub remote_id: String,
    /// Video / media object the comment belongs to.
    pub media_id: String,
    pub author_name: String,
    /// Written by the channel itself.
    pub own: bool,
    pub text: String,
    pub like_count: i64,
    pub reply_count: i64,
    pub published_at: DateTime<Utc>,
    /// The channel replied to it.
    pub answered: bool,
    pub hidden: bool,
}

/// RFC 3339 (YouTube, TikTok) or the Graph API's `2026-11-28T10:00:00+0000`.
pub fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z"))
        .ok()
        .map(|t| t.with_timezone(&Utc))
}
