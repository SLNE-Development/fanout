//! Title / thumbnail A/B tests by rotation. YouTube's own "Test & Compare" (Studio) has no API, so the Hub
//! switches the live variant itself every `rotation_minutes` (round robin) and records the public view
//! counter at each switch. The winner is the variant with the most views per hour across its windows.
//!
//! Limits (also in docs/api.md): the public view counter lags and is rounded for new videos, the windows
//! see different times of day and an ageing video (round robin only evens this out over many rotations),
//! and views per hour ignore click-through rate and watch time, which YouTube's own test weighs. Each switch
//! costs ~101 quota units (videos.list + videos.update + thumbnails.set).

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::JobResult;
use crate::error::{AppError, AppResult};
use crate::platforms::{self, ChannelAuth, PResult};
use crate::scheduler::JobError;
use crate::state::AppState;

/// The best variant must lead the second by this share to count as a clear winner.
pub const CLEAR_LEAD: f64 = 0.05;
/// Quota of one switch: videos.list (1) + videos.update (50) + thumbnails.set (50).
pub const SWITCH_UNITS: i64 = 101;
/// Rolling 24 h budget for all A/B switches of the Hub (of the default 10,000 units per project and day).
pub const UNITS_PER_DAY: i64 = 3000;
pub const QUOTA_KIND: &str = "youtube_abtest";

/// Quota a test spends per day at its rotation.
pub fn daily_units(rotation_minutes: i32) -> i64 {
    (24 * 60 / i64::from(rotation_minutes.max(1))).max(1) * SWITCH_UNITS
}

async fn spend(state: &AppState) -> AppResult<bool> {
    super::quota::try_spend(state, QUOTA_KIND, None, SWITCH_UNITS, UNITS_PER_DAY, Duration::hours(24)).await
}

/// No budget left: try again in an hour (the current variant simply stays live longer).
fn later(now: DateTime<Utc>, ends_at: DateTime<Utc>) -> Option<DateTime<Utc>> {
    Some((now + Duration::hours(1)).min(ends_at.max(now + Duration::minutes(5))))
}

#[derive(sqlx::FromRow)]
struct TestRow {
    channel_id: Uuid,
    video_id: String,
    status: String,
    rotation_minutes: i32,
    start_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    current_variant: Option<i32>,
}

#[derive(sqlx::FromRow, Clone)]
pub struct Variant {
    pub position: i32,
    pub title: Option<String>,
    pub thumbnail_key: Option<String>,
}

/// Per-variant result: summed views and hours of all its finished windows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    pub position: i32,
    pub views: i64,
    pub hours: f64,
}

impl Score {
    pub fn per_hour(&self) -> Option<f64> {
        (self.hours > 0.0).then(|| self.views as f64 / self.hours)
    }
}

/// `(winner, clear)`: the best views per hour; not clear when the lead over the second is below `CLEAR_LEAD`
/// (then the first variant stays, like YouTube keeps the original without a clear result).
pub fn winner(scores: &[Score]) -> Option<(i32, bool)> {
    let mut rated: Vec<(i32, f64)> = scores.iter().filter_map(|s| Some((s.position, s.per_hour()?))).collect();
    rated.sort_by(|a, b| b.1.total_cmp(&a.1));
    let best = *rated.first()?;
    let clear = rated.get(1).is_none_or(|second| best.1 > 0.0 && (best.1 - second.1) / best.1 >= CLEAR_LEAD);
    Some(if clear { (best.0, true) } else { (0, false) })
}

pub async fn scores(state: &AppState, test_id: Uuid) -> AppResult<Vec<Score>> {
    let rows: Vec<(i32, i64, f64)> = sqlx::query_as(
        "select position, coalesce(sum(views_end - views_start), 0)::bigint,
                coalesce(sum(extract(epoch from ended_at - started_at) / 3600.0), 0)::float8
         from ab_test_windows where test_id = $1 and ended_at is not null group by position order by position",
    )
    .bind(test_id)
    .fetch_all(&state.db)
    .await?;
    Ok(rows.into_iter().map(|(position, views, hours)| Score { position, views, hours }).collect())
}

pub async fn variants(state: &AppState, test_id: Uuid) -> AppResult<Vec<Variant>> {
    Ok(sqlx::query_as(
        "select v.position, v.title, m.storage_key as thumbnail_key
         from ab_test_variants v left join media m on m.id = v.thumbnail_media_id
         where v.test_id = $1 order by v.position",
    )
    .bind(test_id)
    .fetch_all(&state.db)
    .await?)
}

pub async fn apply(state: &AppState, auth: &ChannelAuth, video_id: &str, v: &Variant) -> PResult<()> {
    if let Some(title) = &v.title {
        platforms::youtube::set_title(state, auth, video_id, title).await?;
    }
    if let Some(key) = &v.thumbnail_key {
        platforms::youtube::set_thumbnail(state, auth, video_id, key).await?;
    }
    Ok(())
}

async fn views(state: &AppState, auth: &ChannelAuth, video_id: &str) -> PResult<i64> {
    let counts = platforms::youtube::view_counts(state, auth, &[video_id.to_owned()]).await?;
    counts.get(video_id).copied().ok_or_else(|| platforms::PlatformError::fatal("YouTube: Video nicht gefunden"))
}

