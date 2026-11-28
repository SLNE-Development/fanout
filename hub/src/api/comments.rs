//! Review comments on posts, optionally pinned to a timecode in the video (like Frame.io). Anyone who can see
//! the post may comment; authors edit and delete their own comments; resolving needs edit rights on the post.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::UserRef;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

const MAX_BODY: usize = 5000;
const MAX_TIMECODE_MS: i64 = 24 * 60 * 60 * 1000;

/// What the caller may do on a post (mirrors the checks in `posts.rs`).
pub(crate) struct PostAccess {
    pub channels: Vec<Uuid>,
    pub created_by: Uuid,
}

fn on_all(user: &CurrentUser, permission: &str, channels: &[Uuid]) -> bool {
    if channels.is_empty() { user.grants.has(permission) } else { channels.iter().all(|c| user.grants.has_on(permission, *c)) }
}

impl PostAccess {
    pub fn can_edit(&self, user: &CurrentUser) -> bool {
        (self.created_by == user.id && on_all(user, "post.edit.own", &self.channels)) || on_all(user, "post.edit.any", &self.channels)
    }
}

/// Loads the post's channels and owner; 404 when the post does not exist or the caller cannot see it.
pub(crate) async fn post_access(state: &AppState, user: &CurrentUser, post_id: Uuid) -> AppResult<PostAccess> {
    let row: Option<(Uuid,)> = sqlx::query_as("select created_by from posts where id = $1").bind(post_id).fetch_optional(&state.db).await?;
    let (created_by,) = row.ok_or(AppError::NotFound)?;
    let channels: Vec<Uuid> = sqlx::query_as::<_, (Uuid,)>("select channel_id from post_targets where post_id = $1")
        .bind(post_id)
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .map(|(c,)| c)
        .collect();
    let visible = user.grants.has("post.view") || channels.iter().any(|c| user.grants.has_on("post.view", *c));
    if !visible {
        return Err(AppError::NotFound);
    }
    Ok(PostAccess { channels, created_by })
}

#[derive(Serialize)]
pub struct Comment {
    id: Uuid,
    post_id: Uuid,
    parent_id: Option<Uuid>,
    author: Option<UserRef>,
    body: String,
    timecode_ms: Option<i32>,
    resolved: bool,
    resolved_at: Option<DateTime<Utc>>,
    resolved_by: Option<UserRef>,
    created_at: DateTime<Utc>,
    edited_at: Option<DateTime<Utc>>,
    /// Only on top-level comments.
    #[serde(skip_serializing_if = "Option::is_none")]
    replies: Option<Vec<Comment>>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    post_id: Uuid,
    parent_id: Option<Uuid>,
    author_id: Option<Uuid>,
    body: String,
    timecode_ms: Option<i32>,
    resolved_at: Option<DateTime<Utc>>,
    resolved_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    edited_at: Option<DateTime<Utc>>,
}

const COLUMNS: &str = "id, post_id, parent_id, author_id, body, timecode_ms, resolved_at, resolved_by, created_at, edited_at";

async fn users(state: &AppState, rows: &[Row]) -> AppResult<HashMap<Uuid, UserRef>> {
    let ids: Vec<Uuid> = rows.iter().flat_map(|r| [r.author_id, r.resolved_by]).flatten().collect();
    let users: Vec<UserRef> = sqlx::query_as("select id, name, email from users where id = any($1)").bind(&ids).fetch_all(&state.db).await?;
    Ok(users.into_iter().map(|u| (u.id, u)).collect())
}

fn to_comment(r: Row, users: &HashMap<Uuid, UserRef>, replies: Option<Vec<Comment>>) -> Comment {
    Comment {
        id: r.id,
        post_id: r.post_id,
        parent_id: r.parent_id,
        author: r.author_id.and_then(|a| users.get(&a).cloned()),
        body: r.body,
        timecode_ms: r.timecode_ms,
        resolved: r.resolved_at.is_some(),
        resolved_at: r.resolved_at,
        resolved_by: r.resolved_by.and_then(|a| users.get(&a).cloned()),
        created_at: r.created_at,
        edited_at: r.edited_at,
        replies,
    }
}

async fn load_one(state: &AppState, post_id: Uuid, id: Uuid) -> AppResult<Row> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("select {COLUMNS} from post_comments where id = $1 and post_id = $2")))
        .bind(id)
        .bind(post_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(AppError::NotFound)
}

async fn respond_one(state: &AppState, row: Row) -> AppResult<Comment> {
    let users = users(state, std::slice::from_ref(&row)).await?;
    let replies = if row.parent_id.is_none() { Some(vec![]) } else { None };
    let mut c = to_comment(row, &users, replies);
    if c.parent_id.is_none() {
        // A freshly loaded thread root: include its replies.
        let all = thread_list(state, c.post_id).await?;
        if let Some(found) = all.into_iter().find(|t| t.id == c.id) {
            c = found;
        }
    }
    Ok(c)
}

