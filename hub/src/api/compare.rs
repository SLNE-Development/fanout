//! Deeper analytics for one post: the YouTube audience retention curve (for "where do viewers drop off,
//! with the frame at that point") and all targets of a post side by side.

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::ChannelRef;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::platforms;
use crate::state::AppState;

#[derive(Serialize)]
pub struct RetentionPoint {
    /// Position in the video, 0.01 … 1.0.
    ratio: f64,
    /// The same position in milliseconds (when the video length is known) – to show the frame there.
    at_ms: Option<i64>,
    /// Share of views still watching at this point (can exceed 1 where people rewatch).
    audience_watch_ratio: f64,
    /// Compared with YouTube videos of similar length: 0 … 1, 0.5 = typical.
    relative_retention: Option<f64>,
}

#[derive(Serialize)]
pub struct Retention {
    target_id: Uuid,
    video_id: String,
    duration_ms: Option<i64>,
    points: Vec<RetentionPoint>,
    /// The steepest drop between two neighbouring points (ratio where it starts).
    biggest_drop_at: Option<f64>,
}

/// The steepest fall of the curve between two neighbouring points, as the ratio where it starts.
pub fn biggest_drop(points: &[(f64, f64)]) -> Option<f64> {
    points
        .windows(2)
        .map(|w| (w[0].0, w[0].1 - w[1].1))
        .filter(|(_, drop)| *drop > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(at, _)| at)
}

/// `GET /api/analytics/targets/:id/retention` – live from the YouTube Analytics API (data lags 1–2 days).
pub async fn retention(State(state): State<AppState>, user: CurrentUser, Path(target_id): Path<Uuid>) -> AppResult<Json<Retention>> {
    type Row = (Uuid, String, Option<String>, Option<DateTime<Utc>>, Option<i32>);
    let row: Option<Row> = sqlx::query_as(
        "select c.id, c.platform, t.remote_id, t.published_at, m.duration_ms
         from post_targets t join channels c on c.id = t.channel_id join posts p on p.id = t.post_id left join media m on m.id = coalesce(t.media_id, p.media_id)
         where t.id = $1",
    )
    .bind(target_id)
    .fetch_optional(&state.db)
    .await?;
    let (channel, platform, remote, published, duration) = row.ok_or(AppError::NotFound)?;
    if !user.grants.has_on("analytics.view", channel) {
        return Err(AppError::NotFound);
    }
    if platform != "youtube" {
        return Err(AppError::Conflict("Zuschauerbindung gibt es nur für YouTube-Videos".into()));
    }
    let (Some(video_id), Some(published)) = (remote, published) else {
        return Err(AppError::Conflict("Das Video ist noch nicht veröffentlicht".into()));
    };
    let auth = platforms::channel_auth(&state, channel).await?;
    let rows = platforms::youtube::retention(&state, &auth, &video_id, published).await?;
    let duration_ms = duration.map(i64::from);
    let biggest_drop_at = biggest_drop(&rows.iter().map(|(r, w, _)| (*r, *w)).collect::<Vec<_>>());
    Ok(Json(Retention {
        target_id,
        video_id,
        duration_ms,
        points: rows
            .into_iter()
            .map(|(ratio, audience_watch_ratio, relative_retention)| RetentionPoint {
                ratio,
                at_ms: duration_ms.map(|d| (d as f64 * ratio).round() as i64),
                audience_watch_ratio,
                relative_retention,
            })
            .collect(),
        biggest_drop_at,
    }))
}

