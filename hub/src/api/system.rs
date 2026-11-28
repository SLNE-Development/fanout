//! System status, job queue and audit log for admins.

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{ChannelRef, UserRef, admin};
use crate::audit;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Serialize)]
pub struct JobCounts {
    queued: i64,
    running: i64,
    failed_24h: i64,
}

#[derive(Serialize)]
pub struct System {
    version: &'static str,
    db_bytes: i64,
    media_bytes: i64,
    asset_bytes: i64,
    jobs: JobCounts,
}

pub async fn system(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<System>> {
    admin(&user, "audit.view")?;
    let (db_bytes, media_bytes, asset_bytes, queued, running, failed_24h): (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "select pg_database_size(current_database()),
                coalesce((select sum(size) from media where deleted_at is null), 0)::bigint,
                coalesce((select sum(size) from assets), 0)::bigint,
                (select count(*) from jobs where status = 'queued'),
                (select count(*) from jobs where status = 'running'),
                (select count(*) from jobs where status = 'failed' and updated_at > now() - interval '24 hours')",
    )
    .fetch_one(&state.db)
    .await?;
    Ok(Json(System {
        version: env!("CARGO_PKG_VERSION"),
        db_bytes,
        media_bytes,
        asset_bytes,
        jobs: JobCounts { queued, running, failed_24h },
    }))
}

#[derive(Serialize)]
pub struct Job {
    id: Uuid,
    kind: String,
    status: String,
    run_at: DateTime<Utc>,
    attempts: i32,
    last_error: Option<String>,
    updated_at: DateTime<Utc>,
    post: Option<Value>,
    channel: Option<ChannelRef>,
}

type JobRow = (
    Uuid,
    String,
    String,
    DateTime<Utc>,
    i32,
    Option<String>,
    DateTime<Utc>,
    Option<Uuid>,
    Option<String>,
    Option<Uuid>,
    Option<String>,
    Option<String>,
);

async fn load_jobs(state: &AppState, status: Option<&str>, only: Option<Uuid>) -> AppResult<Vec<Job>> {
    let rows: Vec<JobRow> = sqlx::query_as(
        "select j.id, j.kind, j.status, j.run_at, j.attempts, j.last_error, j.updated_at,
                p.id, p.title, c.id, c.platform, c.display_name
         from jobs j
         left join posts p on p.id = j.post_id
         left join post_targets t on t.id = j.target_id
         left join channels c on c.id = t.channel_id
         where ($1::text is null or j.status = $1) and ($2::uuid is null or j.id = $2)
         order by j.updated_at desc limit 200",
    )
    .bind(status)
    .bind(only)
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, status, run_at, attempts, last_error, updated_at, pid, ptitle, cid, platform, cname)| Job {
            id,
            kind,
            status,
            run_at,
            attempts,
            last_error,
            updated_at,
            post: pid.map(|id| json!({ "id": id, "title": ptitle })),
            channel: cid.map(|id| ChannelRef { id, platform: platform.unwrap_or_default(), display_name: cname.unwrap_or_default() }),
        })
        .collect())
}

#[derive(Deserialize)]
pub struct JobQuery {
    status: Option<String>,
}

pub async fn jobs(State(state): State<AppState>, user: CurrentUser, Query(q): Query<JobQuery>) -> AppResult<Json<Vec<Job>>> {
    admin(&user, "audit.view")?;
    Ok(Json(load_jobs(&state, q.status.as_deref().filter(|s| !s.is_empty()), None).await?))
}

pub async fn retry_job(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Job>> {
    admin(&user, "audit.view")?;
    // Re-running a publish job publishes content, so it also needs post.publish on that channel.
    let channel: Option<(Option<Uuid>,)> = sqlx::query_as(
        "select t.channel_id from jobs j left join post_targets t on t.id = j.target_id where j.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    match channel {
        None => return Err(AppError::NotFound),
        Some((Some(channel),)) => user.grants.require_on("post.publish", channel)?,
        Some((None,)) => {}
    }
    let row: Option<(Option<Uuid>,)> = sqlx::query_as(
        "update jobs set status = 'queued', run_at = now(), attempts = 0, updated_at = now()
         where id = $1 and status = 'failed' returning target_id",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (target,) = row.ok_or_else(|| AppError::Conflict("Nur fehlgeschlagene Jobs können wiederholt werden".into()))?;
    if let Some(target) = target {
        sqlx::query("update post_targets set status = 'scheduled', error = null where id = $1 and status = 'failed'")
            .bind(target)
            .execute(&state.db)
            .await?;
        if let Some((post,)) = sqlx::query_as::<_, (Uuid,)>("select post_id from post_targets where id = $1").bind(target).fetch_optional(&state.db).await? {
            crate::scheduler::refresh_post_status(&state, post).await?;
        }
    }
    audit::record(&state.db, Some(user.id), "job.retry", Some(id.to_string()), json!({})).await;
    Ok(Json(load_jobs(&state, None, Some(id)).await?.into_iter().next().ok_or(AppError::NotFound)?))
}

#[derive(Serialize)]
pub struct AuditEntry {
    id: i64,
    at: DateTime<Utc>,
    actor: Option<UserRef>,
    action: String,
    target: Option<String>,
    detail: Value,
    /// `session`, `human` (personal token) or `agent` (agent token, MCP); null for system actions.
    actor_kind: Option<String>,
    token_id: Option<Uuid>,
}

type AuditRow = (i64, DateTime<Utc>, Option<Uuid>, Option<String>, Option<String>, String, Option<String>, Value, Option<String>, Option<Uuid>);

#[derive(Deserialize)]
pub struct AuditQuery {
    before_id: Option<i64>,
    limit: Option<i64>,
}

pub async fn audit_log(State(state): State<AppState>, user: CurrentUser, Query(q): Query<AuditQuery>) -> AppResult<Json<Vec<AuditEntry>>> {
    admin(&user, "audit.view")?;
    let rows: Vec<AuditRow> = sqlx::query_as(
        "select a.id, a.at, u.id, u.name, u.email, a.action, a.target, a.detail, a.actor_kind, a.token_id
         from audit_log a left join users u on u.id = a.actor_id
         where $1::bigint is null or a.id < $1 order by a.id desc limit $2",
    )
    .bind(q.before_id)
    .bind(q.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, at, uid, name, email, action, target, detail, actor_kind, token_id)| AuditEntry {
                id,
                at,
                actor: uid.map(|id| UserRef { id, name: name.unwrap_or_default(), email: email.unwrap_or_default() }),
                action,
                target,
                detail,
                actor_kind,
                token_id,
            })
            .collect(),
    ))
}
