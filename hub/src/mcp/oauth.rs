//! OAuth 2.1 authorization server for MCP connectors (claude.ai, Claude Desktop): metadata (RFC 8414, RFC 9728),
//! dynamic client registration (RFC 7591), authorization code with PKCE S256 and refresh tokens. Issued access
//! tokens are agent tokens (`api_tokens`, kind `agent`) of the user who consented. Paths live under `/oauth2/` so
//! they do not clash with the platform logins at `/oauth/{platform}/callback`.

use axum::Form;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Duration, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::audit;
use crate::auth::{CurrentUser, PeerIp, cookie_user, is_same_origin_write, verify_credentials};
use crate::crypto::{random_token, sha256};
use crate::error::AppError;
use crate::rbac::is_permission;
use crate::state::AppState;
use crate::tokens;

const ACCESS_TTL_SECS: i64 = 3600;
const REFRESH_TTL_DAYS: i64 = 30;
const CODE_TTL_MINUTES: i64 = 10;
const MAX_REDIRECT_URIS: usize = 10;

/// The Hub's base URL without trailing slash (issuer, resource base).
pub fn issuer(state: &AppState) -> String {
    state.cfg.public_base_url.as_str().trim_end_matches('/').to_owned()
}

fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn oauth_error(status: StatusCode, error: &str, description: &str) -> Response {
    no_store((status, Json(json!({ "error": error, "error_description": description }))).into_response())
}

// ---------- metadata ----------

pub async fn protected_resource(State(state): State<AppState>) -> Json<Value> {
    let base = issuer(&state);
    Json(json!({
        "resource": format!("{base}/mcp"),
        "authorization_servers": [base],
        "bearer_methods_supported": ["header"],
        "scopes_supported": ["fanout"],
        "resource_name": "Fanout",
    }))
}

pub async fn authorization_server(State(state): State<AppState>) -> Json<Value> {
    let base = issuer(&state);
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth2/authorize"),
        "token_endpoint": format!("{base}/oauth2/token"),
        "registration_endpoint": format!("{base}/oauth2/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": ["fanout"],
        "authorization_response_iss_parameter_supported": true,
    }))
}

// ---------- dynamic client registration ----------

#[derive(Deserialize)]
pub struct RegisterInput {
    client_name: Option<String>,
    #[serde(default)]
    redirect_uris: Vec<String>,
}

/// https everywhere, http only for loopback (native apps), private-use schemes for desktop apps (RFC 8252).
fn valid_redirect(uri: &str) -> bool {
    let Ok(url) = url::Url::parse(uri) else { return false };
    if url.fragment().is_some() {
        return false;
    }
    match url.scheme() {
        "https" => url.host().is_some(),
        "http" => matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
        "javascript" | "data" | "file" | "vbscript" | "about" | "blob" | "ftp" | "ws" | "wss" => false,
        _ => true,
    }
}

pub async fn register(State(state): State<AppState>, Json(input): Json<RegisterInput>) -> Response {
    if input.redirect_uris.is_empty() || input.redirect_uris.len() > MAX_REDIRECT_URIS || !input.redirect_uris.iter().all(|u| u.len() <= 2000 && valid_redirect(u)) {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_redirect_uri", "redirect_uris: https, http only for localhost");
    }
    let name: String = input.client_name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("MCP-Client").chars().take(100).collect();
    // Registrations that never led to a token are dropped after a day.
    let cleanup = sqlx::query(
        "delete from oauth_clients c where c.created_at < now() - interval '1 day'
           and not exists (select 1 from api_tokens t where t.oauth_client_id = c.id)",
    )
    .execute(&state.db)
    .await;
    if let Err(e) = cleanup {
        tracing::warn!(error = %e, "could not clean up oauth clients");
    }
    let client_id = random_token();
    let inserted = sqlx::query("insert into oauth_clients (client_id, name, redirect_uris) values ($1, $2, $3)")
        .bind(&client_id)
        .bind(&name)
        .bind(&input.redirect_uris)
        .execute(&state.db)
        .await;
    if let Err(e) = inserted {
        return AppError::from(e).into_response();
    }
    no_store(
        (
            StatusCode::CREATED,
            Json(json!({
                "client_id": client_id,
                "client_id_issued_at": Utc::now().timestamp(),
                "client_name": name,
                "redirect_uris": input.redirect_uris,
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            })),
        )
            .into_response(),
    )
}

