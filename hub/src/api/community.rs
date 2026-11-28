//! Community features: reminders for posts only a person can make (YouTube community posts) and the
//! comment inbox (YouTube, Instagram).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::ChannelRef;
use super::media::{MEDIA_COLUMNS, Media};
use crate::audit;
use crate::engage::comments::MANUAL_SYNC_EVERY_MINUTES;
use crate::engage::quota;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::platforms::{self, Platform};
use crate::scheduler::refresh_post_status;
use crate::state::AppState;

// ---------- manual tasks (YouTube community posts) ----------

#[derive(Serialize)]
pub struct ManualTask {
    id: Uuid,
    kind: String,
    post_id: Uuid,
    target_id: Uuid,
    channel: ChannelRef,
    title: String,
    /// `{ post_title, text, image_media_ids, poll_options }`
    payload: Value,
    images: Vec<Media>,
    deep_link: String,
    status: String,
    due_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    done_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct TaskRow {
    id: Uuid,
    kind: String,
    post_id: Uuid,
    target_id: Uuid,
    channel_id: Uuid,
    platform: String,
    display_name: String,
    title: String,
    payload: Value,
    deep_link: String,
    status: String,
    due_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    done_at: Option<DateTime<Utc>>,
}

const TASK_SELECT: &str = "select m.id, m.kind, m.post_id, m.target_id, m.channel_id, c.platform, c.display_name, m.title, m.payload,
        m.deep_link, m.status, m.due_at, m.created_at, m.done_at
 from manual_tasks m join channels c on c.id = m.channel_id";

async fn to_task(state: &AppState, r: TaskRow) -> AppResult<ManualTask> {
    let ids: Vec<Uuid> = r.payload["image_media_ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str()?.parse().ok()).collect();
    let mut images: Vec<Media> = sqlx::query_as(sqlx::AssertSqlSafe(format!("select {MEDIA_COLUMNS} from media where id = any($1)")))
        .bind(&ids)
        .fetch_all(&state.db)
        .await?;
    images.sort_by_key(|m| ids.iter().position(|i| *i == m.id));
    Ok(ManualTask {
        id: r.id,
        kind: r.kind,
        post_id: r.post_id,
        target_id: r.target_id,
        channel: ChannelRef { id: r.channel_id, platform: r.platform, display_name: r.display_name },
        title: r.title,
        payload: r.payload,
        images,
        deep_link: r.deep_link,
        status: r.status,
        due_at: r.due_at,
        created_at: r.created_at,
        done_at: r.done_at,
    })
}

#[derive(Deserialize)]
pub struct TaskQuery {
    status: Option<String>,
}

pub async fn list_tasks(State(state): State<AppState>, user: CurrentUser, Query(q): Query<TaskQuery>) -> AppResult<Json<Vec<ManualTask>>> {
    user.grants.require_anywhere("post.view")?;
    let status = q.status.unwrap_or_else(|| "open".into());
    let rows: Vec<TaskRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{TASK_SELECT} where ($1 = 'all' or m.status = $1) order by m.due_at desc limit 200"
    )))
    .bind(&status)
    .fetch_all(&state.db)
    .await?;
    let mut out = Vec::new();
    for r in rows.into_iter().filter(|r| user.grants.has_on("post.view", r.channel_id)) {
        out.push(to_task(&state, r).await?);
    }
    Ok(Json(out))
}

async fn load_task(state: &AppState, id: Uuid) -> AppResult<TaskRow> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{TASK_SELECT} where m.id = $1"))).bind(id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)
}

#[derive(Deserialize, Default)]
pub struct DoneInput {
    /// Link to the post on YouTube (optional).
    remote_url: Option<String>,
}

/// Someone posted it: the task is done and the target counts as published.
pub async fn task_done(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    input: Option<Json<DoneInput>>,
) -> AppResult<Json<ManualTask>> {
    let task = load_task(&state, id).await?;
    user.grants.require_on("post.publish", task.channel_id)?;
    let url = input.and_then(|i| i.0.remote_url).map(|u| u.trim().to_owned()).filter(|u| !u.is_empty());
    if let Some(u) = &url
        && (url::Url::parse(u).is_err() || !u.starts_with("https://"))
    {
        return Err(AppError::Validation("Der Link muss mit https:// beginnen".into()));
    }
    let r = sqlx::query("update manual_tasks set status = 'done', done_at = now(), done_by = $2 where id = $1 and status = 'open'")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::Conflict("Die Aufgabe ist schon erledigt".into()));
    }
    sqlx::query(
        "update post_targets set status = 'published', published_at = now(), error = null, remote_url = coalesce($2, remote_url)
         where id = $1 and status = 'manual'",
    )
    .bind(task.target_id)
    .bind(&url)
    .execute(&state.db)
    .await?;
    refresh_post_status(&state, task.post_id).await?;
    audit::record(&state.db, Some(user.id), "manual_task.done", Some(id.to_string()), json!({ "post_id": task.post_id })).await;
    Ok(Json(to_task(&state, load_task(&state, id).await?).await?))
}