async fn open_window(state: &AppState, test_id: Uuid, position: i32, views: i64) -> AppResult<()> {
    sqlx::query("insert into ab_test_windows (test_id, position, started_at, views_start) values ($1, $2, now(), $3)")
        .bind(test_id)
        .bind(position)
        .bind(views)
        .execute(&state.db)
        .await?;
    sqlx::query("update ab_tests set current_variant = $2, status = 'running' where id = $1").bind(test_id).bind(position).execute(&state.db).await?;
    Ok(())
}

pub async fn ab_test_failed(state: &AppState, test_id: Uuid, message: &str) -> AppResult<()> {
    sqlx::query("update ab_tests set status = 'failed', error = $2, finished_at = now() where id = $1 and status in ('planned', 'running')")
        .bind(test_id)
        .bind(message)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// One step of a test: start it, rotate to the next variant, or finish and apply the winner.
pub async fn ab_test_job(state: &AppState, test_id: Option<Uuid>) -> JobResult {
    let test_id = test_id.ok_or_else(|| JobError::Fatal("ab_test job without test".into()))?;
    let row: Option<TestRow> = sqlx::query_as(
        "select channel_id, video_id, status, rotation_minutes, start_at, ends_at, current_variant from ab_tests where id = $1",
    )
    .bind(test_id)
    .fetch_optional(&state.db)
    .await
    .map_err(AppError::from)?;
    let Some(t) = row else { return Ok(None) };
    let now = Utc::now();
    let next_at = |now: DateTime<Utc>| (now + Duration::minutes(t.rotation_minutes.into())).min(t.ends_at);
    let all = variants(state, test_id).await?;
    if all.len() < 2 {
        return Err(JobError::Fatal("Der Test hat weniger als zwei Varianten".into()));
    }
    match t.status.as_str() {
        "planned" => {
            if now < t.start_at {
                return Ok(Some(t.start_at));
            }
            if !spend(state).await? {
                if now >= t.ends_at {
                    return Err(JobError::Fatal("Der Test konnte mangels YouTube-Kontingent nicht starten".into()));
                }
                return Ok(later(now, t.ends_at));
            }
            let auth = platforms::channel_auth(state, t.channel_id).await?;
            apply(state, &auth, &t.video_id, &all[0]).await?;
            open_window(state, test_id, 0, views(state, &auth, &t.video_id).await?).await?;
            Ok(Some(next_at(now)))
        }
        "running" => {
            // Ending is always allowed (the winner has to be applied); a rotation waits for budget.
            if now < t.ends_at && !spend(state).await? {
                return Ok(later(now, t.ends_at));
            }
            if now >= t.ends_at {
                super::quota::record(state, QUOTA_KIND, None, SWITCH_UNITS).await?;
            }
            let auth = platforms::channel_auth(state, t.channel_id).await?;
            let current = views(state, &auth, &t.video_id).await?;
            sqlx::query("update ab_test_windows set ended_at = now(), views_end = $2 where test_id = $1 and ended_at is null")
                .bind(test_id)
                .bind(current)
                .execute(&state.db)
                .await
                .map_err(AppError::from)?;
            if now >= t.ends_at {
                let (win, clear) = winner(&scores(state, test_id).await?).unwrap_or((0, false));
                if t.current_variant != Some(win)
                    && let Some(v) = all.iter().find(|v| v.position == win)
                {
                    apply(state, &auth, &t.video_id, v).await?;
                }
                sqlx::query(
                    "update ab_tests set status = 'finished', winner_variant = $2, clear_winner = $3, current_variant = $2, finished_at = now()
                     where id = $1",
                )
                .bind(test_id)
                .bind(win)
                .bind(clear)
                .execute(&state.db)
                .await
                .map_err(AppError::from)?;
                crate::audit::record(&state.db, None, "abtest.finished", Some(test_id.to_string()), serde_json::json!({ "winner": win, "clear": clear }))
                    .await;
                let title: Option<(String,)> = sqlx::query_as(
                    "select p.title from ab_tests a join post_targets t on t.id = a.target_id join posts p on p.id = t.post_id where a.id = $1",
                )
                .bind(test_id)
                .fetch_optional(&state.db)
                .await
                .map_err(AppError::from)?;
                let url = format!("https://www.youtube.com/watch?v={}", t.video_id);
                crate::notify::abtest_finished(state, test_id, &title.map(|t| t.0).unwrap_or_default(), win + 1, clear, &url).await;
                return Ok(None);
            }
            let next = (t.current_variant.unwrap_or(0) + 1).rem_euclid(all.len() as i32);
            let variant = all.iter().find(|v| v.position == next).unwrap_or(&all[0]);
            apply(state, &auth, &t.video_id, variant).await?;
            open_window(state, test_id, variant.position, current).await?;
            Ok(Some(next_at(now)))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_clear_winner_or_keeps_first() {
        let s = |position, views, hours| Score { position, views, hours };
        assert_eq!(winner(&[s(0, 100, 10.0), s(1, 200, 10.0)]), Some((1, true)));
        // 2 % lead is not clear: the first variant stays.
        assert_eq!(winner(&[s(0, 100, 10.0), s(1, 102, 10.0)]), Some((0, false)));
        assert_eq!(winner(&[s(0, 0, 0.0), s(1, 50, 5.0)]), Some((1, true)));
        assert_eq!(winner(&[]), None);
    }
}
