//! Trend radar from YouTube data: the "most popular" charts per region/category (every 6 h, 1 unit each)
//! and searches for the keywords of the watchlists (once a day, 101 units per keyword – capped by
//! `SEARCH_KEYWORDS_PER_DAY`). Each run stores the sampled videos and the terms (tags, #hashtags) they use,
//! weighted by views per hour since publishing; a term is "rising" when that weight grows run over run.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{JobResult, quota};
use crate::error::{AppError, AppResult};
use crate::platforms::{self, youtube::TrendVideo};
use crate::state::AppState;

const SYNC_EVERY_HOURS: i32 = 6;
const MAX_CHART_SCOPES: usize = 5;
/// 10 × 101 units ≈ 1,000 of the default 10,000 daily units – uploads (≈ 1,600 each) keep enough room.
pub const SEARCH_KEYWORDS_PER_DAY: usize = 10;
const SEARCH_WINDOW_DAYS: i64 = 7;
/// search.list (100) + videos.list for the numbers (1).
pub const SEARCH_UNITS: i64 = 101;
pub const SEARCH_QUOTA: &str = "youtube_search";
/// Manual "sync now" of the trends: at most once per hour for the whole Hub.
pub const MANUAL_SYNC_EVERY_MINUTES: i64 = 60;
pub const DEFAULT_REGION: &str = "DE";

pub fn chart_scope(region: &str, category: Option<&str>) -> String {
    format!("chart:{region}:{}", category.unwrap_or("0"))
}

pub fn search_scope(watchlist: Uuid, keyword: &str) -> String {
    format!("search:{watchlist}:{}", keyword.to_lowercase())
}

