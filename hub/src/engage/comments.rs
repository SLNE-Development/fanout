//! Comment inbox sync: newest top-level comments of the connected YouTube and Instagram channels.
//! TikTok has no API to read comments of one's own videos (only the Research API for academics).
//!
//! Quota: YouTube reads cost 1 unit per page of 100 threads (at most `YOUTUBE_PAGES` pages per channel and
//! run, i.e. ≤ 72 units/day per channel at an hourly sync); Instagram reads one page per media object for
//! the `INSTAGRAM_MEDIA` newest published posts (well under the 200 calls/hour per account).

use chrono::{Duration, Utc};
use uuid::Uuid;

use super::{JobResult, quota};
use crate::error::AppError;
use crate::platforms::{self, ChannelAuth, PResult, Platform, RemoteComment};
use crate::state::AppState;

const SYNC_EVERY_MINUTES: i64 = 60;
/// Manual "sync now" per channel at most this often.
pub const MANUAL_SYNC_EVERY_MINUTES: i64 = 15;
/// Rolling budgets recorded in quota_log: YouTube list pages (1 unit each) per channel and day, Instagram
/// comment reads per account and hour (Meta allows ~200 calls/hour per account in total).
pub const YOUTUBE_UNITS_PER_DAY: i64 = 100;
pub const INSTAGRAM_CALLS_PER_HOUR: i64 = 60;
const YOUTUBE_PAGES: usize = 3;
const INSTAGRAM_MEDIA: i64 = 25;
const INSTAGRAM_DAYS: i64 = 60;

/// Recurring job (no `ref_id`, plans its successor) or a one-off sync of one channel (`ref_id` = channel).
pub async fn comment_sync_job(state: &AppState, channel: Option<Uuid>) -> JobResult {
    let channels: Vec<(Uuid, String, Vec<String>)> = sqlx::query_as(
        "select id, platform, scopes from channels
         where disconnected_at is null and access_token is not null and platform in ('youtube', 'instagram')
           and ($1::uuid is null or id = $1)",
    )
    .bind(channel)
    .fetch_all(&state.db)
    .await
    .map_err(AppError::from)?;
    for (id, platform, scopes) in channels {
        if let Err(e) = sync_channel(state, id, &platform, &scopes).await {
            tracing::warn!(channel_id = %id, error = %e.message, "comment sync failed for channel");
        }
    }
    if channel.is_none() {
        sqlx::query("insert into jobs (kind, run_at) values ('comment_sync', now() + make_interval(mins => $1))")
            .bind(SYNC_EVERY_MINUTES as i32)
            .execute(&state.db)
            .await
            .map_err(AppError::from)?;
    }
    Ok(None)
}

async fn sync_channel(state: &AppState, channel_id: Uuid, platform: &str, scopes: &[String]) -> PResult<()> {
    let auth = platforms::channel_auth(state, channel_id).await?;
    let mut found = Vec::new();
    match Platform::parse(platform)? {
        Platform::YouTube => {
            let mut page: Option<String> = None;
            for _ in 0..YOUTUBE_PAGES {
                if !quota::try_spend(state, "youtube_comments", Some(channel_id), 1, YOUTUBE_UNITS_PER_DAY, Duration::hours(24)).await? {
                    break;
                }
                let (list, next) = platforms::youtube::comment_threads(state, &auth, page.as_deref()).await?;
                let known = known_until(state, channel_id, &list).await?;
                found.extend(list);
                page = next;
                // Older pages were seen by earlier runs already.
                if page.is_none() || known {
                    break;
                }
            }
        }
        Platform::Instagram => {
            if platforms::instagram::require_comments_permission(scopes).is_err() {
                return Ok(());
            }
            let media: Vec<(String,)> = sqlx::query_as(
                "select remote_id from post_targets where channel_id = $1 and status = 'published' and remote_id is not null
                   and published_at > now() - make_interval(days => $2)
                 order by published_at desc limit $3",
            )
            .bind(channel_id)
            .bind(INSTAGRAM_DAYS as i32)
            .bind(INSTAGRAM_MEDIA)
            .fetch_all(&state.db)
            .await
            .map_err(AppError::from)?;
            for (media_id,) in media {
                if !quota::try_spend(state, "instagram_comments", Some(channel_id), 1, INSTAGRAM_CALLS_PER_HOUR, Duration::hours(1)).await? {
                    break;
                }
                found.extend(platforms::instagram::comments(state, &auth, &media_id).await?);
            }
        }
        Platform::TikTok => return Ok(()),
    }
    store(state, &auth, &found).await?;
    Ok(())
}

/// Whether the oldest comment of this page is already stored and older than a day (older ones rarely change).
async fn known_until(state: &AppState, channel_id: Uuid, list: &[RemoteComment]) -> PResult<bool> {
    let Some(oldest) = list.iter().min_by_key(|c| c.published_at) else { return Ok(true) };
    if Utc::now() - oldest.published_at < Duration::days(1) {
        return Ok(false);
    }
    let (exists,): (bool,) = sqlx::query_as("select exists (select 1 from comments where channel_id = $1 and remote_id = $2)")
        .bind(channel_id)
        .bind(&oldest.remote_id)
        .fetch_one(&state.db)
        .await
        .map_err(AppError::from)?;
    Ok(exists)
}

async fn store(state: &AppState, auth: &ChannelAuth, list: &[RemoteComment]) -> PResult<()> {
    // YouTube only lists published comments, so its `hidden` is never taken over from the sync.
    let hidden_known = auth.platform == Platform::Instagram;
    for c in list.iter().filter(|c| !c.own) {
        sqlx::query(
            "insert into comments (channel_id, remote_id, remote_media_id, target_id, author_name, text, like_count, reply_count,
                                   published_at, answered, hidden)
             values ($1, $2, $3,
                     (select id from post_targets where channel_id = $1 and remote_id = $3 limit 1),
                     $4, $5, $6, $7, $8, $9, $10)
             on conflict (channel_id, remote_id) do update set
                 text = excluded.text, like_count = excluded.like_count, reply_count = excluded.reply_count,
                 author_name = excluded.author_name, target_id = coalesce(comments.target_id, excluded.target_id),
                 answered = comments.answered or excluded.answered,
                 hidden = case when $11 then excluded.hidden else comments.hidden end,
                 synced_at = now()",
        )
        .bind(auth.id)
        .bind(&c.remote_id)
        .bind(&c.media_id)
        .bind(c.author_name.chars().take(200).collect::<String>())
        .bind(c.text.chars().take(10_000).collect::<String>())
        .bind(c.like_count)
        .bind(c.reply_count)
        .bind(c.published_at)
        .bind(c.answered)
        .bind(c.hidden)
        .bind(hidden_known)
        .execute(&state.db)
        .await
        .map_err(AppError::from)?;
    }
    Ok(())
}
