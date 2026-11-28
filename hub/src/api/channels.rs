//! Connected platform accounts: OAuth connect flow, listing and disconnecting.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Redirect;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{ChannelRef, UserRef, admin, channel_status, trimmed};
use crate::audit;
use crate::auth::CurrentUser;
use crate::crypto::random_token;
use crate::error::{AppError, AppResult};
use crate::platforms::{self, Platform};
use crate::state::AppState;

/// One platform app as the admin UI sees it. Client id, secret and configuration id are write-only and never returned.
#[derive(Serialize)]
pub struct PlatformInfo {
    platform: &'static str,
    configured: bool,
    /// Whether a Facebook Login for Business configuration id is stored (only Instagram uses one).
    has_config_id: bool,
    redirect_uri: String,
    updated_at: Option<DateTime<Utc>>,
    updated_by: Option<UserRef>,
}

pub async fn list_platforms(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<PlatformInfo>>> {
    user.require("admin.access")?;
    let rows: Vec<(String, DateTime<Utc>, Option<Uuid>, Option<String>, Option<String>, bool)> = sqlx::query_as(
        "select a.platform, a.updated_at, u.id, u.name, u.email, a.config_id_enc is not null
         from platform_apps a left join users u on u.id = a.updated_by",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        Platform::ALL
            .iter()
            .map(|p| {
                let row = rows.iter().find(|r| r.0 == p.as_str());
                PlatformInfo {
                    platform: p.as_str(),
                    configured: row.is_some(),
                    has_config_id: row.is_some_and(|r| r.5),
                    redirect_uri: state.cfg.redirect_uri(p.as_str()),
                    updated_at: row.map(|r| r.1),
                    updated_by: row.and_then(|r| {
                        r.2.map(|id| UserRef { id, name: r.3.clone().unwrap_or_default(), email: r.4.clone().unwrap_or_default() })
                    }),
                }
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct PlatformAppInput {
    client_id: String,
    client_secret: String,
    /// Facebook Login for Business configuration id: required for Instagram, not accepted for other platforms.
    #[serde(default)]
    config_id: Option<String>,
}

/// Stores (or replaces) the OAuth app credentials of a platform, encrypted. Connected channels keep working.
/// Platform app credentials decide where every OAuth flow and token refresh goes, so only global admins may
/// change them – `channel.manage` alone would allow swapping in a foreign app.
fn require_platform_admin(user: &CurrentUser) -> AppResult<()> {
    admin(user, "channel.manage")?;
    if user.grants.global_admin { Ok(()) } else { Err(AppError::Forbidden) }
}

pub async fn save_platform_app(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(platform): Path<String>,
    Json(input): Json<PlatformAppInput>,
) -> AppResult<StatusCode> {
    require_platform_admin(&user)?;
    let platform = Platform::parse(&platform)?;
    let client_id = trimmed(&input.client_id, "Client-ID", 512)?;
    let client_secret = trimmed(&input.client_secret, "Client-Secret", 512)?;
    let config_id = input.config_id.as_deref().filter(|c| !c.trim().is_empty());
    let config_id = match (platform, config_id) {
        (Platform::Instagram, Some(c)) => Some(trimmed(c, "Konfigurations-ID", 512)?),
        (Platform::Instagram, None) => {
            return Err(AppError::Validation("Konfigurations-ID (Facebook Login for Business) darf nicht leer sein".into()));
        }
        (_, Some(_)) => return Err(AppError::Validation(format!("{} hat keine Konfigurations-ID", platform.label()))),
        (_, None) => None,
    };
    let id_enc = state.crypto.encrypt(&client_id)?;
    let secret_enc = state.crypto.encrypt(&client_secret)?;
    let config_enc = config_id.as_deref().map(|c| state.crypto.encrypt(c)).transpose()?;
    sqlx::query(
        "insert into platform_apps (platform, client_id_enc, client_secret_enc, config_id_enc, updated_by, updated_at)
         values ($1, $2, $3, $4, $5, now())
         on conflict (platform) do update set client_id_enc = excluded.client_id_enc,
             client_secret_enc = excluded.client_secret_enc, config_id_enc = excluded.config_id_enc,
             updated_by = excluded.updated_by, updated_at = now()",
    )
    .bind(platform.as_str())
    .bind(id_enc)
    .bind(secret_enc)
    .bind(config_enc)
    .bind(user.id)
    .execute(&state.db)
    .await?;
    // Never log the values themselves.
    audit::record(&state.db, Some(user.id), "platform_app.save", Some(platform.label().to_owned()), json!({ "platform": platform.as_str() }))
        .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes the credentials of a platform. Connected channels stay; connecting new ones fails until new credentials are stored.
pub async fn delete_platform_app(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(platform): Path<String>,
) -> AppResult<StatusCode> {
    require_platform_admin(&user)?;
    let platform = Platform::parse(&platform)?;
    let deleted = sqlx::query("delete from platform_apps where platform = $1")
        .bind(platform.as_str())
        .execute(&state.db)
        .await?
        .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound);
    }
    audit::record(&state.db, Some(user.id), "platform_app.delete", Some(platform.label().to_owned()), json!({ "platform": platform.as_str() }))
        .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Channel {
    id: Uuid,
    platform: String,
    display_name: String,
    external_id: String,
    connected_by: Option<UserRef>,
    connected_at: DateTime<Utc>,
    token_expires_at: Option<DateTime<Utc>>,
    scopes: Vec<String>,
    status: &'static str,
}

type ChannelRow = (
    Uuid,
    String,
    String,
    String,
    Option<Uuid>,
    Option<String>,
    Option<String>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    bool,
    Vec<String>,
);

async fn load_channels(state: &AppState) -> AppResult<Vec<Channel>> {
    let rows: Vec<ChannelRow> = sqlx::query_as(
        "select c.id, c.platform, c.display_name, c.external_id, u.id, u.name, u.email, c.connected_at,
                c.token_expires_at, c.refresh_expires_at, c.refresh_token is not null, c.scopes
         from channels c left join users u on u.id = c.connected_by
         where c.disconnected_at is null order by c.platform, c.display_name",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, platform, display_name, external_id, uid, uname, uemail, connected_at, expires, refresh_expires, has_refresh, scopes)| Channel {
            id,
            platform,
            display_name,
            external_id,
            connected_by: uid.map(|id| UserRef { id, name: uname.unwrap_or_default(), email: uemail.unwrap_or_default() }),
            connected_at,
            token_expires_at: expires,
            scopes,
            status: channel_status(expires, has_refresh, refresh_expires),
        })
        .collect())
}

pub async fn admin_channels(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Channel>>> {
    user.require("admin.access")?;
    Ok(Json(load_channels(&state).await?))
}

#[derive(Serialize)]
pub struct StudioChannel {
    #[serde(flatten)]
    channel: ChannelRef,
    status: &'static str,
}

/// Channels the user has any permission on.
pub async fn studio_channels(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<StudioChannel>>> {
    user.grants.require_anywhere("channel.view")?;
    let channels = load_channels(&state).await?;
    Ok(Json(
        channels
            .into_iter()
            .filter(|c| user.grants.has_on("channel.view", c.id))
            .map(|c| StudioChannel {
                channel: ChannelRef { id: c.id, platform: c.platform, display_name: c.display_name },
                status: c.status,
            })
            .collect(),
    ))
}

#[derive(Serialize)]
pub struct StartOutput {
    url: String,
}

pub async fn oauth_start(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(platform): Path<String>,
) -> AppResult<Json<StartOutput>> {
    admin(&user, "channel.manage")?;
    let platform = Platform::parse(&platform)?;
    let app = platforms::require_app(&state, platform).await?;
    let token = random_token();
    sqlx::query("insert into oauth_states (state, platform, user_id) values ($1, $2, $3)")
        .bind(&token)
        .bind(platform.as_str())
        .bind(user.id)
        .execute(&state.db)
        .await?;
    let url = platforms::authorize_url(platform, &app, &state.cfg.redirect_uri(platform.as_str()), &token);
    Ok(Json(StartOutput { url }))
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

fn back_to_admin(query: &str) -> Redirect {
    Redirect::to(&format!("/channels?{query}"))
}

fn encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

/// The platform sends the browser back here after the user granted (or denied) access.
pub async fn oauth_callback(
    State(state): State<AppState>,
    Path(platform): Path<String>,
    Query(query): Query<CallbackQuery>,
) -> Redirect {
    match finish_oauth(&state, &platform, query).await {
        Ok((platform, names)) => back_to_admin(&format!("connected={}&name={}", platform.as_str(), encode(&names.join(", ")))),
        Err(message) => back_to_admin(&format!("error={}", encode(&message))),
    }
}

/// Exchanges the code and stores one channel per granted account (Instagram may grant several). Returns their names.
async fn finish_oauth(state: &AppState, platform: &str, query: CallbackQuery) -> Result<(Platform, Vec<String>), String> {
    let platform = Platform::parse(platform).map_err(|_| "Unbekannte Plattform".to_owned())?;
    let token = query.state.ok_or("Antwort ohne state")?;
    let row: Option<(String, Uuid)> =
        sqlx::query_as("delete from oauth_states where state = $1 and created_at > now() - interval '1 hour' returning platform, user_id")
            .bind(&token)
            .fetch_optional(&state.db)
            .await
            .map_err(|e| e.to_string())?;
    let (expected, user_id) = row.ok_or("Die Anmeldung ist abgelaufen – bitte erneut verbinden")?;
    if expected != platform.as_str() {
        return Err("Die Antwort passt nicht zur gestarteten Verbindung".into());
    }
    if let Some(err) = query.error {
        return Err(format!("{} hat die Verbindung abgelehnt: {}", platform.label(), query.error_description.unwrap_or(err)));
    }
    let code = query.code.ok_or("Antwort ohne Code")?;
    let (tokens, accounts) = platforms::exchange_code(state, platform, &code).await.map_err(|e| e.message)?;
    let access = state.crypto.encrypt(&tokens.access_token).map_err(|e| e.to_string())?;
    let refresh = tokens.refresh_token.as_deref().map(|r| state.crypto.encrypt(r)).transpose().map_err(|e| e.to_string())?;
    let mut names = Vec::new();
    for account in accounts {
        let (channel_id,): (Uuid,) = sqlx::query_as(
            "insert into channels (platform, external_id, display_name, access_token, refresh_token, token_expires_at,
                                   refresh_expires_at, scopes, connected_by)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             on conflict (platform, external_id) do update set
                 display_name = excluded.display_name, access_token = excluded.access_token,
                 refresh_token = coalesce(excluded.refresh_token, channels.refresh_token),
                 token_expires_at = excluded.token_expires_at, refresh_expires_at = excluded.refresh_expires_at,
                 scopes = excluded.scopes, connected_by = excluded.connected_by, connected_at = now(), disconnected_at = null
             returning id",
        )
        .bind(platform.as_str())
        .bind(&account.external_id)
        .bind(&account.display_name)
        .bind(&access)
        .bind(&refresh)
        .bind(tokens.expires_at)
        .bind(tokens.refresh_expires_at)
        .bind(&tokens.scopes)
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| e.to_string())?;
        audit::record(
            &state.db,
            Some(user_id),
            "channel.connect",
            Some(account.display_name.clone()),
            json!({ "channel_id": channel_id, "platform": platform.as_str() }),
        )
        .await;
        names.push(account.display_name);
    }
    Ok((platform, names))
}

pub async fn disconnect(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    admin(&user, "channel.manage")?;
    let row: Option<(String,)> = sqlx::query_as(
        "update channels set disconnected_at = now(), access_token = null, refresh_token = null
         where id = $1 and disconnected_at is null returning display_name",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (name,) = row.ok_or(AppError::NotFound)?;
    // Nothing is published to a disconnected channel any more.
    sqlx::query(
        "update jobs set status = 'failed', last_error = 'Kanal getrennt', updated_at = now()
         where status = 'queued' and target_id in (select id from post_targets where channel_id = $1)",
    )
    .bind(id)
    .execute(&state.db)
    .await?;
    let posts: Vec<(Uuid,)> = sqlx::query_as(
        "update post_targets set status = 'failed', error = 'Kanal getrennt'
         where channel_id = $1 and status in ('scheduled', 'pending', 'uploading', 'processing')
         returning post_id",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let mut posts: Vec<Uuid> = posts.into_iter().map(|(p,)| p).collect();
    posts.sort();
    posts.dedup();
    for post_id in posts {
        crate::scheduler::refresh_post_status(&state, post_id).await?;
    }
    audit::record(&state.db, Some(user.id), "channel.disconnect", Some(name), json!({ "channel_id": id })).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn studio_auth(state: &AppState, user: &CurrentUser, id: Uuid, platform: Platform) -> AppResult<platforms::ChannelAuth> {
    user.grants.require_on("post.create", id)?;
    let auth = platforms::channel_auth(state, id).await?;
    if auth.platform != platform {
        return Err(AppError::NotFound);
    }
    Ok(auth)
}

pub async fn tiktok_creator_info(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    let auth = studio_auth(&state, &user, id, Platform::TikTok).await?;
    let data = platforms::tiktok::creator_info(&state, &auth).await?;
    Ok(Json(json!({
        "creator_username": data["creator_username"].as_str().unwrap_or_default(),
        "privacy_level_options": data["privacy_level_options"].as_array().cloned().unwrap_or_default(),
        "comment_disabled": data["comment_disabled"].as_bool().unwrap_or(false),
        "duet_disabled": data["duet_disabled"].as_bool().unwrap_or(false),
        "stitch_disabled": data["stitch_disabled"].as_bool().unwrap_or(false),
        "max_video_post_duration_sec": data["max_video_post_duration_sec"].as_i64().unwrap_or(600),
    })))
}

#[derive(Serialize)]
pub struct Playlist {
    id: String,
    title: String,
}

pub async fn youtube_playlists(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<Playlist>>> {
    let auth = studio_auth(&state, &user, id, Platform::YouTube).await?;
    let lists = platforms::youtube::playlists(&state, &auth).await?;
    Ok(Json(lists.into_iter().map(|(id, title)| Playlist { id, title }).collect()))
}
