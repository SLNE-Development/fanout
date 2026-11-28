//! Login, sessions and the `CurrentUser` extractor (bearer token for Studio, HttpOnly cookie for the admin UI).

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::LazyLock;

use axum::extract::{ConnectInfo, FromRequestParts, State};
use axum::http::header::{AUTHORIZATION, COOKIE, ORIGIN, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::crypto::{hash_password, random_token, sha256, verify_password};
use crate::error::{AppError, AppResult};
use crate::rbac::{Grants, load_grants};
use crate::state::AppState;

pub const COOKIE_NAME: &str = "fanout_session";
const SESSION_DAYS: i64 = 30;
const MAX_EMAIL_LEN: usize = 254;
const MAX_PASSWORD_LEN: usize = 1024;
/// How long a login waits for a free password-verification slot before giving up.
const VERIFY_QUEUE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Hash used to keep login timing equal for unknown e-mails.
static DUMMY_HASH: LazyLock<String> = LazyLock::new(|| hash_password("timing-equaliser").expect("argon2"));

#[derive(Clone, Debug)]
pub struct CurrentUser {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub grants: Grants,
    token_hash: Vec<u8>,
}

impl CurrentUser {
    pub fn require(&self, permission: &str) -> AppResult<()> {
        self.grants.require(permission)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenSource {
    Bearer,
    Cookie,
}

fn token_from(headers: &HeaderMap) -> Option<(String, TokenSource)> {
    if let Some(value) = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(token) = value.strip_prefix("Bearer ")
    {
        return Some((token.trim().to_owned(), TokenSource::Bearer));
    }
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(&format!("{COOKIE_NAME}=")).map(str::to_owned))
        .map(|t| (t, TokenSource::Cookie))
}

/// CSRF check for cookie-authenticated writes: the browser must say the request comes from our own origin.
fn same_origin(parts: &Parts, state: &AppState) -> bool {
    if matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    if let Some(origin) = parts.headers.get(ORIGIN).and_then(|v| v.to_str().ok()) {
        return state.cfg.is_allowed_origin(origin);
    }
    parts.headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("same-origin"))
}

/// The client's IP address when the server runs with `into_make_service_with_connect_info` (absent in tests).
pub struct PeerIp(pub Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for PeerIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(PeerIp(parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|ci| ci.0.ip())))
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let (token, source) = token_from(&parts.headers).ok_or(AppError::Unauthenticated)?;
        if source == TokenSource::Cookie && !same_origin(parts, state) {
            return Err(AppError::Forbidden);
        }
        let token_hash = sha256(token.as_bytes());
        let row: Option<(Uuid, String, String)> = sqlx::query_as(
            "select u.id, u.email, u.name from sessions s join users u on u.id = s.user_id
             where s.token_hash = $1 and s.expires_at > now() and u.is_active",
        )
        .bind(&token_hash)
        .fetch_optional(&state.db)
        .await?;
        let (id, email, name) = row.ok_or(AppError::Unauthenticated)?;
        let grants = load_grants(&state.db, id).await?;
        Ok(CurrentUser { id, email, name, grants, token_hash })
    }
}

#[derive(Serialize)]
pub struct Me {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub permissions: Vec<String>,
    pub channel_permissions: BTreeMap<Uuid, Vec<String>>,
    /// Holds the built-in admin role globally (needed e.g. for platform app credentials).
    pub is_admin: bool,
}

pub async fn me_of(state: &AppState, user: &CurrentUser) -> AppResult<Me> {
    let channels: Vec<(Uuid,)> = sqlx::query_as("select id from channels where disconnected_at is null")
        .fetch_all(&state.db)
        .await?;
    let channel_permissions = channels
        .into_iter()
        .map(|(id,)| (id, user.grants.on_channel(id)))
        .filter(|(_, perms)| !perms.is_empty())
        .collect();
    Ok(Me {
        id: user.id,
        email: user.email.clone(),
        name: user.name.clone(),
        permissions: user.grants.global_sorted(),
        channel_permissions,
        is_admin: user.grants.global_admin,
    })
}

pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

#[derive(Deserialize)]
pub struct LoginInput {
    email: String,
    password: String,
}

#[derive(Serialize)]
struct LoginOutput {
    token: String,
    user: Me,
}

fn session_cookie(state: &AppState, value: &str, max_age: i64) -> HeaderValue {
    let secure = if state.cfg.secure_cookies() { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{COOKIE_NAME}={value}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age}{secure}"))
        .expect("cookie header")
}

