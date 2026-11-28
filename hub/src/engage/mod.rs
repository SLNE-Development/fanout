//! Platform features beyond plain publishing, driven by scheduler jobs: gallery media for publishing,
//! YouTube community reminders, automatic first comments, the comment inbox sync, the trend radar and
//! title/thumbnail A/B tests.

pub mod abtest;
pub mod comments;
pub mod quota;
pub mod trends;

pub use abtest::{ab_test_failed, ab_test_job};
pub use comments::comment_sync_job;
pub use trends::trend_sync_job;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::platforms::{self, Platform, PublishItem};
use crate::scheduler::{JobError, refresh_post_status};
use crate::state::AppState;

pub type JobResult = Result<Option<DateTime<Utc>>, JobError>;

/// The gallery entries of a post in order, as the platforms need them.
pub async fn publish_items(state: &AppState, post_id: Uuid) -> AppResult<Vec<PublishItem>> {
    let rows: Vec<(Uuid, String, i64, String, String, bool)> = sqlx::query_as(
        "select m.id, m.storage_key, m.size, m.content_type, i.alt_text, m.deleted_at is not null
         from post_media_items i join media m on m.id = i.media_id where i.post_id = $1 order by i.position",
    )
    .bind(post_id)
    .fetch_all(&state.db)
    .await?;
    if rows.iter().any(|r| r.5) {
        return Err(AppError::Validation("Eine Bild- oder Videodatei des Posts wurde bereits gelöscht".into()));
    }
    Ok(rows
        .into_iter()
        .map(|(media_id, key, size, content_type, alt_text, _)| PublishItem { media_id, key, size: size as u64, content_type, alt_text })
        .collect())
}

/// Where a channel owner writes a post on YouTube (the channel's "Posts" tab shows the composer to its owner).
pub fn community_link(channel_external_id: &str) -> String {
    format!("https://www.youtube.com/channel/{channel_external_id}/posts")
}

/// At the planned time of a YouTube community post: creates the reminder with the prepared content and
/// marks the target `manual` until someone posts it and marks it done.
pub async fn create_community_task(state: &AppState, target_id: Uuid) -> AppResult<()> {
    let row: Option<(Uuid, Uuid, String, String, String, Value, String)> = sqlx::query_as(
        "select t.post_id, t.channel_id, c.external_id, p.title, p.description, t.options, c.display_name
         from post_targets t join posts p on p.id = t.post_id join channels c on c.id = t.channel_id where t.id = $1",
    )
    .bind(target_id)
    .fetch_optional(&state.db)
    .await?;
    let Some((post_id, channel_id, external_id, title, description, options, channel_name)) = row else { return Ok(()) };
    let images: Vec<(Uuid,)> = sqlx::query_as("select media_id from post_media_items where post_id = $1 order by position")
        .bind(post_id)
        .fetch_all(&state.db)
        .await?;
    let text = platforms::opt_str(&options, "description").map(str::to_owned).unwrap_or(description);
    let payload = json!({
        "post_title": title,
        "text": text,
        "image_media_ids": images.iter().map(|(id,)| id).collect::<Vec<_>>(),
        "poll_options": options["poll_options"].as_array().cloned().unwrap_or_default(),
    });
    let link = community_link(&external_id);
    let mut tx = state.db.begin().await?;
    let (task_id,): (Uuid,) = sqlx::query_as(
        "insert into manual_tasks (kind, post_id, target_id, channel_id, title, payload, deep_link, due_at)
         values ('youtube_community', $1, $2, $3, 'Jetzt in YouTube Studio posten', $4, $5, now())
         on conflict (target_id) do update set status = 'open', payload = excluded.payload, due_at = now(), done_at = null, done_by = null
         returning id",
    )
    .bind(post_id)
    .bind(target_id)
    .bind(channel_id)
    .bind(&payload)
    .bind(&link)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("update post_targets set status = 'manual', remote_url = $2, error = null where id = $1")
        .bind(target_id)
        .bind(&link)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    refresh_post_status(state, post_id).await?;
    crate::audit::record(&state.db, None, "manual_task.created", Some(target_id.to_string()), json!({ "post_id": post_id, "kind": "youtube_community" }))
        .await;
    crate::notify::manual_task(state, task_id, &title, &channel_name, &link).await;
    Ok(())
}

