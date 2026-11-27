//! Shared text templates and hashtag sets.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::trimmed;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Serialize, sqlx::FromRow)]
pub struct Template {
    id: Uuid,
    kind: String,
    name: String,
    body: String,
    updated_at: DateTime<Utc>,
}

const COLUMNS: &str = "id, kind, name, body, updated_at";

pub async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Template>>> {
    user.grants.require_anywhere("post.view")?;
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!("select {COLUMNS} from templates order by kind, name"))).fetch_all(&state.db).await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct Input {
    kind: Option<String>,
    name: Option<String>,
    body: Option<String>,
}

fn body(value: &str) -> AppResult<String> {
    if value.chars().count() > 5000 {
        return Err(AppError::Validation("Der Text ist zu lang (maximal 5.000 Zeichen)".into()));
    }
    Ok(value.to_owned())
}

pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(input): Json<Input>) -> AppResult<(StatusCode, Json<Template>)> {
    user.grants.require_anywhere("post.create")?;
    let kind = input.kind.unwrap_or_default();
    if kind != "text" && kind != "hashtags" {
        return Err(AppError::Validation("Art muss text oder hashtags sein".into()));
    }
    let name = trimmed(input.name.as_deref().unwrap_or(""), "Name", 80)?;
    let text = body(input.body.as_deref().unwrap_or(""))?;
    let row = sqlx::query_as(sqlx::AssertSqlSafe(format!("insert into templates (kind, name, body, created_by) values ($1, $2, $3, $4) returning {COLUMNS}")))
        .bind(kind)
        .bind(name)
        .bind(text)
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(row)))
}

pub async fn update(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<Input>) -> AppResult<Json<Template>> {
    user.grants.require_anywhere("post.create")?;
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 80)).transpose()?;
    let text = input.body.as_deref().map(body).transpose()?;
    let row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "update templates set name = coalesce($2, name), body = coalesce($3, body), updated_at = now() where id = $1 returning {COLUMNS}"
    )))
    .bind(id)
    .bind(name)
    .bind(text)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(row))
}

pub async fn delete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.grants.require_anywhere("post.create")?;
    let r = sqlx::query("delete from templates where id = $1").bind(id).execute(&state.db).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}
