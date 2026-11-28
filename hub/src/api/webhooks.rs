//! Admin CRUD for Discord / Slack webhooks (`admin.access` + `integration.manage`). The URL is write-only.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{admin, trimmed};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::notify::{self, EVENTS, Message};
use crate::state::AppState;

const PERMISSION: &str = "integration.manage";

#[derive(Serialize, sqlx::FromRow)]
pub struct Webhook {
    id: Uuid,
    name: String,
    kind: String,
    /// Host of the URL; the URL itself is never returned.
    url_hint: String,
    events: Vec<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    last_status: Option<String>,
    last_error: Option<String>,
    last_at: Option<DateTime<Utc>>,
}

const SELECT: &str = "select w.id, w.name, w.kind, w.url_hint, w.events, w.active, w.created_at, w.updated_at,
        l.status as last_status, l.last_error, l.created_at as last_at
     from webhooks w
     left join lateral (select status, last_error, created_at from notification_log n where n.webhook_id = w.id
                        order by created_at desc limit 1) l on true";

async fn load(state: &AppState, id: Uuid) -> AppResult<Webhook> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} where w.id = $1"))).bind(id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)
}

pub async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Webhook>>> {
    admin(&user, PERMISSION)?;
    Ok(Json(sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} order by w.name"))).fetch_all(&state.db).await?))
}

#[derive(Serialize)]
pub struct EventInfo {
    key: &'static str,
    label: &'static str,
}

pub async fn events(user: CurrentUser) -> AppResult<Json<Vec<EventInfo>>> {
    admin(&user, PERMISSION)?;
    Ok(Json(EVENTS.iter().map(|(key, label)| EventInfo { key, label }).collect()))
}

#[derive(Deserialize)]
pub struct Input {
    name: Option<String>,
    kind: Option<String>,
    url: Option<String>,
    events: Option<Vec<String>>,
    active: Option<bool>,
}

fn events_of(list: &[String]) -> AppResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for e in list {
        if !notify::is_event(e) {
            return Err(AppError::Validation(format!("Unbekanntes Ereignis: {e}")));
        }
        if !out.contains(e) {
            out.push(e.clone());
        }
    }
    Ok(out)
}

pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(input): Json<Input>) -> AppResult<(StatusCode, Json<Webhook>)> {
    admin(&user, PERMISSION)?;
    let name = trimmed(input.name.as_deref().unwrap_or(""), "Name", 80)?;
    let kind = input.kind.unwrap_or_default();
    let url = input.url.unwrap_or_default();
    let hint = notify::validate_url(&kind, &url)?;
    let events = events_of(&input.events.unwrap_or_else(|| EVENTS.iter().map(|(k, _)| (*k).to_owned()).collect()))?;
    let enc = state.crypto.encrypt(url.trim())?;
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into webhooks (name, kind, url_enc, url_hint, events, active, created_by) values ($1, $2, $3, $4, $5, $6, $7) returning id",
    )
    .bind(&name)
    .bind(&kind)
    .bind(enc)
    .bind(hint)
    .bind(&events)
    .bind(input.active.unwrap_or(true))
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;
    crate::audit::record(&state.db, Some(user.id), "webhook.create", Some(name), json!({ "webhook_id": id, "kind": kind })).await;
    Ok((StatusCode::CREATED, Json(load(&state, id).await?)))
}

pub async fn update(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<Input>) -> AppResult<Json<Webhook>> {
    admin(&user, PERMISSION)?;
    let old = load(&state, id).await?;
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 80)).transpose()?;
    let kind = input.kind.clone().unwrap_or(old.kind.clone());
    if kind != old.kind && input.url.is_none() {
        return Err(AppError::Validation("Beim Wechsel des Dienstes bitte auch die neue Adresse angeben".into()));
    }
    let secret = match &input.url {
        Some(url) => Some((state.crypto.encrypt(url.trim())?, notify::validate_url(&kind, url)?)),
        None => None,
    };
    let events = input.events.as_deref().map(events_of).transpose()?;
    sqlx::query(
        "update webhooks set name = coalesce($2, name), kind = $3, url_enc = coalesce($4, url_enc), url_hint = coalesce($5, url_hint),
                events = coalesce($6, events), active = coalesce($7, active), updated_at = now()
         where id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(&kind)
    .bind(secret.as_ref().map(|s| s.0.clone()))
    .bind(secret.as_ref().map(|s| s.1.clone()))
    .bind(events)
    .bind(input.active)
    .execute(&state.db)
    .await?;
    crate::audit::record(&state.db, Some(user.id), "webhook.update", Some(old.name), json!({ "webhook_id": id, "url_changed": secret.is_some() }))
        .await;
    Ok(Json(load(&state, id).await?))
}

pub async fn delete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    admin(&user, PERMISSION)?;
    let old = load(&state, id).await?;
    sqlx::query("delete from webhooks where id = $1").bind(id).execute(&state.db).await?;
    crate::audit::record(&state.db, Some(user.id), "webhook.delete", Some(old.name), json!({ "webhook_id": id })).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a test message right away (not queued) and reports the result.
pub async fn test(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    admin(&user, PERMISSION)?;
    let row: Option<(String, Vec<u8>)> = sqlx::query_as("select kind, url_enc from webhooks where id = $1").bind(id).fetch_optional(&state.db).await?;
    let (kind, enc) = row.ok_or(AppError::NotFound)?;
    let url = state.crypto.decrypt(&enc)?;
    let msg = Message {
        title: "Testnachricht von Fanout".into(),
        text: format!("{} hat die Benachrichtigungen getestet. Wenn du das liest, funktioniert es.", user.name),
        color: 0x09_69_da,
        ..Message::default()
    };
    notify::send(&kind, &url, &msg).await.map_err(|e| AppError::Platform(e.message))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Delivery {
    id: Uuid,
    event: String,
    status: String,
    attempts: i32,
    last_error: Option<String>,
    created_at: DateTime<Utc>,
    sent_at: Option<DateTime<Utc>>,
    next_attempt_at: DateTime<Utc>,
}

/// The last 50 deliveries of a webhook.
pub async fn deliveries(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Vec<Delivery>>> {
    admin(&user, PERMISSION)?;
    load(&state, id).await?;
    Ok(Json(
        sqlx::query_as(
            "select id, event, status, attempts, last_error, created_at, sent_at, next_attempt_at from notification_log
             where webhook_id = $1 order by created_at desc limit 50",
        )
        .bind(id)
        .fetch_all(&state.db)
        .await?,
    ))
}