pub async fn login(State(state): State<AppState>, PeerIp(ip): PeerIp, Json(input): Json<LoginInput>) -> AppResult<Response> {
    // Cheap checks first: nothing below may be triggered with oversized input.
    if input.email.len() > MAX_EMAIL_LEN || input.password.len() > MAX_PASSWORD_LEN {
        return Err(AppError::InvalidCredentials);
    }
    let email = normalize_email(&input.email);
    let ip_key = ip.map(|ip| ip.to_string());

    // Reserve the attempt before the slow verification so parallel requests cannot exceed the limits.
    if let Some(key) = &ip_key
        && !state.ip_limiter.try_reserve(key)
    {
        return Err(AppError::TooManyAttempts);
    }
    if !state.login_limiter.try_reserve(&email) {
        return Err(AppError::TooManyAttempts);
    }
    let release = |state: &AppState| {
        state.login_limiter.release(&email);
        if let Some(key) = &ip_key {
            state.ip_limiter.release(key);
        }
    };

    let row: Option<(Uuid, String, String, String, bool)> =
        match sqlx::query_as("select id, email, name, password_hash, is_active from users where email = $1")
            .bind(&email)
            .fetch_optional(&state.db)
            .await
        {
            Ok(row) => row,
            Err(e) => {
                release(&state);
                return Err(e.into());
            }
        };

    let hash = row.as_ref().map(|r| r.3.clone()).unwrap_or_else(|| DUMMY_HASH.clone());
    let password = input.password;
    let permit = match tokio::time::timeout(VERIFY_QUEUE_TIMEOUT, state.password_permits.clone().acquire_owned()).await {
        Ok(Ok(permit)) => permit,
        _ => {
            release(&state);
            return Err(AppError::TooManyAttempts);
        }
    };
    let ok = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        verify_password(&password, &hash)
    })
    .await
    .map_err(AppError::internal)?;

    // A failed attempt keeps its reservation (it counts as a failure).
    let Some((id, email_db, name, _, _)) = row.filter(|r| ok && r.4) else {
        return Err(AppError::InvalidCredentials);
    };
    state.login_limiter.reset(&email);
    if let Some(key) = &ip_key {
        state.ip_limiter.release(key);
    }

    let token = random_token();
    let token_hash = sha256(token.as_bytes());
    sqlx::query("insert into sessions (token_hash, user_id, expires_at) values ($1, $2, $3)")
        .bind(&token_hash)
        .bind(id)
        .bind(Utc::now() + Duration::days(SESSION_DAYS))
        .execute(&state.db)
        .await?;
    sqlx::query("update users set last_login_at = now() where id = $1").bind(id).execute(&state.db).await?;
    sqlx::query("delete from sessions where expires_at < now()").execute(&state.db).await?;

    let grants = load_grants(&state.db, id).await?;
    let user = CurrentUser { id, email: email_db, name, grants, token_hash };
    let me = me_of(&state, &user).await?;
    let mut response = Json(LoginOutput { token: token.clone(), user: me }).into_response();
    response.headers_mut().insert(SET_COOKIE, session_cookie(&state, &token, SESSION_DAYS * 24 * 3600));
    Ok(response)
}

pub async fn logout(State(state): State<AppState>, user: CurrentUser) -> AppResult<Response> {
    sqlx::query("delete from sessions where token_hash = $1").bind(&user.token_hash).execute(&state.db).await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(SET_COOKIE, session_cookie(&state, "", 0));
    Ok(response)
}

pub async fn me(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Me>> {
    Ok(Json(me_of(&state, &user).await?))
}

/// Hashes a password on the blocking pool, bounded by the shared Argon2 semaphore.
pub async fn hash_limited(state: &AppState, password: String) -> AppResult<String> {
    let permit = state.password_permits.clone().acquire_owned().await.map_err(AppError::internal)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hash_password(&password)
    })
    .await
    .map_err(AppError::internal)?
}

/// Creates the first admin from BOOTSTRAP_ADMIN_EMAIL / BOOTSTRAP_ADMIN_PASSWORD when no user exists yet.
pub async fn bootstrap_admin(state: &AppState) -> AppResult<()> {
    let Some((email, password)) = state.cfg.bootstrap_admin.clone() else { return Ok(()) };
    let (count,): (i64,) = sqlx::query_as("select count(*) from users").fetch_one(&state.db).await?;
    if count > 0 {
        return Ok(());
    }
    if password.chars().count() < 12 {
        return Err(AppError::Validation("BOOTSTRAP_ADMIN_PASSWORD needs at least 12 characters".into()));
    }
    let hash = hash_limited(state, password).await?;
    let (id,): (Uuid,) = sqlx::query_as("insert into users (email, name, password_hash) values ($1, 'Admin', $2) returning id")
        .bind(normalize_email(&email))
        .bind(hash)
        .fetch_one(&state.db)
        .await?;
    sqlx::query("insert into role_assignments (role_id, user_id) select id, $1 from roles where key = 'admin'")
        .bind(id)
        .execute(&state.db)
        .await?;
    tracing::info!(%email, "created bootstrap admin");
    Ok(())
}