/// Lower-case tags and #hashtags of a video, without duplicates.
pub fn terms(video: &TrendVideo) -> Vec<String> {
    let mut out: Vec<String> = video.tags.iter().map(|t| t.trim().to_lowercase()).filter(|t| t.chars().count() >= 2).collect();
    for word in video.title.split_whitespace() {
        if let Some(tag) = word.strip_prefix('#') {
            let tag: String = tag.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>().to_lowercase();
            if tag.chars().count() >= 2 {
                out.push(format!("#{tag}"));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Views per hour since publishing (at least one hour, so brand-new uploads do not explode).
pub fn velocity(video: &TrendVideo, now: DateTime<Utc>) -> f64 {
    let hours = video.published_at.map_or(24.0 * 7.0, |p| ((now - p).num_minutes() as f64 / 60.0).max(1.0));
    video.views.max(0) as f64 / hours
}

async fn store_run(state: &AppState, scope: &str, run_at: DateTime<Utc>, videos: &[TrendVideo]) -> AppResult<()> {
    let mut by_term: HashMap<String, (i32, f64)> = HashMap::new();
    for (rank, v) in videos.iter().enumerate() {
        sqlx::query(
            "insert into trend_videos (run_at, scope, video_id, title, channel_title, tags, views, published_at, rank)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(run_at)
        .bind(scope)
        .bind(&v.video_id)
        .bind(v.title.chars().take(300).collect::<String>())
        .bind(v.channel_title.chars().take(200).collect::<String>())
        .bind(v.tags.iter().take(30).cloned().collect::<Vec<_>>())
        .bind(v.views)
        .bind(v.published_at)
        .bind(rank as i32 + 1)
        .execute(&state.db)
        .await?;
        let speed = velocity(v, run_at);
        for t in terms(v) {
            let e = by_term.entry(t).or_default();
            e.0 += 1;
            e.1 += speed;
        }
    }
    for (term, (count, speed)) in by_term {
        sqlx::query("insert into trend_terms (run_at, scope, term, videos, velocity) values ($1, $2, $3, $4, $5)")
            .bind(run_at)
            .bind(scope)
            .bind(term.chars().take(100).collect::<String>())
            .bind(count)
            .bind(speed)
            .execute(&state.db)
            .await?;
    }
    Ok(())
}

/// The channel whose token is used for the public YouTube data (any connected YouTube channel).
async fn youtube_channel(state: &AppState) -> AppResult<Option<Uuid>> {
    let row: Option<(Uuid,)> = sqlx::query_as(
        "select id from channels where platform = 'youtube' and disconnected_at is null and access_token is not null order by connected_at limit 1",
    )
    .fetch_optional(&state.db)
    .await?;
    Ok(row.map(|(id,)| id))
}

/// Recurring job: charts every run, keyword searches once a day per watchlist (budgeted), then plans the next run.
pub async fn trend_sync_job(state: &AppState) -> JobResult {
    if let Err(e) = sync(state).await {
        tracing::warn!(error = %e.message, "trend sync failed");
    }
    sqlx::query("insert into jobs (kind, run_at) values ('trend_sync', now() + make_interval(hours => $1))")
        .bind(SYNC_EVERY_HOURS)
        .execute(&state.db)
        .await
        .map_err(AppError::from)?;
    Ok(None)
}

pub async fn sync(state: &AppState) -> platforms::PResult<()> {
    let Some(channel) = youtube_channel(state).await? else { return Ok(()) };
    let auth = platforms::channel_auth(state, channel).await?;
    let now = Utc::now();
    type Row = (Uuid, Vec<String>, String, Option<String>, Option<DateTime<Utc>>);
    let watchlists: Vec<Row> =
        sqlx::query_as("select id, keywords, region_code, category_id, last_search_at from trend_watchlists order by last_search_at nulls first")
            .fetch_all(&state.db)
            .await
            .map_err(AppError::from)?;

    let mut charts: Vec<(String, Option<String>)> = watchlists.iter().map(|w| (w.2.clone(), w.3.clone())).collect();
    charts.push((DEFAULT_REGION.into(), None));
    charts.sort();
    charts.dedup();
    for (region, category) in charts.into_iter().take(MAX_CHART_SCOPES) {
        let videos = platforms::youtube::most_popular(state, &auth, &region, category.as_deref()).await?;
        store_run(state, &chart_scope(&region, category.as_deref()), now, &videos).await?;
    }

    // The search budget is a rolling 24 h window over everything recorded in quota_log – it holds across runs,
    // restarts, manual syncs and watchlist edits.
    let limit = SEARCH_KEYWORDS_PER_DAY as i64 * SEARCH_UNITS;
    for (id, keywords, region, _, last) in watchlists {
        if last.is_some_and(|l| now - l < Duration::hours(20)) || keywords.is_empty() {
            continue;
        }
        // A watchlist is searched completely or not at all (it waits for budget in a later run).
        if quota::used(state, SEARCH_QUOTA, None, Duration::hours(24)).await? + keywords.len() as i64 * SEARCH_UNITS > limit {
            break;
        }
        for keyword in &keywords {
            if !quota::try_spend(state, SEARCH_QUOTA, None, SEARCH_UNITS, limit, Duration::hours(24)).await? {
                return Ok(());
            }
            let videos = platforms::youtube::search_recent(state, &auth, keyword, &region, now - Duration::days(SEARCH_WINDOW_DAYS)).await?;
            store_run(state, &search_scope(id, keyword), now, &videos).await?;
        }
        sqlx::query("update trend_watchlists set last_search_at = $2 where id = $1")
            .bind(id)
            .bind(now)
            .execute(&state.db)
            .await
            .map_err(AppError::from)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_terms() {
        let v = TrendVideo {
            video_id: "a".into(),
            title: "Mein #Winter Vlog #2026! #x".into(),
            channel_title: String::new(),
            tags: vec!["Winter".into(), "vlog".into(), "a".into()],
            views: 1000,
            published_at: Some(Utc::now() - Duration::hours(10)),
        };
        assert_eq!(terms(&v), vec!["#2026", "#winter", "vlog", "winter"]);
        assert!((velocity(&v, Utc::now()) - 100.0).abs() < 1.0);
    }
}