#[derive(Serialize)]
pub struct CompareRow {
    target_id: Uuid,
    channel: ChannelRef,
    status: String,
    published_at: Option<DateTime<Utc>>,
    remote_url: Option<String>,
    snapshot_at: Option<DateTime<Utc>>,
    views: Option<i64>,
    /// Views up to 24 h after publishing (latest snapshot in that window).
    views_24h: Option<i64>,
    likes: Option<i64>,
    comments: Option<i64>,
    shares: Option<i64>,
    saves: Option<i64>,
    reach: Option<i64>,
    watch_time_minutes: Option<f64>,
    avg_view_duration_s: Option<f64>,
    /// Average view duration as share of the video length (videos only).
    avg_view_ratio: Option<f64>,
    /// likes + comments + shares + saves.
    engagement: Option<i64>,
    /// engagement / views.
    engagement_rate: Option<f64>,
    /// Followers gained by the whole channel since publishing – not only through this post.
    follower_gain: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct SnapshotRow {
    target_id: Uuid,
    channel_id: Uuid,
    platform: String,
    display_name: String,
    status: String,
    published_at: Option<DateTime<Utc>>,
    remote_url: Option<String>,
    snapshot_at: Option<DateTime<Utc>>,
    views: Option<i64>,
    views_24h: Option<i64>,
    likes: Option<i64>,
    comments: Option<i64>,
    shares: Option<i64>,
    saves: Option<i64>,
    reach: Option<i64>,
    watch_time_minutes: Option<f64>,
    avg_view_duration_s: Option<f64>,
    followers_now: Option<i64>,
    followers_before: Option<i64>,
    duration_ms: Option<i32>,
}

/// `GET /api/analytics/posts/:id/compare` – every target of a post side by side, from the stored snapshots.
pub async fn compare(State(state): State<AppState>, user: CurrentUser, Path(post_id): Path<Uuid>) -> AppResult<Json<Vec<CompareRow>>> {
    user.grants.require_anywhere("analytics.view")?;
    let rows: Vec<SnapshotRow> = sqlx::query_as(
        "select t.id as target_id, c.id as channel_id, c.platform, c.display_name, t.status, t.published_at, t.remote_url,
                s.at as snapshot_at, s.views,
                (select m.views from metric_snapshots m where m.target_id = t.id and m.at <= t.published_at + interval '24 hours'
                 order by m.at desc limit 1) as views_24h,
                s.likes, s.comments, s.shares, s.saves, s.reach, s.watch_time_minutes, s.avg_view_duration_s,
                (select followers from channel_snapshots f where f.channel_id = c.id order by f.at desc limit 1) as followers_now,
                (select followers from channel_snapshots f where f.channel_id = c.id and f.at <= t.published_at order by f.at desc limit 1)
                    as followers_before,
                md.duration_ms
         from post_targets t join channels c on c.id = t.channel_id join posts p on p.id = t.post_id
         left join media md on md.id = coalesce(t.media_id, p.media_id) and p.kind = 'video'
         left join lateral (select * from metric_snapshots m where m.target_id = t.id order by m.at desc limit 1) s on true
         where t.post_id = $1 order by c.platform, c.display_name",
    )
    .bind(post_id)
    .fetch_all(&state.db)
    .await?;
    let visible: Vec<SnapshotRow> = rows.into_iter().filter(|r| user.grants.has_on("analytics.view", r.channel_id)).collect();
    if visible.is_empty() {
        return Err(AppError::NotFound);
    }
    Ok(Json(
        visible
            .into_iter()
            .map(|r| {
                let engagement =
                    r.views.map(|_| r.likes.unwrap_or(0) + r.comments.unwrap_or(0) + r.shares.unwrap_or(0) + r.saves.unwrap_or(0));
                CompareRow {
                    target_id: r.target_id,
                    channel: ChannelRef { id: r.channel_id, platform: r.platform, display_name: r.display_name },
                    status: r.status,
                    published_at: r.published_at,
                    remote_url: r.remote_url,
                    snapshot_at: r.snapshot_at,
                    views: r.views,
                    views_24h: r.views_24h,
                    likes: r.likes,
                    comments: r.comments,
                    shares: r.shares,
                    saves: r.saves,
                    reach: r.reach,
                    watch_time_minutes: r.watch_time_minutes,
                    avg_view_duration_s: r.avg_view_duration_s,
                    avg_view_ratio: r.avg_view_duration_s.zip(r.duration_ms.filter(|d| *d > 0)).map(|(a, d)| a * 1000.0 / f64::from(d)),
                    engagement,
                    engagement_rate: engagement.zip(r.views.filter(|v| *v > 0)).map(|(e, v)| e as f64 / v as f64),
                    follower_gain: r.followers_now.zip(r.followers_before).map(|(n, b)| n - b),
                }
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::biggest_drop;

    #[test]
    fn finds_steepest_drop() {
        assert_eq!(biggest_drop(&[(0.0, 1.0), (0.1, 0.9), (0.2, 0.5), (0.3, 0.45)]), Some(0.1));
        assert_eq!(biggest_drop(&[(0.0, 1.0)]), None);
    }
}