/// Threads ordered by timecode (comments without one last), then creation time; replies by creation time.
async fn thread_list(state: &AppState, post_id: Uuid) -> AppResult<Vec<Comment>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "select {COLUMNS} from post_comments where post_id = $1 order by timecode_ms nulls last, created_at"
    )))
    .bind(post_id)
    .fetch_all(&state.db)
    .await?;
    let users = users(state, &rows).await?;
    let (roots, replies): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|r| r.parent_id.is_none());
    let mut by_parent: HashMap<Uuid, Vec<Row>> = HashMap::new();
    for r in replies {
        by_parent.entry(r.parent_id.unwrap_or_default()).or_default().push(r);
    }
    Ok(roots
        .into_iter()
        .map(|root| {
            let mut kids = by_parent.remove(&root.id).unwrap_or_default();
            kids.sort_by_key(|k| k.created_at);
            let kids = kids.into_iter().map(|k| to_comment(k, &users, None)).collect();
            to_comment(root, &users, Some(kids))
        })
        .collect())
}

pub async fn list(State(state): State<AppState>, user: CurrentUser, Path(post_id): Path<Uuid>) -> AppResult<Json<Vec<Comment>>> {
    post_access(&state, &user, post_id).await?;
    Ok(Json(thread_list(&state, post_id).await?))
}

fn body(value: &str) -> AppResult<String> {
    let v = value.trim();
    if v.is_empty() {
        return Err(AppError::Validation("Der Kommentar darf nicht leer sein".into()));
    }
    if v.chars().count() > MAX_BODY {
        return Err(AppError::Validation("Der Kommentar ist zu lang (maximal 5.000 Zeichen)".into()));
    }
    Ok(v.to_owned())
}

fn timecode(value: Option<i64>) -> AppResult<Option<i32>> {
    match value {
        None => Ok(None),
        Some(t) if (0..=MAX_TIMECODE_MS).contains(&t) => Ok(Some(t as i32)),
        Some(_) => Err(AppError::Validation("Ungültige Zeitmarke".into())),
    }
}

#[derive(Deserialize)]
pub struct CreateInput {
    body: Option<String>,
    timecode_ms: Option<i64>,
    parent_id: Option<Uuid>,
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(post_id): Path<Uuid>,
    Json(input): Json<CreateInput>,
) -> AppResult<(StatusCode, Json<Comment>)> {
    post_access(&state, &user, post_id).await?;
    let text = body(input.body.as_deref().unwrap_or(""))?;
    let tc = timecode(input.timecode_ms)?;
    // Replies are one level deep: answering a reply attaches to its thread root.
    let parent = match input.parent_id {
        None => None,
        Some(p) => {
            let row: Option<(Option<Uuid>,)> = sqlx::query_as("select parent_id from post_comments where id = $1 and post_id = $2")
                .bind(p)
                .bind(post_id)
                .fetch_optional(&state.db)
                .await?;
            let (grand,) = row.ok_or_else(|| AppError::Validation("Der Kommentar, auf den du antwortest, existiert nicht".into()))?;
            Some(grand.unwrap_or(p))
        }
    };
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "insert into post_comments (post_id, parent_id, author_id, body, timecode_ms) values ($1, $2, $3, $4, $5) returning {COLUMNS}"
    )))
    .bind(post_id)
    .bind(parent)
    .bind(user.id)
    .bind(&text)
    .bind(tc)
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(respond_one(&state, row).await?)))
}

#[derive(Deserialize)]
pub struct UpdateInput {
    body: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    timecode_ms: Option<Option<i64>>,
}

fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((post_id, id)): Path<(Uuid, Uuid)>,
    Json(input): Json<UpdateInput>,
) -> AppResult<Json<Comment>> {
    post_access(&state, &user, post_id).await?;
    let existing = load_one(&state, post_id, id).await?;
    if existing.author_id != Some(user.id) {
        return Err(AppError::Forbidden);
    }
    let text = input.body.as_deref().map(body).transpose()?;
    let tc = input.timecode_ms.map(timecode).transpose()?;
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "update post_comments set body = coalesce($2, body),
                timecode_ms = case when $3 then $4 else timecode_ms end, edited_at = now()
         where id = $1 returning {COLUMNS}"
    )))
    .bind(id)
    .bind(text)
    .bind(tc.is_some())
    .bind(tc.flatten())
    .fetch_one(&state.db)
    .await?;
    Ok(Json(respond_one(&state, row).await?))
}

/// Authors delete their own comments; `post.edit.any` on the post's channels may delete any (moderation).
/// Deleting a thread root deletes its replies.
pub async fn delete(State(state): State<AppState>, user: CurrentUser, Path((post_id, id)): Path<(Uuid, Uuid)>) -> AppResult<StatusCode> {
    let access = post_access(&state, &user, post_id).await?;
    let existing = load_one(&state, post_id, id).await?;
    if existing.author_id != Some(user.id) && !on_all(&user, "post.edit.any", &access.channels) {
        return Err(AppError::Forbidden);
    }
    sqlx::query("delete from post_comments where id = $1").bind(id).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
pub struct ResolveInput {
    resolved: Option<bool>,
}

pub async fn resolve(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((post_id, id)): Path<(Uuid, Uuid)>,
    input: Option<Json<ResolveInput>>,
) -> AppResult<Json<Comment>> {
    let access = post_access(&state, &user, post_id).await?;
    if !access.can_edit(&user) {
        return Err(AppError::Forbidden);
    }
    load_one(&state, post_id, id).await?;
    let resolved = input.and_then(|i| i.0.resolved).unwrap_or(true);
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "update post_comments set
           resolved_at = case when $2 then coalesce(resolved_at, now()) else null end,
           resolved_by = case when $2 then coalesce(resolved_by, $3) else null end
         where id = $1 returning {COLUMNS}"
    )))
    .bind(id)
    .bind(resolved)
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(respond_one(&state, row).await?))
}