// ---------- authorize ----------

#[derive(Deserialize, Clone, Default)]
pub struct AuthorizeParams {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    state: Option<String>,
    scope: Option<String>,
    resource: Option<String>,
    /// Consent form only.
    decision: Option<String>,
    email: Option<String>,
    password: Option<String>,
}

struct Client {
    id: Uuid,
    name: String,
    redirect_uri: String,
}

enum Invalid {
    /// No trustworthy redirect URI: show an error page.
    Page(&'static str),
    /// Report to the client via redirect.
    Redirect(String, &'static str, &'static str),
}

async fn client_for(state: &AppState, p: &AuthorizeParams) -> Result<Client, Invalid> {
    let client_id = p.client_id.as_deref().ok_or(Invalid::Page("Es fehlt die Kennung der Anwendung."))?;
    let row: Option<(Uuid, String, Vec<String>)> = sqlx::query_as("select id, name, redirect_uris from oauth_clients where client_id = $1")
        .bind(client_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| Invalid::Page("Interner Fehler."))?;
    let (id, name, uris) = row.ok_or(Invalid::Page("Diese Anwendung ist nicht (mehr) registriert. Verbinde sie bitte neu."))?;
    let redirect_uri = match &p.redirect_uri {
        Some(uri) if uris.contains(uri) => uri.clone(),
        None if uris.len() == 1 => uris[0].clone(),
        _ => return Err(Invalid::Page("Die Rücksprungadresse passt nicht zur registrierten Anwendung.")),
    };
    if p.response_type.as_deref() != Some("code") {
        return Err(Invalid::Redirect(redirect_uri, "unsupported_response_type", "response_type must be code"));
    }
    if p.code_challenge.as_deref().is_none_or(|c| c.len() < 43 || c.len() > 128) || p.code_challenge_method.as_deref() != Some("S256") {
        return Err(Invalid::Redirect(redirect_uri, "invalid_request", "PKCE with S256 is required"));
    }
    Ok(Client { id, name, redirect_uri })
}

fn with_params(redirect_uri: &str, params: &[(&str, &str)]) -> String {
    let mut url = url::Url::parse(redirect_uri).expect("validated redirect uri");
    {
        let mut q = url.query_pairs_mut();
        for (k, v) in params {
            q.append_pair(k, v);
        }
    }
    url.to_string()
}

fn redirect_error(state: &AppState, redirect_uri: &str, error: &str, description: &str, client_state: Option<&str>) -> Response {
    let iss = issuer(state);
    let mut params = vec![("error", error), ("error_description", description), ("iss", iss.as_str())];
    if let Some(s) = client_state {
        params.push(("state", s));
    }
    Redirect::to(&with_params(redirect_uri, &params)).into_response()
}

fn invalid(state: &AppState, e: Invalid, client_state: Option<&str>) -> Response {
    match e {
        Invalid::Page(message) => page(StatusCode::BAD_REQUEST, "Verbindung nicht möglich", &format!("<p>{}</p>", esc(message)), None),
        Invalid::Redirect(uri, error, description) => redirect_error(state, &uri, error, description, client_state),
    }
}

/// Permission keys requested in `scope` (other values such as `fanout` mean "everything the user may do").
fn requested_scopes(scope: Option<&str>) -> Option<Vec<String>> {
    let scopes: Vec<String> = scope.unwrap_or("").split_whitespace().filter(|s| is_permission(s)).map(str::to_owned).collect();
    (!scopes.is_empty()).then_some(scopes)
}

pub async fn authorize_page(State(state): State<AppState>, headers: HeaderMap, uri: Uri, Query(p): Query<AuthorizeParams>) -> Response {
    let client = match client_for(&state, &p).await {
        Ok(c) => c,
        Err(e) => return invalid(&state, e, p.state.as_deref()),
    };
    let user = cookie_user(&state, &headers).await;
    // The session cookie is SameSite=Strict, so it is missing when the browser comes from the MCP client's site.
    // Reloading the page from our own origin once makes the browser send it.
    let query = uri.query().unwrap_or("");
    if user.is_none() && !query.split('&').any(|kv| kv == "_r=1") {
        let target = format!("/oauth2/authorize?{query}&_r=1");
        return page(
            StatusCode::OK,
            "Weiterleitung …",
            "<p>Einen Moment …</p>",
            Some(&format!("<meta http-equiv=\"refresh\" content=\"0;url={}\">", esc(&target))),
        );
    }
    consent(&state, &client, &p, user.as_ref(), None)
}

fn form_action_source(redirect_uri: &str) -> String {
    match url::Url::parse(redirect_uri) {
        Ok(u) if u.scheme() == "https" || u.scheme() == "http" => u.origin().ascii_serialization(),
        Ok(u) => format!("{}:", u.scheme()),
        Err(_) => String::new(),
    }
}

fn consent(state: &AppState, client: &Client, p: &AuthorizeParams, user: Option<&CurrentUser>, error: Option<&str>) -> Response {
    let hidden = |name: &str, value: Option<&str>| {
        value.map(|v| format!("<input type=\"hidden\" name=\"{name}\" value=\"{}\">", esc(v))).unwrap_or_default()
    };
    let fields = [
        hidden("response_type", Some("code")),
        hidden("client_id", p.client_id.as_deref()),
        hidden("redirect_uri", Some(&client.redirect_uri)),
        hidden("code_challenge", p.code_challenge.as_deref()),
        hidden("code_challenge_method", p.code_challenge_method.as_deref()),
        hidden("state", p.state.as_deref()),
        hidden("scope", p.scope.as_deref()),
        hidden("resource", p.resource.as_deref()),
    ]
    .concat();
    // https: the host name; other schemes (desktop apps, loopback) with scheme and port so nothing is hidden.
    let host = match url::Url::parse(&client.redirect_uri) {
        Ok(u) if u.scheme() == "https" && u.port().is_none() => u.host_str().unwrap_or_default().to_owned(),
        Ok(u) => format!("{}://{}{}", u.scheme(), u.host_str().unwrap_or_default(), u.port().map(|p| format!(":{p}")).unwrap_or_default()),
        Err(_) => client.redirect_uri.clone(),
    };
    let who = match user {
        Some(u) => format!("<p class=\"meta\">Angemeldet als <strong>{}</strong> ({})</p>", esc(&u.name), esc(&u.email)),
        None => "<p class=\"meta\">Melde dich mit deinem Fanout-Konto an.</p>\
                 <label>E-Mail<input type=\"email\" name=\"email\" autocomplete=\"username\" required></label>\
                 <label>Passwort<input type=\"password\" name=\"password\" autocomplete=\"current-password\" required></label>"
            .to_owned(),
    };
    let scopes = match requested_scopes(p.scope.as_deref()) {
        Some(s) => format!("mit diesen Berechtigungen (soweit du sie hast): {}", esc(&s.join(", "))),
        None => "mit deinen Berechtigungen".to_owned(),
    };
    let error = error.map(|e| format!("<p class=\"error\">{}</p>", esc(e))).unwrap_or_default();
    let body = format!(
        "<h1>Zugriff erlauben?</h1>\
         <p><strong>„{client}“</strong> möchte in deinem Namen auf Fanout zugreifen – {scopes}.</p>\
         <p class=\"host\">Weiterleitung an <strong>{host}</strong><br><span class=\"meta\">Lass nur zu, wenn du diese Adresse kennst.</span></p>\
         <p>Die Anwendung kann Posts, Kanäle, Vorlagen und Analytics lesen und Entwürfe anlegen. Freigeben, Planen, \
         Veröffentlichen und Löschen schlägt sie nur vor; das bestätigst du selbst in Fanout.</p>\
         <p class=\"meta\">Den Zugriff kannst du jederzeit unter deinen Zugriffstoken widerrufen.</p>\
         {error}<form method=\"post\" action=\"/oauth2/authorize\">{fields}{who}\
         <div class=\"buttons\"><button name=\"decision\" value=\"allow\" class=\"primary\">{allow}</button>\
         <button name=\"decision\" value=\"deny\" formnovalidate>Ablehnen</button></div></form>",
        client = esc(&client.name),
        host = esc(&host),
        allow = if user.is_some() { "Zulassen" } else { "Anmelden und zulassen" },
    );
    let mut response = page(StatusCode::OK, "Zugriff erlauben", &body, None);
    let csp = format!(
        "default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'; form-action 'self' {}",
        form_action_source(&client.redirect_uri)
    );
    if let Ok(v) = HeaderValue::from_str(&csp) {
        response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
    }
    let _ = state;
    no_store(response)
}

pub async fn authorize_submit(State(state): State<AppState>, PeerIp(ip): PeerIp, headers: HeaderMap, Form(p): Form<AuthorizeParams>) -> Response {
    if !is_same_origin_write(&headers, &state) {
        return page(StatusCode::FORBIDDEN, "Nicht erlaubt", "<p>Die Anfrage kam nicht von dieser Seite.</p>", None);
    }
    let client = match client_for(&state, &p).await {
        Ok(c) => c,
        Err(e) => return invalid(&state, e, p.state.as_deref()),
    };
    if p.decision.as_deref() != Some("allow") {
        return redirect_error(&state, &client.redirect_uri, "access_denied", "The user denied access", p.state.as_deref());
    }
    let user_id = match cookie_user(&state, &headers).await {
        Some(u) => u.id,
        None => {
            let (Some(email), Some(password)) = (p.email.clone(), p.password.clone()) else {
                return consent(&state, &client, &p, None, Some("Bitte E-Mail und Passwort angeben."));
            };
            match verify_credentials(&state, ip, &email, password).await {
                Ok((id, _, _)) => id,
                Err(e) => return consent(&state, &client, &p, None, Some(&e.to_string())),
            }
        }
    };
    let code = random_token();
    let inserted = sqlx::query(
        "insert into oauth_codes (code_hash, client_id, user_id, redirect_uri, code_challenge, scopes, resource, expires_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(sha256(code.as_bytes()))
    .bind(client.id)
    .bind(user_id)
    .bind(&client.redirect_uri)
    .bind(p.code_challenge.as_deref().unwrap_or_default())
    .bind(requested_scopes(p.scope.as_deref()))
    .bind(&p.resource)
    .bind(Utc::now() + Duration::minutes(CODE_TTL_MINUTES))
    .execute(&state.db)
    .await;
    if let Err(e) = inserted {
        return AppError::from(e).into_response();
    }
    audit::record(&state.db, Some(user_id), "oauth.authorize", Some(client.name.clone()), json!({ "client_id": client.id })).await;
    let iss = issuer(&state);
    let mut params = vec![("code", code.as_str()), ("iss", iss.as_str())];
    if let Some(s) = p.state.as_deref() {
        params.push(("state", s));
    }
    no_store(Redirect::to(&with_params(&client.redirect_uri, &params)).into_response())
}

// ---------- token ----------

#[derive(Deserialize)]
pub struct TokenInput {
    grant_type: String,
    client_id: Option<String>,
    code: Option<String>,
    redirect_uri: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
}

/// `(client, user, redirect_uri, code_challenge, scopes, expires_at)` of an authorization code.
type CodeRow = (Uuid, Uuid, String, String, Option<Vec<String>>, chrono::DateTime<Utc>);

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(sha256(verifier.as_bytes()))
}

async fn issue(state: &AppState, user_id: Uuid, client: (Uuid, String), scopes: Option<Vec<String>>) -> Result<Response, AppError> {
    let access = tokens::generate("mcp");
    let refresh = tokens::generate("rt");
    sqlx::query(
        "insert into api_tokens (user_id, name, kind, token_hash, scopes, expires_at, oauth_client_id, refresh_hash, refresh_expires_at)
         values ($1, $2, 'agent', $3, $4, $5, $6, $7, $8)",
    )
    .bind(user_id)
    .bind(format!("MCP: {}", client.1))
    .bind(sha256(access.as_bytes()))
    .bind(&scopes)
    .bind(Utc::now() + Duration::seconds(ACCESS_TTL_SECS))
    .bind(client.0)
    .bind(sha256(refresh.as_bytes()))
    .bind(Utc::now() + Duration::days(REFRESH_TTL_DAYS))
    .execute(&state.db)
    .await?;
    Ok(token_response(&access, &refresh, scopes))
}

fn token_response(access: &str, refresh: &str, scopes: Option<Vec<String>>) -> Response {
    no_store(
        Json(json!({
            "access_token": access,
            "token_type": "Bearer",
            "expires_in": ACCESS_TTL_SECS,
            "refresh_token": refresh,
            "scope": scopes.map(|s| s.join(" ")).unwrap_or_else(|| "fanout".into()),
        }))
        .into_response(),
    )
}

pub async fn token(State(state): State<AppState>, Form(input): Form<TokenInput>) -> Response {
    match token_inner(&state, input).await {
        Ok(response) => response,
        Err(e) => e,
    }
}

// Both arms are complete HTTP responses (success or an RFC 6749 error); boxing them would only add noise.
#[allow(clippy::result_large_err)]
async fn token_inner(state: &AppState, input: TokenInput) -> Result<Response, Response> {
    let internal = |e: AppError| e.into_response();
    let grant = |d: &str| oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", d);
    let _ = sqlx::query("delete from oauth_codes where expires_at < now()").execute(&state.db).await;
    let _ = sqlx::query("delete from api_tokens where oauth_client_id is not null and refresh_expires_at < now()").execute(&state.db).await;

    let client_id = input.client_id.as_deref().ok_or_else(|| oauth_error(StatusCode::UNAUTHORIZED, "invalid_client", "client_id missing"))?;
    let client: Option<(Uuid, String)> = sqlx::query_as("select id, name from oauth_clients where client_id = $1")
        .bind(client_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| internal(e.into()))?;
    let client = client.ok_or_else(|| oauth_error(StatusCode::UNAUTHORIZED, "invalid_client", "unknown client"))?;

    match input.grant_type.as_str() {
        "authorization_code" => {
            let code = input.code.as_deref().ok_or_else(|| grant("code missing"))?;
            let verifier = input.code_verifier.as_deref().ok_or_else(|| grant("code_verifier missing"))?;
            // Deleting makes the code single-use even under concurrent requests.
            let row: Option<CodeRow> = sqlx::query_as(
                "delete from oauth_codes where code_hash = $1 returning client_id, user_id, redirect_uri, code_challenge, scopes, expires_at",
            )
            .bind(sha256(code.as_bytes()))
            .fetch_optional(&state.db)
            .await
            .map_err(|e| internal(e.into()))?;
            let (code_client, user_id, redirect_uri, challenge, scopes, expires_at) = row.ok_or_else(|| grant("invalid code"))?;
            if code_client != client.0 || expires_at < Utc::now() {
                return Err(grant("invalid code"));
            }
            if input.redirect_uri.as_deref().is_some_and(|r| r != redirect_uri) {
                return Err(grant("redirect_uri mismatch"));
            }
            if verifier.len() < 43 || verifier.len() > 128 || pkce_challenge(verifier) != challenge {
                return Err(grant("PKCE verification failed"));
            }
            let (active,): (bool,) = sqlx::query_as("select is_active from users where id = $1")
                .bind(user_id)
                .fetch_one(&state.db)
                .await
                .map_err(|e| internal(e.into()))?;
            if !active {
                return Err(grant("user inactive"));
            }
            issue(state, user_id, client, scopes).await.map_err(internal)
        }
        "refresh_token" => {
            let refresh = input.refresh_token.as_deref().ok_or_else(|| grant("refresh_token missing"))?;
            // Rotation in place: one conditional update swaps both hashes, so the old refresh token is dead at once
            // and the token keeps its id (open proposals of the connection stay valid; revoking it voids them).
            let access = tokens::generate("mcp");
            let next = tokens::generate("rt");
            let row: Option<(Option<Vec<String>>,)> = sqlx::query_as(
                "update api_tokens t set token_hash = $3, expires_at = $4, refresh_hash = $5, refresh_expires_at = $6
                 from users u
                 where t.refresh_hash = $1 and t.oauth_client_id = $2 and t.refresh_expires_at > now()
                   and u.id = t.user_id and u.is_active
                 returning t.scopes",
            )
            .bind(sha256(refresh.as_bytes()))
            .bind(client.0)
            .bind(sha256(access.as_bytes()))
            .bind(Utc::now() + Duration::seconds(ACCESS_TTL_SECS))
            .bind(sha256(next.as_bytes()))
            .bind(Utc::now() + Duration::days(REFRESH_TTL_DAYS))
            .fetch_optional(&state.db)
            .await
            .map_err(|e| internal(e.into()))?;
            let (scopes,) = row.ok_or_else(|| grant("invalid refresh token"))?;
            Ok(token_response(&access, &next, scopes))
        }
        _ => Err(oauth_error(StatusCode::BAD_REQUEST, "unsupported_grant_type", "authorization_code or refresh_token")),
    }
}

// ---------- page ----------

fn esc(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// Small German page in the style of the legal pages.
fn page(status: StatusCode, title: &str, body: &str, head: Option<&str>) -> Response {
    let html = format!(
        r##"<!doctype html>
<html lang="de">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
{head}
<title>{title} · Fanout</title>
<style>
  :root {{ color-scheme: dark; }}
  body {{ margin: 0; background: #0b0d10; color: #e6eaee; font: 15px/1.6 system-ui, -apple-system, "Segoe UI", sans-serif; }}
  main {{ max-width: 520px; margin: 0 auto; padding: 48px 20px 80px; }}
  header {{ display: flex; align-items: center; gap: 10px; margin-bottom: 32px; }}
  header span {{ font-weight: 700; font-size: 18px; }}
  h1 {{ font-size: 24px; margin: 0 0 12px; }}
  p {{ color: #c9d1d9; }}
  .meta {{ color: #98a4b0; font-size: 13px; }}
  .error {{ color: #ff8a80; }}
  .host {{ padding: 12px 14px; border: 1px solid #2b333c; border-radius: 8px; background: #12161b; }}
  .host strong {{ font-size: 17px; color: #e6eaee; word-break: break-all; }}
  label {{ display: block; margin: 12px 0; font-size: 13px; color: #98a4b0; }}
  input {{ display: block; width: 100%; box-sizing: border-box; margin-top: 4px; padding: 10px 12px; border-radius: 8px;
           border: 1px solid #2b333c; background: #12161b; color: #e6eaee; font: inherit; }}
  .buttons {{ display: flex; gap: 12px; margin-top: 24px; }}
  button {{ padding: 10px 18px; border-radius: 8px; border: 1px solid #2b333c; background: #12161b; color: #e6eaee;
            font: inherit; cursor: pointer; }}
  button.primary {{ background: #b8f03c; border-color: #b8f03c; color: #131a03; font-weight: 600; }}
</style>
</head>
<body>
<main>
<header>
  <svg width="28" height="28" viewBox="0 0 64 64" aria-hidden="true"><rect width="64" height="64" rx="10" fill="#b8f03c"/><g stroke="#131a03" stroke-width="5" stroke-linecap="round" fill="none"><path d="M19 32 44 17"/><path d="M19 32h25"/><path d="M19 32l25 15"/></g><circle cx="18" cy="32" r="7" fill="#131a03"/><circle cx="46" cy="17" r="4.5" fill="#131a03"/><circle cx="46" cy="32" r="4.5" fill="#131a03"/><circle cx="46" cy="47" r="4.5" fill="#131a03"/></svg>
  <span>Fanout</span>
</header>
{body}
</main>
</body>
</html>"##,
        head = head.unwrap_or(""),
    );
    let mut response = (status, Html(html)).into_response();
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_rules() {
        assert!(valid_redirect("https://claude.ai/api/mcp/auth_callback"));
        assert!(valid_redirect("http://localhost:6274/oauth/callback"));
        assert!(valid_redirect("http://127.0.0.1:33418/callback"));
        assert!(valid_redirect("cursor://anysphere.cursor-retrieval/oauth/callback"));
        assert!(!valid_redirect("http://evil.example/callback"));
        assert!(!valid_redirect("javascript:alert(1)"));
        assert!(!valid_redirect("https://claude.ai/cb#frag"));
    }

    #[test]
    fn pkce_matches_rfc7636_example() {
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn scopes_keep_only_permissions() {
        assert_eq!(requested_scopes(Some("fanout mcp")), None);
        assert_eq!(requested_scopes(Some("fanout post.view")), Some(vec!["post.view".to_owned()]));
    }
}