/// It will not be posted: the task is dismissed and the target fails with a note.
pub async fn task_dismiss(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<ManualTask>> {
    let task = load_task(&state, id).await?;
    user.grants.require_on("post.publish", task.channel_id)?;
    let r = sqlx::query("update manual_tasks set status = 'dismissed', done_at = now(), done_by = $2 where id = $1 and status = 'open'")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::Conflict("Die Aufgabe ist schon erledigt".into()));
    }
    sqlx::query("update post_targets set status = 'failed', error = 'Der Community-Post wurde nicht gepostet' where id = $1 and status = 'manual'")
        .bind(task.target_id)
        .execute(&state.db)
        .await?;
    refresh_post_status(&state, task.post_id).await?;
    audit::record(&state.db, Some(user.id), "manual_task.dismiss", Some(id.to_string()), json!({ "post_id": task.post_id })).await;
    Ok(Json(to_task(&state, load_task(&state, id).await?).await?))
}

// ---------- comment inbox ----------

pub const SENTIMENTS: [&str; 4] = ["positive", "neutral", "negative", "question"];

#[derive(Serialize, sqlx::FromRow)]
pub struct Comment {
    id: Uuid,
    #[sqlx(skip)]
    channel: Option<ChannelRef>,
    #[serde(skip)]
    channel_id: Uuid,
    #[serde(skip)]
    platform: String,
    #[serde(skip)]
    display_name: String,
    remote_id: String,
    remote_media_id: String,
    post_id: Option<Uuid>,
    target_id: Option<Uuid>,
    post_title: Option<String>,
    author_name: String,
    text: String,
    like_count: i64,
    reply_count: i64,
    published_at: DateTime<Utc>,
    answered: bool,
    hidden: bool,
    done_at: Option<DateTime<Utc>>,
    sentiment: Option<String>,
    /// Link to the comment on the platform (YouTube) or to the post (Instagram).
    #[sqlx(skip)]
    url: Option<String>,
    #[serde(skip)]
    remote_url: Option<String>,
}

const COMMENT_SELECT: &str = "select k.id, k.channel_id, c.platform, c.display_name, k.remote_id, k.remote_media_id, t.post_id, k.target_id,
        p.title as post_title, k.author_name, k.text, k.like_count, k.reply_count, k.published_at, k.answered, k.hidden,
        k.done_at, k.sentiment, t.remote_url
 from comments k join channels c on c.id = k.channel_id
 left join post_targets t on t.id = k.target_id left join posts p on p.id = t.post_id";

fn finish(mut c: Comment) -> Comment {
    c.url = match c.platform.as_str() {
        "youtube" => Some(format!("https://www.youtube.com/watch?v={}&lc={}", c.remote_media_id, c.remote_id)),
        _ => c.remote_url.clone(),
    };
    c.channel = Some(ChannelRef { id: c.channel_id, platform: c.platform.clone(), display_name: c.display_name.clone() });
    c
}

#[derive(Deserialize)]
pub struct CommentQuery {
    /// `open` (default: not done), `done` or `all`.
    status: Option<String>,
    unanswered: Option<bool>,
    channel_id: Option<Uuid>,
    post_id: Option<Uuid>,
    /// A sentiment label or `none` (not labelled yet).
    sentiment: Option<String>,
    q: Option<String>,
    before: Option<DateTime<Utc>>,
    limit: Option<i64>,
}

pub async fn list_comments(State(state): State<AppState>, user: CurrentUser, Query(q): Query<CommentQuery>) -> AppResult<Json<Vec<Comment>>> {
    user.grants.require_anywhere("comment.view")?;
    let channels: Vec<Uuid> = sqlx::query_as::<_, (Uuid,)>("select id from channels")
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .map(|(id,)| id)
        .filter(|id| user.grants.has_on("comment.view", *id))
        .collect();
    let status = q.status.as_deref().unwrap_or("open");
    if !["open", "done", "all"].contains(&status) {
        return Err(AppError::Validation("Unbekannter Status".into()));
    }
    if let Some(s) = q.sentiment.as_deref()
        && s != "none"
        && !SENTIMENTS.contains(&s)
    {
        return Err(AppError::Validation("Unbekannte Stimmung".into()));
    }
    let rows: Vec<Comment> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{COMMENT_SELECT}
         where k.channel_id = any($1)
           and ($2 = 'all' or ($2 = 'open') = (k.done_at is null))
           and (not $3 or not k.answered)
           and ($4::uuid is null or k.channel_id = $4)
           and ($5::uuid is null or t.post_id = $5)
           and ($6::text is null or ($6 = 'none' and k.sentiment is null) or k.sentiment = $6)
           and ($7::text is null or k.text ilike '%' || $7 || '%' or k.author_name ilike '%' || $7 || '%')
           and ($8::timestamptz is null or k.published_at < $8)
         order by k.published_at desc limit $9"
    )))
    .bind(&channels)
    .bind(status)
    .bind(q.unanswered.unwrap_or(false))
    .bind(q.channel_id)
    .bind(q.post_id)
    .bind(q.sentiment)
    .bind(q.q.filter(|s| !s.trim().is_empty()).map(|s| s.replace(['%', '_'], "")))
    .bind(q.before)
    .bind(q.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows.into_iter().map(finish).collect()))
}