// ---------- first comment ----------

async fn set_first_comment(state: &AppState, target_id: Uuid, value: Value) -> AppResult<()> {
    sqlx::query("update post_targets set progress = jsonb_set(case when jsonb_typeof(progress) = 'object' then progress else '{}' end, '{first_comment}', $2) where id = $1")
        .bind(target_id)
        .bind(value)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// After a successful publish: queue the first comment when the target asks for one.
pub async fn queue_first_comment(state: &AppState, target_id: Uuid, options: &Value) -> AppResult<()> {
    if platforms::opt_str(options, "first_comment").is_none_or(|c| c.trim().is_empty()) {
        return Ok(());
    }
    set_first_comment(state, target_id, json!({ "status": "pending" })).await?;
    sqlx::query("insert into jobs (kind, target_id, max_attempts) values ('first_comment', $1, 4)").bind(target_id).execute(&state.db).await?;
    Ok(())
}

pub async fn first_comment_failed(state: &AppState, target_id: Uuid, message: &str) -> AppResult<()> {
    set_first_comment(state, target_id, json!({ "status": "failed", "error": message, "at": Utc::now() })).await
}

/// Posts the first comment under a published target (YouTube commentThreads.insert, Instagram /comments).
pub async fn first_comment_job(state: &AppState, target_id: Option<Uuid>) -> JobResult {
    let target_id = target_id.ok_or_else(|| JobError::Fatal("first_comment job without target".into()))?;
    type Row = (Uuid, String, Vec<String>, String, Option<String>, Value, Value);
    let row: Option<Row> = sqlx::query_as(
        "select t.channel_id, c.platform, c.scopes, t.status, t.remote_id, t.options, t.progress
         from post_targets t join channels c on c.id = t.channel_id where t.id = $1",
    )
    .bind(target_id)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::from)?;
    let Some((channel_id, platform, scopes, status, remote_id, options, progress)) = row else { return Ok(None) };
    if progress["first_comment"]["status"] == "done" {
        return Ok(None);
    }
    let Some(text) = platforms::opt_str(&options, "first_comment").map(str::to_owned) else { return Ok(None) };
    let (Some(remote_id), "published") = (remote_id, status.as_str()) else {
        return Err(JobError::Fatal("Der Beitrag ist nicht veröffentlicht".into()));
    };
    let auth = platforms::channel_auth(state, channel_id).await?;
    let comment_id = match Platform::parse(&platform)? {
        Platform::YouTube => platforms::youtube::insert_comment(state, &auth, &remote_id, &text).await?,
        Platform::Instagram => {
            platforms::instagram::require_comments_permission(&scopes)?;
            platforms::instagram::post_comment(state, &auth, &remote_id, &text).await?
        }
        Platform::TikTok => return Err(JobError::Fatal("TikTok bietet keine Schnittstelle für Kommentare".into())),
    };
    set_first_comment(state, target_id, json!({ "status": "done", "comment_id": comment_id, "at": Utc::now() })).await?;
    Ok(None)
}

/// Housekeeping for the data of this module (called by the daily cleanup job).
pub async fn cleanup(state: &AppState) -> AppResult<()> {
    sqlx::query("delete from trend_videos where run_at < now() - interval '30 days'").execute(&state.db).await?;
    sqlx::query("delete from quota_log where at < now() - interval '7 days'").execute(&state.db).await?;
    sqlx::query("delete from trend_terms where run_at < now() - interval '60 days'").execute(&state.db).await?;
    // The inbox keeps comments for half a year; done ones go after 90 days.
    sqlx::query(
        "delete from comments where published_at < now() - interval '180 days'
            or (done_at is not null and done_at < now() - interval '90 days')",
    )
    .execute(&state.db)
    .await?;
    Ok(())
}
