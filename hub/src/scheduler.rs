//! The job runner: a `jobs` table in Postgres, claimed with `FOR UPDATE SKIP LOCKED` – no extra queue service.

use std::collections::HashMap;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::platforms::{self, ChannelAuth, Outcome, Platform, PublishInput};
use crate::state::AppState;

const IDLE: StdDuration = StdDuration::from_secs(5);
const METRICS_EVERY: i64 = 6; // hours
const METRICS_WINDOW_DAYS: i64 = 90;
/// Upper bounds for one job run (a publish job may stream a multi-GB upload).
const PUBLISH_TIMEOUT: StdDuration = StdDuration::from_secs(6 * 60 * 60);
const OTHER_TIMEOUT: StdDuration = StdDuration::from_secs(30 * 60);

pub fn spawn(state: AppState) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if let Err(e) = recover(&state).await {
            tracing::error!(error = %e, "could not recover running jobs");
        }
        loop {
            match tick(&state).await {
                Ok(true) => continue,
                Ok(false) => tokio::time::sleep(IDLE).await,
                Err(e) => {
                    tracing::error!(error = %e, "scheduler tick failed");
                    tokio::time::sleep(IDLE).await;
                }
            }
        }
    })
}

/// Jobs left `running` by a previous process (crash, restart) are queued again, and the recurring jobs are
/// re-planned if a failure ended their chain.
async fn recover(state: &AppState) -> AppResult<()> {
    sqlx::query("update jobs set status = 'queued', attempts = greatest(attempts - 1, 0), updated_at = now() where status = 'running'")
        .execute(&state.db)
        .await?;
    for kind in ["metrics_sync", "media_cleanup", "calendar_reminders", "comment_sync", "trend_sync"] {
        sqlx::query(
            "insert into jobs (kind, run_at) select $1, now() + interval '5 minutes'
             where not exists (select 1 from jobs where kind = $1 and status = 'queued' and ref_id is null)",
        )
        .bind(kind)
        .execute(&state.db)
        .await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Job {
    id: Uuid,
    kind: String,
    attempts: i32,
    max_attempts: i32,
    target_id: Option<Uuid>,
    ref_id: Option<Uuid>,
}

/// Runs one due job. Returns whether there was one.
pub async fn tick(state: &AppState) -> AppResult<bool> {
    let job: Option<Job> = sqlx::query_as(
        "update jobs set status = 'running', attempts = attempts + 1, updated_at = now()
         where id = (select id from jobs where status = 'queued' and run_at <= now()
                     order by run_at for update skip locked limit 1)
         returning id, kind, attempts, max_attempts, target_id, ref_id",
    )
    .fetch_optional(&state.db)
    .await?;
    let Some(job) = job else { return Ok(false) };
    tracing::info!(job = %job.id, kind = %job.kind, attempt = job.attempts, "running job");

    // A hanging platform call must not block the (single) runner forever; a timeout counts as a retryable failure.
    let limit = if job.kind == "publish" { PUBLISH_TIMEOUT } else { OTHER_TIMEOUT };
    let run = async {
        match job.kind.as_str() {
            "publish" => publish_job(state, &job).await,
            "metrics_sync" => metrics_job(state).await.map(|()| None),
            "media_cleanup" => cleanup_job(state).await.map(|()| None),
            "first_comment" => crate::engage::first_comment_job(state, job.target_id).await,
            "comment_sync" => crate::engage::comment_sync_job(state, job.ref_id).await,
            "trend_sync" => crate::engage::trend_sync_job(state).await,
            "ab_test" => crate::engage::ab_test_job(state, job.ref_id).await,
            "notify" => crate::notify::deliver_due(state).await.map(|()| None).map_err(JobError::from),
            "calendar_reminders" => crate::api::calendar::reminders_job(state).await.map(|()| None).map_err(JobError::from),
            other => Err(JobError::Fatal(format!("unknown job kind {other}"))),
        }
    };
    let result = match tokio::time::timeout(limit, run).await {
        Ok(result) => result,
        Err(_) => Err(JobError::Retry(format!("Zeitüberschreitung nach {} Minuten", limit.as_secs() / 60))),
    };
    match result {
        Ok(None) => {
            sqlx::query("update jobs set status = 'done', last_error = null, updated_at = now() where id = $1")
                .bind(job.id)
                .execute(&state.db)
                .await?;
        }
        Ok(Some(at)) => {
            // Waiting for the platform or the release time does not count as an attempt.
            sqlx::query("update jobs set status = 'queued', run_at = $2, attempts = attempts - 1, updated_at = now() where id = $1")
                .bind(job.id)
                .bind(at)
                .execute(&state.db)
                .await?;
        }
        Err(JobError::Retry(message)) if job.attempts < job.max_attempts => {
            let backoff = Duration::minutes(2_i64.pow(job.attempts.clamp(0, 10) as u32));
            tracing::warn!(job = %job.id, %message, "job failed, retrying");
            sqlx::query("update jobs set status = 'queued', run_at = now() + $2, last_error = $3, updated_at = now() where id = $1")
                .bind(job.id)
                .bind(backoff)
                .bind(&message)
                .execute(&state.db)
                .await?;
        }
        Err(JobError::Retry(message) | JobError::Fatal(message)) => {
            tracing::warn!(job = %job.id, %message, "job failed");
            sqlx::query("update jobs set status = 'failed', last_error = $2, updated_at = now() where id = $1")
                .bind(job.id)
                .bind(&message)
                .execute(&state.db)
                .await?;
            if job.kind == "ab_test"
                && let Some(test) = job.ref_id
            {
                crate::engage::ab_test_failed(state, test, &message).await?;
            }
            if job.kind == "first_comment"
                && let Some(target) = job.target_id
            {
                crate::engage::first_comment_failed(state, target, &message).await?;
            }
            if job.kind == "publish"
                && let Some(target) = job.target_id
            {
                sqlx::query("update post_targets set status = 'failed', error = $2 where id = $1")
                    .bind(target)
                    .bind(&message)
                    .execute(&state.db)
                    .await?;
                refresh_post_status_for_target(state, target).await?;
                crate::notify::target_event(state, crate::notify::Event::PostFailed, target).await;
            }
        }
    }
    Ok(true)
}

pub enum JobError {
    Retry(String),
    Fatal(String),
}

impl From<AppError> for JobError {
    fn from(e: AppError) -> Self {
        match e {
            AppError::Internal(m) => JobError::Retry(m),
            other => JobError::Fatal(other.to_string()),
        }
    }
}

impl From<platforms::PlatformError> for JobError {
    fn from(e: platforms::PlatformError) -> Self {
        if e.retryable { JobError::Retry(e.message) } else { JobError::Fatal(e.message) }
    }
}

/// Persists a platform's intermediate state so a retry continues instead of starting over.
pub async fn save_progress(state: &AppState, input: &PublishInput, progress: &Value) -> AppResult<()> {
    sqlx::query("update post_targets set progress = $2 where id = $1")
        .bind(input.target_id)
        .bind(progress)
        .execute(&state.db)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct TargetRow {
    post_id: Uuid,
    channel_id: Uuid,
    kind: String,
    options: Value,
    target_scheduled_at: Option<DateTime<Utc>>,
    status: String,
    progress: Value,
    title: String,
    description: String,
    cover: Option<Value>,
    post_scheduled_at: Option<DateTime<Utc>>,
    media_id: Option<Uuid>,
    storage_key: Option<String>,
    size: Option<i64>,
    content_type: Option<String>,
    media_deleted: Option<bool>,
}

async fn publish_job(state: &AppState, job: &Job) -> Result<Option<DateTime<Utc>>, JobError> {
    let target_id = job.target_id.ok_or_else(|| JobError::Fatal("publish job without target".into()))?;
    let row: Option<TargetRow> = sqlx::query_as(
        "select t.post_id, t.channel_id, p.kind, t.options, t.scheduled_at as target_scheduled_at, t.status, t.progress,
                p.title, p.description, p.cover, p.scheduled_at as post_scheduled_at,
                m.id as media_id, m.storage_key, m.size, m.content_type, (m.deleted_at is not null) as media_deleted
         from post_targets t join posts p on p.id = t.post_id left join media m on m.id = coalesce(t.media_id, p.media_id)
         where t.id = $1",
    )
    .bind(target_id)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::from)?;
    let Some(t) = row else { return Ok(None) };
    if t.status == "published" || t.status == "manual" {
        return Ok(None);
    }
    if t.kind == "youtube_community" {
        // No public API to create community posts: hand the prepared post to a person at the planned time.
        crate::engage::create_community_task(state, target_id).await?;
        return Ok(None);
    }
    let items = crate::engage::publish_items(state, t.post_id).await?;
    let first = items.first();
    let (media_id, media_key, size, media_type) = match (t.kind.as_str(), first) {
        ("gallery", Some(i)) => (i.media_id, i.key.clone(), i.size as i64, i.content_type.clone()),
        ("gallery", None) => return Err(JobError::Fatal("Der Post hat keine Bilder".into())),
        _ => {
            let (Some(media_id), Some(media_key), Some(size), Some(media_type)) = (t.media_id, t.storage_key, t.size, t.content_type) else {
                return Err(JobError::Fatal("Der Post hat kein Video".into()));
            };
            if t.media_deleted == Some(true) {
                return Err(JobError::Fatal("Die Videodatei wurde bereits gelöscht".into()));
            }
            (media_id, media_key, size, media_type)
        }
    };

    let cover_image = match t.cover.as_ref().filter(|c| c["kind"] == "image").and_then(|c| c["media_id"].as_str()) {
        Some(id) => sqlx::query_as::<_, (String, String)>("select storage_key, content_type from media where id = $1::uuid and deleted_at is null")
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .map_err(AppError::from)?,
        None => None,
    };
    let publish_at = t.target_scheduled_at.or(t.post_scheduled_at).unwrap_or_else(Utc::now);

    let auth: ChannelAuth = platforms::channel_auth(state, t.channel_id).await?;
    if t.status == "scheduled" || t.status == "pending" {
        sqlx::query("update post_targets set status = 'uploading', error = null where id = $1")
            .bind(target_id)
            .execute(&state.db)
            .await
            .map_err(AppError::from)?;
        refresh_post_status(state, t.post_id).await?;
    }
    let input = PublishInput {
        target_id,
        title: t.title,
        description: t.description,
        options: t.options,
        media_id,
        media_key,
        media_size: size as u64,
        media_type,
        cover: t.cover,
        cover_image,
        publish_at,
        progress: t.progress,
        kind: t.kind,
        items,
    };
    match platforms::publish(state, &auth, &input).await {
        Ok(Outcome::Done { remote_id, remote_url }) => {
            let warnings: Option<String> = sqlx::query_as::<_, (Value,)>("select progress from post_targets where id = $1")
                .bind(target_id)
                .fetch_one(&state.db)
                .await
                .map_err(AppError::from)?
                .0["warnings"]
                .as_array()
                .filter(|w| !w.is_empty())
                .map(|w| w.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" · "));
            sqlx::query(
                "update post_targets set status = 'published', remote_id = $2, remote_url = $3, published_at = now(), error = $4
                 where id = $1",
            )
            .bind(target_id)
            .bind(remote_id)
            .bind(remote_url)
            .bind(warnings)
            .execute(&state.db)
            .await
            .map_err(AppError::from)?;
            refresh_post_status(state, t.post_id).await?;
            crate::audit::record(&state.db, None, "target.published", Some(target_id.to_string()), json!({ "platform": auth.platform.as_str() })).await;
            crate::engage::queue_first_comment(state, target_id, &input.options).await?;
            crate::notify::target_event(state, crate::notify::Event::PostPublished, target_id).await;
            Ok(None)
        }
        Ok(Outcome::Pending { progress, status, at, remote_id, remote_url }) => {
            sqlx::query(
                "update post_targets set status = $2, progress = $3, remote_id = coalesce($4, remote_id),
                        remote_url = coalesce($5, remote_url), error = null
                 where id = $1",
            )
            .bind(target_id)
            .bind(status)
            .bind(progress)
            .bind(remote_id)
            .bind(remote_url)
            .execute(&state.db)
            .await
            .map_err(AppError::from)?;
            refresh_post_status(state, t.post_id).await?;
            Ok(Some(at))
        }
        Err(e) => {
            sqlx::query("update post_targets set error = $2 where id = $1")
                .bind(target_id)
                .bind(&e.message)
                .execute(&state.db)
                .await
                .map_err(AppError::from)?;
            Err(e.into())
        }
    }
}

async fn refresh_post_status_for_target(state: &AppState, target_id: Uuid) -> AppResult<()> {
    let post: Option<(Uuid,)> = sqlx::query_as("select post_id from post_targets where id = $1").bind(target_id).fetch_optional(&state.db).await?;
    if let Some((post_id,)) = post {
        refresh_post_status(state, post_id).await?;
    }
    Ok(())
}

/// Derives a scheduled post's status from its targets.
pub async fn refresh_post_status(state: &AppState, post_id: Uuid) -> AppResult<()> {
    let statuses: Vec<(String,)> = sqlx::query_as("select status from post_targets where post_id = $1").bind(post_id).fetch_all(&state.db).await?;
    let count = |s: &str| statuses.iter().filter(|(x,)| x == s).count();
    let total = statuses.len();
    let (published, failed) = (count("published"), count("failed"));
    // A manual target (community post) waits for a person: the post is still being published.
    let busy = count("uploading") + count("processing") + count("manual");
    let status = if total == 0 {
        return Ok(());
    } else if published == total {
        "published"
    } else if published + failed == total {
        if published > 0 { "partially_failed" } else { "failed" }
    } else if busy > 0 || published > 0 || failed > 0 {
        "publishing"
    } else {
        "scheduled"
    };
    sqlx::query(
        "update posts set status = $2, updated_at = now()
         where id = $1 and status in ('scheduled', 'publishing', 'published', 'partially_failed', 'failed') and status <> $2",
    )
    .bind(post_id)
    .bind(status)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Collects metrics of everything published in the last 90 days, plus follower counts, then plans the next run.
async fn metrics_job(state: &AppState) -> Result<(), JobError> {
    let channels: Vec<(Uuid,)> = sqlx::query_as("select id from channels where disconnected_at is null and access_token is not null")
        .fetch_all(&state.db)
        .await
        .map_err(AppError::from)?;
    for (channel_id,) in channels {
        if let Err(e) = sync_channel(state, channel_id).await {
            tracing::warn!(%channel_id, error = %e.message, "metrics sync failed for channel");
        }
    }
    sqlx::query("insert into jobs (kind, run_at) values ('metrics_sync', now() + make_interval(hours => $1))")
        .bind(METRICS_EVERY as i32)
        .execute(&state.db)
        .await
        .map_err(AppError::from)?;
    Ok(())
}

/// Runs the metrics sync for one channel right away (also used after connecting).
pub async fn sync_channel(state: &AppState, channel_id: Uuid) -> Result<(), platforms::PlatformError> {
    let auth = platforms::channel_auth(state, channel_id).await?;
    let targets: Vec<(Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "select id, remote_id, published_at from post_targets
         where channel_id = $1 and status = 'published' and remote_id is not null
           and published_at > now() - make_interval(days => $2)",
    )
    .bind(channel_id)
    .bind(METRICS_WINDOW_DAYS as i32)
    .fetch_all(&state.db)
    .await
    .map_err(AppError::from)?;

    if !targets.is_empty() {
        let ids: Vec<String> = targets.iter().map(|(_, r, _)| r.clone()).collect();
        let since = targets.iter().map(|(_, _, p)| *p).min().unwrap_or_else(Utc::now);
        let metrics = match auth.platform {
            Platform::YouTube => platforms::youtube::metrics(state, &auth, &ids, since).await?,
            Platform::TikTok => platforms::tiktok::metrics(state, &auth, &ids).await?,
            Platform::Instagram => platforms::instagram::metrics(state, &auth, &ids).await?,
        };
        let by_remote: HashMap<&str, Uuid> = targets.iter().map(|(id, r, _)| (r.as_str(), *id)).collect();
        for (remote, m) in metrics {
            let Some(target_id) = by_remote.get(remote.as_str()) else { continue };
            sqlx::query(
                "insert into metric_snapshots (target_id, views, likes, comments, shares, saves, reach, watch_time_minutes, avg_view_duration_s)
                 values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            )
            .bind(target_id)
            .bind(m.views)
            .bind(m.likes)
            .bind(m.comments)
            .bind(m.shares)
            .bind(m.saves)
            .bind(m.reach)
            .bind(m.watch_time_minutes)
            .bind(m.avg_view_duration_s)
            .execute(&state.db)
            .await
            .map_err(AppError::from)?;
        }
    }

    let followers = match auth.platform {
        Platform::YouTube => platforms::youtube::followers(state, &auth).await,
        Platform::TikTok => platforms::tiktok::followers(state, &auth).await,
        Platform::Instagram => platforms::instagram::followers(state, &auth).await,
    };
    match followers {
        Ok(Some(count)) => {
            sqlx::query("insert into channel_snapshots (channel_id, followers) values ($1, $2)")
                .bind(channel_id)
                .bind(count)
                .execute(&state.db)
                .await
                .map_err(AppError::from)?;
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(%channel_id, error = %e.message, "follower count failed"),
    }
    Ok(())
}

/// Media ids (as lowercase text) that something still needs. A post keeps its files while it is not finished,
/// and for MEDIA_RETENTION_DAYS ($1) after its last change once it is. Every place a post can name a file counts:
/// the post's video, the targets' own videos, gallery items, any `media_id` inside the cover or the target
/// options (captions, thumbnails …), and `{"kind":"media","id":…}` sources anywhere in the editor project
/// (`MediaSource` in crates/media). Besides posts: thumbnails of running or just finished A/B tests and the images
/// of open manual tasks.
const MEDIA_IN_USE: &str = r#"
    with live as (
        select p.id, p.media_id, p.cover, p.project from posts p
        where p.status not in ('published', 'partially_failed', 'failed') or p.updated_at > now() - make_interval(days => $1)
    )
    select media_id::text as id from live where media_id is not null
    union all
    select t.media_id::text from live p join post_targets t on t.post_id = p.id where t.media_id is not null
    union all
    select i.media_id::text from live p join post_media_items i on i.post_id = p.id
    union all
    select lower(v #>> '{}') from live p cross join lateral jsonb_path_query(p.cover, 'lax $.**.media_id') v
    where p.cover is not null
    union all
    select lower(v #>> '{}') from live p join post_targets t on t.post_id = p.id
         cross join lateral jsonb_path_query(t.options, 'lax $.**.media_id') v
    union all
    select lower(v #>> '{}') from live p cross join lateral jsonb_path_query(p.project, 'lax $.** ? (@.kind == "media").id') v
    where p.project is not null
    union all
    select v.thumbnail_media_id::text from ab_test_variants v join ab_tests a on a.id = v.test_id
    where v.thumbnail_media_id is not null and (a.status in ('planned', 'running') or a.finished_at > now() - interval '2 days')
    union all
    select lower(v #>> '{}') from manual_tasks k cross join lateral jsonb_path_query(k.payload, 'lax $.image_media_ids[*]') v
    where k.status = 'open'
"#;

/// Deletes media files nobody needs any more: uploads older than two days that nothing in [`MEDIA_IN_USE`]
/// refers to (unused uploads, and files of posts that finished publishing longer than MEDIA_RETENTION_DAYS
/// ago). Then plans the next run.
async fn cleanup_job(state: &AppState) -> Result<(), JobError> {
    let stale: Vec<(Uuid, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "with used as ({MEDIA_IN_USE})
         select m.id, m.storage_key from media m
         where m.deleted_at is null and m.created_at < now() - interval '2 days'
           and not exists (select 1 from used u where u.id = m.id::text)"
    )))
    .bind(state.cfg.media_retention_days as i32)
    .fetch_all(&state.db)
    .await
    .map_err(AppError::from)?;
    for (id, key) in stale {
        crate::storage::delete(state.store.as_ref(), &key).await?;
        sqlx::query("update media set deleted_at = now() where id = $1").bind(id).execute(&state.db).await.map_err(AppError::from)?;
    }
    crate::api::uploads::cleanup(state).await?;
    sqlx::query("delete from oauth_states where created_at < now() - interval '1 hour'").execute(&state.db).await.map_err(AppError::from)?;
    sqlx::query("delete from sessions where expires_at < now()").execute(&state.db).await.map_err(AppError::from)?;
    crate::engage::cleanup(state).await?;
    sqlx::query("delete from jobs where status = 'done' and updated_at < now() - interval '30 days'")
        .execute(&state.db)
        .await
        .map_err(AppError::from)?;
    sqlx::query("insert into jobs (kind, run_at) values ('media_cleanup', now() + interval '1 day')")
        .execute(&state.db)
        .await
        .map_err(AppError::from)?;
    Ok(())
}