async fn load_comment(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<Comment> {
    let c: Comment = sqlx::query_as(sqlx::AssertSqlSafe(format!("{COMMENT_SELECT} where k.id = $1")))
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if !user.grants.has_on("comment.view", c.channel_id) {
        return Err(AppError::NotFound);
    }
    user.grants.require_on("comment.moderate", c.channel_id)?;
    Ok(c)
}

async fn respond(state: &AppState, id: Uuid) -> AppResult<Json<Comment>> {
    let c: Comment = sqlx::query_as(sqlx::AssertSqlSafe(format!("{COMMENT_SELECT} where k.id = $1"))).bind(id).fetch_one(&state.db).await?;
    Ok(Json(finish(c)))
}

async fn instagram_scopes(state: &AppState, channel_id: Uuid) -> AppResult<()> {
    let (scopes,): (Vec<String>,) = sqlx::query_as("select scopes from channels where id = $1").bind(channel_id).fetch_one(&state.db).await?;
    platforms::instagram::require_comments_permission(&scopes)?;
    Ok(())
}

#[derive(Deserialize)]
pub struct ReplyInput {
    text: String,
}

/// Replies as the channel; the comment counts as answered and done.
pub async fn reply(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<ReplyInput>) -> AppResult<Json<Comment>> {
    let c = load_comment(&state, &user, id).await?;
    let text = super::trimmed(&input.text, "Antwort", 2200)?;
    let auth = platforms::channel_auth(&state, c.channel_id).await?;
    let reply_id = match Platform::parse(&c.platform)? {
        Platform::YouTube => platforms::youtube::reply(&state, &auth, &c.remote_id, &text).await?,
        Platform::Instagram => {
            instagram_scopes(&state, c.channel_id).await?;
            platforms::instagram::reply(&state, &auth, &c.remote_id, &text).await?
        }
        Platform::TikTok => return Err(AppError::Conflict("TikTok-Kommentare lassen sich nicht beantworten".into())),
    };
    sqlx::query("update comments set answered = true, reply_count = reply_count + 1, done_at = coalesce(done_at, now()), done_by = coalesce(done_by, $2) where id = $1")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    audit::record(&state.db, Some(user.id), "comment.reply", Some(reply_id), json!({ "comment_id": id })).await;
    respond(&state, id).await
}

#[derive(Deserialize)]
pub struct HideInput {
    #[serde(default = "yes")]
    hidden: bool,
}

fn yes() -> bool {
    true
}

/// Hides a comment from the public (YouTube: moderation status "rejected", Instagram: hide) or shows it again.
pub async fn hide(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, input: Option<Json<HideInput>>) -> AppResult<Json<Comment>> {
    let c = load_comment(&state, &user, id).await?;
    let hidden = input.is_none_or(|i| i.0.hidden);
    let auth = platforms::channel_auth(&state, c.channel_id).await?;
    match Platform::parse(&c.platform)? {
        Platform::YouTube => platforms::youtube::moderate(&state, &auth, &c.remote_id, hidden).await?,
        Platform::Instagram => {
            instagram_scopes(&state, c.channel_id).await?;
            platforms::instagram::hide(&state, &auth, &c.remote_id, hidden).await?
        }
        Platform::TikTok => return Err(AppError::Conflict("Nicht unterstützt".into())),
    }
    sqlx::query("update comments set hidden = $2 where id = $1").bind(id).bind(hidden).execute(&state.db).await?;
    audit::record(&state.db, Some(user.id), "comment.hide", Some(c.remote_id), json!({ "hidden": hidden })).await;
    respond(&state, id).await
}

/// Deletes a comment on the platform. YouTube only allows deleting the channel's own comments, so there
/// other people's comments can only be hidden (`409`).
pub async fn delete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let c = load_comment(&state, &user, id).await?;
    let auth = platforms::channel_auth(&state, c.channel_id).await?;
    match Platform::parse(&c.platform)? {
        Platform::YouTube => {
            return Err(AppError::Conflict("YouTube erlaubt nur, fremde Kommentare auszublenden – nicht, sie zu löschen".into()));
        }
        Platform::Instagram => {
            instagram_scopes(&state, c.channel_id).await?;
            platforms::instagram::delete_comment(&state, &auth, &c.remote_id).await?
        }
        Platform::TikTok => return Err(AppError::Conflict("Nicht unterstützt".into())),
    }
    sqlx::query("delete from comments where id = $1").bind(id).execute(&state.db).await?;
    audit::record(&state.db, Some(user.id), "comment.delete", Some(c.remote_id), json!({ "author": c.author_name })).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct DoneFlag {
    #[serde(default = "yes")]
    done: bool,
}

pub async fn done(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, input: Option<Json<DoneFlag>>) -> AppResult<Json<Comment>> {
    load_comment(&state, &user, id).await?;
    let done = input.is_none_or(|i| i.0.done);
    sqlx::query("update comments set done_at = case when $2 then coalesce(done_at, now()) end, done_by = case when $2 then coalesce(done_by, $3) end where id = $1")
        .bind(id)
        .bind(done)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    respond(&state, id).await
}

#[derive(Deserialize)]
pub struct SentimentLabel {
    id: Uuid,
    /// One of `SENTIMENTS`, or null to clear.
    sentiment: Option<String>,
}

#[derive(Deserialize)]
pub struct SentimentInput {
    labels: Vec<SentimentLabel>,
}

/// Bulk labels from the Studio's local AI (no cloud AI involved). Returns how many comments were updated.
pub async fn sentiment(State(state): State<AppState>, user: CurrentUser, Json(input): Json<SentimentInput>) -> AppResult<Json<Value>> {
    user.grants.require_anywhere("comment.moderate")?;
    if input.labels.len() > 500 {
        return Err(AppError::Validation("Höchstens 500 Kommentare auf einmal".into()));
    }
    if input.labels.iter().any(|l| l.sentiment.as_deref().is_some_and(|s| !SENTIMENTS.contains(&s))) {
        return Err(AppError::Validation("Unbekannte Stimmung".into()));
    }
    let ids: Vec<Uuid> = input.labels.iter().map(|l| l.id).collect();
    let allowed: Vec<(Uuid,)> = sqlx::query_as("select id, channel_id from comments where id = any($1)")
        .bind(&ids)
        .fetch_all(&state.db)
        .await
        .map(|rows: Vec<(Uuid, Uuid)>| rows.into_iter().filter(|(_, ch)| user.grants.has_on("comment.moderate", *ch)).map(|(id, _)| (id,)).collect())?;
    let mut updated = 0u64;
    for l in input.labels.iter().filter(|l| allowed.iter().any(|(a,)| *a == l.id)) {
        updated += sqlx::query("update comments set sentiment = $2, sentiment_at = now() where id = $1")
            .bind(l.id)
            .bind(&l.sentiment)
            .execute(&state.db)
            .await?
            .rows_affected();
    }
    Ok(Json(json!({ "updated": updated })))
}

#[derive(Deserialize, Default)]
pub struct SyncInput {
    channel_id: Option<Uuid>,
}

/// Queues an immediate inbox sync (of one channel, or of all the caller may moderate).
pub async fn sync(State(state): State<AppState>, user: CurrentUser, input: Option<Json<SyncInput>>) -> AppResult<StatusCode> {
    let requested = input.and_then(|i| i.0.channel_id);
    let channels: Vec<Uuid> = sqlx::query_as::<_, (Uuid,)>(
        "select id from channels where disconnected_at is null and platform in ('youtube', 'instagram') and ($1::uuid is null or id = $1)",
    )
    .bind(requested)
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .map(|(id,)| id)
    .filter(|id| user.grants.has_on("comment.moderate", *id))
    .collect();
    if channels.is_empty() {
        return Err(if requested.is_some() { AppError::Forbidden } else { AppError::NotFound });
    }
    // One job per channel (`ref_id`), so the recurring chain (without `ref_id`) is not duplicated;
    // a channel that already has a manual sync queued gets no second one.
    for ch in channels {
        // At most one manual sync per channel and quarter hour (reads also count against the daily read budget).
        if !quota::throttle(&state, "comment_manual_sync", Some(ch), Duration::minutes(MANUAL_SYNC_EVERY_MINUTES)).await? {
            if requested.is_some() {
                return Err(AppError::Conflict("Die Kommentare wurden gerade erst abgerufen – bitte in ein paar Minuten erneut versuchen".into()));
            }
            continue;
        }
        sqlx::query(
            "insert into jobs (kind, ref_id, max_attempts) select 'comment_sync', $1, 1
             where not exists (select 1 from jobs where kind = 'comment_sync' and status = 'queued' and ref_id = $1)",
        )
        .bind(ch)
        .execute(&state.db)
        .await?;
    }
    Ok(StatusCode::ACCEPTED)
}
