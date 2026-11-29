//! Analytics from the Hub's metric snapshots (taken every 6 h), plus live YouTube details.

use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ChannelRef;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::platforms::{self, Platform};
use crate::state::AppState;

#[derive(Serialize, Default, Clone, sqlx::FromRow)]
pub struct Metrics {
    views: i64,
    likes: i64,
    comments: i64,
    shares: i64,
    saves: Option<i64>,
    reach: Option<i64>,
    watch_time_minutes: Option<f64>,
    avg_view_duration_s: Option<f64>,
}

#[derive(Deserialize)]
pub struct Period {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

/// `channel_id` may repeat, which serde's query parser cannot express – so it is read from the raw query.
fn channel_filter(raw: Option<&str>) -> Vec<Uuid> {
    raw.map(|q| {
        url::form_urlencoded::parse(q.as_bytes())
            .filter(|(k, _)| k == "channel_id")
            .filter_map(|(_, v)| Uuid::parse_str(&v).ok())
            .collect()
    })
    .unwrap_or_default()
}

/// Channels whose analytics the user may see, narrowed to `requested` when given.
async fn visible_channels(state: &AppState, user: &CurrentUser, requested: &[Uuid]) -> AppResult<Vec<(Uuid, String)>> {
    user.grants.require_anywhere("analytics.view")?;
    let rows: Vec<(Uuid, String)> = sqlx::query_as("select id, platform from channels").fetch_all(&state.db).await?;
    Ok(rows
        .into_iter()
        .filter(|(id, _)| user.grants.has_on("analytics.view", *id))
        .filter(|(id, _)| requested.is_empty() || requested.contains(id))
        .collect())
}

/// Dates outside this range are refused, so date arithmetic (previous period, day series) cannot overflow.
fn in_range(day: NaiveDate) -> bool {
    let min = NaiveDate::from_ymd_opt(2000, 1, 1).expect("valid date");
    let max = NaiveDate::from_ymd_opt(2100, 12, 31).expect("valid date");
    (min..=max).contains(&day)
}

fn period(p: &Period) -> AppResult<(NaiveDate, NaiveDate)> {
    if p.from.is_some_and(|d| !in_range(d)) || p.to.is_some_and(|d| !in_range(d)) {
        return Err(AppError::Validation("Datum muss zwischen 2000 und 2100 liegen".into()));
    }
    let to = p.to.unwrap_or_else(|| Utc::now().date_naive());
    let from = p.from.unwrap_or_else(|| to - Days::new(27));
    if !in_range(from) || from > to || (to - from).num_days() > 400 {
        return Err(AppError::Validation("Ungültiger Zeitraum".into()));
    }
    Ok((from, to))
}

fn start_of(day: NaiveDate) -> DateTime<Utc> {
    day.and_hms_opt(0, 0, 0).expect("midnight").and_utc()
}

#[derive(sqlx::FromRow)]
struct DeltaRow {
    target_id: Uuid,
    post_id: Uuid,
    platform: String,
    views: i64,
    likes: i64,
    comments: i64,
    shares: i64,
    saves: Option<i64>,
    reach: Option<i64>,
    watch_time_minutes: Option<f64>,
    avg_view_duration_s: Option<f64>,
}

/// Growth of every target's counters between `start` and `end` (latest snapshot before each point).
async fn deltas(state: &AppState, channels: &[Uuid], start: DateTime<Utc>, end: DateTime<Utc>) -> AppResult<Vec<DeltaRow>> {
    Ok(sqlx::query_as(
        "with t as (
             select pt.id, pt.post_id, c.platform from post_targets pt join channels c on c.id = pt.channel_id
             where pt.channel_id = any($1)
         ),
         e as (select distinct on (target_id) * from metric_snapshots where target_id in (select id from t) and at < $3 order by target_id, at desc),
         s as (select distinct on (target_id) * from metric_snapshots where target_id in (select id from t) and at < $2 order by target_id, at desc)
         select t.id as target_id, t.post_id, t.platform,
                e.views - coalesce(s.views, 0) as views,
                e.likes - coalesce(s.likes, 0) as likes,
                e.comments - coalesce(s.comments, 0) as comments,
                e.shares - coalesce(s.shares, 0) as shares,
                e.saves - coalesce(s.saves, 0) as saves,
                e.reach as reach,
                e.watch_time_minutes - coalesce(s.watch_time_minutes, 0) as watch_time_minutes,
                e.avg_view_duration_s as avg_view_duration_s
         from t join e on e.target_id = t.id left join s on s.target_id = t.id",
    )
    .bind(channels)
    .bind(start)
    .bind(end)
    .fetch_all(&state.db)
    .await?)
}

fn sum(rows: &[&DeltaRow]) -> Metrics {
    let opt_sum = |f: &dyn Fn(&DeltaRow) -> Option<i64>| {
        let vals: Vec<i64> = rows.iter().filter_map(|r| f(r)).collect();
        (!vals.is_empty()).then(|| vals.iter().sum())
    };
    let weighted: Vec<(f64, f64)> = rows.iter().filter_map(|r| r.avg_view_duration_s.map(|a| (a, r.views.max(0) as f64))).collect();
    let weight: f64 = weighted.iter().map(|(_, w)| w).sum();
    let watch: Vec<f64> = rows.iter().filter_map(|r| r.watch_time_minutes).collect();
    Metrics {
        views: rows.iter().map(|r| r.views).sum(),
        likes: rows.iter().map(|r| r.likes).sum(),
        comments: rows.iter().map(|r| r.comments).sum(),
        shares: rows.iter().map(|r| r.shares).sum(),
        saves: opt_sum(&|r| r.saves),
        reach: opt_sum(&|r| r.reach),
        watch_time_minutes: (!watch.is_empty()).then(|| watch.iter().sum()),
        avg_view_duration_s: (weight > 0.0).then(|| weighted.iter().map(|(a, w)| a * w).sum::<f64>() / weight),
    }
}

#[derive(Serialize)]
pub struct PlatformRow {
    platform: String,
    views: i64,
    likes: i64,
    comments: i64,
    shares: i64,
    followers: Option<i64>,
    follower_delta: Option<i64>,
}

#[derive(Serialize)]
pub struct TopPost {
    post_id: Uuid,
    title: String,
    platforms: Vec<String>,
    views: i64,
    avg_view_duration_s: Option<f64>,
}

#[derive(Serialize)]
pub struct Overview {
    totals: Metrics,
    previous_totals: Metrics,
    by_platform: Vec<PlatformRow>,
    daily: Vec<BTreeMap<&'static str, serde_json::Value>>,
    top_posts: Vec<TopPost>,
    last_sync_at: Option<DateTime<Utc>>,
}

pub async fn overview(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(p): Query<Period>,
    uri: axum::http::Uri,
) -> AppResult<Json<Overview>> {
    let (from, to) = period(&p)?;
    let channels = visible_channels(&state, &user, &channel_filter(uri.query())).await?;
    let ids: Vec<Uuid> = channels.iter().map(|(id, _)| *id).collect();
    let (start, end) = (start_of(from), start_of(to + Days::new(1)));
    let len = end - start;

    let current = deltas(&state, &ids, start, end).await?;
    let previous = deltas(&state, &ids, start - len, start).await?;
    let totals = sum(&current.iter().collect::<Vec<_>>());
    let previous_totals = sum(&previous.iter().collect::<Vec<_>>());

    // Followers: latest count per channel now and before the period.
    let followers: Vec<(String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "select c.platform,
                (select followers from channel_snapshots s where s.channel_id = c.id and s.at < $2 order by at desc limit 1),
                (select followers from channel_snapshots s where s.channel_id = c.id and s.at < $3 order by at desc limit 1)
         from channels c where c.id = any($1)",
    )
    .bind(&ids)
    .bind(end)
    .bind(start)
    .fetch_all(&state.db)
    .await?;

    let mut by_platform = Vec::new();
    for platform in Platform::ALL {
        let p = platform.as_str();
        if !channels.iter().any(|(_, cp)| cp == p) {
            continue;
        }
        let rows: Vec<&DeltaRow> = current.iter().filter(|r| r.platform == p).collect();
        let m = sum(&rows);
        let f: Vec<&(String, Option<i64>, Option<i64>)> = followers.iter().filter(|(fp, _, _)| fp == p).collect();
        let now_total: Option<i64> = f.iter().filter_map(|(_, n, _)| *n).reduce(|a, b| a + b);
        // Only channels with a count at both points are compared; a channel without an earlier snapshot would
        // otherwise count its whole follower base as growth.
        let deltas: Vec<i64> = f.iter().filter_map(|(_, n, b)| n.zip(*b)).map(|(n, b)| n - b).collect();
        by_platform.push(PlatformRow {
            platform: p.to_owned(),
            views: m.views,
            likes: m.likes,
            comments: m.comments,
            shares: m.shares,
            followers: now_total,
            follower_delta: (!deltas.is_empty()).then(|| deltas.iter().sum()),
        });
    }

    // Daily views gained per platform: cumulative views at the end of each day, differenced.
    let cumulative: Vec<(NaiveDate, String, i64)> = sqlx::query_as(
        "with days as (select generate_series($2::date - 1, $3::date, interval '1 day')::date as d),
              t as (select pt.id, c.platform from post_targets pt join channels c on c.id = pt.channel_id where pt.channel_id = any($1))
         select days.d, t.platform,
                coalesce(sum((select m.views from metric_snapshots m where m.target_id = t.id and m.at < days.d + 1 order by m.at desc limit 1)), 0)::bigint
         from days cross join t group by days.d, t.platform order by days.d",
    )
    .bind(&ids)
    .bind(from)
    .bind(to)
    .fetch_all(&state.db)
    .await?;
    let mut cum: HashMap<(NaiveDate, String), i64> = HashMap::new();
    for (d, p, v) in cumulative {
        cum.insert((d, p), v);
    }
    let mut daily = Vec::new();
    let mut day = from;
    while day <= to {
        let mut entry = BTreeMap::new();
        entry.insert("date", serde_json::json!(day.to_string()));
        for platform in Platform::ALL {
            let p = platform.as_str().to_owned();
            let today = cum.get(&(day, p.clone())).copied().unwrap_or(0);
            let yesterday = cum.get(&(day - Days::new(1), p.clone())).copied().unwrap_or(0);
            entry.insert(platform.as_str(), serde_json::json!((today - yesterday).max(0)));
        }
        daily.push(entry);
        day = day + Days::new(1);
    }

    // Top posts by views gained in the period.
    let mut by_post: HashMap<Uuid, Vec<&DeltaRow>> = HashMap::new();
    for r in &current {
        by_post.entry(r.post_id).or_default().push(r);
    }
    let post_ids: Vec<Uuid> = by_post.keys().copied().collect();
    let titles: HashMap<Uuid, String> = sqlx::query_as::<_, (Uuid, String)>("select id, title from posts where id = any($1)")
        .bind(&post_ids)
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .collect();
    let mut top_posts: Vec<TopPost> = by_post
        .into_iter()
        .map(|(post_id, rows)| {
            let m = sum(&rows);
            let mut platforms: Vec<String> = rows.iter().map(|r| r.platform.clone()).collect();
            platforms.sort();
            platforms.dedup();
            TopPost { post_id, title: titles.get(&post_id).cloned().unwrap_or_default(), platforms, views: m.views, avg_view_duration_s: m.avg_view_duration_s }
        })
        .collect();
    top_posts.sort_by_key(|a| std::cmp::Reverse(a.views));
    top_posts.truncate(10);

    let (last_sync_at,): (Option<DateTime<Utc>>,) = sqlx::query_as("select max(at) from metric_snapshots").fetch_one(&state.db).await?;
    Ok(Json(Overview { totals, previous_totals, by_platform, daily, top_posts, last_sync_at }))
}

#[derive(Serialize)]
pub struct SeriesPoint {
    at: DateTime<Utc>,
    #[serde(flatten)]
    metrics: Metrics,
}

#[derive(Serialize)]
pub struct TargetAnalytics {
    target_id: Uuid,
    channel: ChannelRef,
    latest: Option<Metrics>,
    series: Vec<SeriesPoint>,
}

#[derive(Serialize)]
pub struct PostAnalytics {
    targets: Vec<TargetAnalytics>,
}

pub async fn post(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<PostAnalytics>> {
    user.grants.require_anywhere("analytics.view")?;
    let targets: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "select t.id, c.id, c.platform, c.display_name from post_targets t join channels c on c.id = t.channel_id where t.post_id = $1",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let targets: Vec<_> = targets.into_iter().filter(|(_, ch, _, _)| user.grants.has_on("analytics.view", *ch)).collect();
    if targets.is_empty() {
        return Err(AppError::NotFound);
    }
    let mut out = Vec::new();
    for (target_id, ch, platform, display_name) in targets {
        let rows: Vec<(DateTime<Utc>, i64, i64, i64, i64, Option<i64>, Option<i64>, Option<f64>, Option<f64>)> = sqlx::query_as(
            "select at, views, likes, comments, shares, saves, reach, watch_time_minutes, avg_view_duration_s
             from metric_snapshots where target_id = $1 order by at",
        )
        .bind(target_id)
        .fetch_all(&state.db)
        .await?;
        let series: Vec<SeriesPoint> = rows
            .into_iter()
            .map(|(at, views, likes, comments, shares, saves, reach, watch, avg)| SeriesPoint {
                at,
                metrics: Metrics { views, likes, comments, shares, saves, reach, watch_time_minutes: watch, avg_view_duration_s: avg },
            })
            .collect();
        out.push(TargetAnalytics {
            target_id,
            channel: ChannelRef { id: ch, platform, display_name },
            latest: series.last().map(|p| p.metrics.clone()),
            series,
        });
    }
    Ok(Json(PostAnalytics { targets: out }))
}

#[derive(Serialize)]
pub struct Retention {
    ratio: f64,
    watch_ratio: f64,
}

#[derive(Serialize)]
pub struct Traffic {
    source: String,
    views: i64,
}

#[derive(Serialize)]
pub struct YouTubeDetails {
    retention: Vec<Retention>,
    traffic_sources: Vec<Traffic>,
}

pub async fn youtube(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<YouTubeDetails>> {
    let row: Option<(Uuid, Option<String>, Option<DateTime<Utc>>)> = sqlx::query_as(
        "select c.id, t.remote_id, t.published_at from post_targets t join channels c on c.id = t.channel_id
         where t.post_id = $1 and c.platform = 'youtube'",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (channel, remote, published) = row.ok_or(AppError::NotFound)?;
    user.grants.require_on("analytics.view", channel)?;
    let (Some(video_id), Some(published)) = (remote, published) else {
        return Err(AppError::Conflict("Das Video ist noch nicht veröffentlicht".into()));
    };
    let auth = platforms::channel_auth(&state, channel).await?;
    let (retention, traffic) = platforms::youtube::details(&state, &auth, &video_id, published).await?;
    Ok(Json(YouTubeDetails {
        retention: retention.into_iter().map(|(ratio, watch_ratio)| Retention { ratio, watch_ratio }).collect(),
        traffic_sources: traffic.into_iter().map(|(source, views)| Traffic { source, views }).collect(),
    }))
}

fn csv_field(value: &str) -> String {
    // Leading =, +, - or @ (and tab / carriage return before them) would be run as a formula by spreadsheet apps.
    let safe = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{value}") } else { value.to_owned() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

pub async fn export(State(state): State<AppState>, user: CurrentUser, Query(p): Query<Period>, uri: axum::http::Uri) -> AppResult<Response> {
    user.grants.require_anywhere("analytics.export")?;
    let (from, to) = period(&p)?;
    let channels: Vec<Uuid> = visible_channels(&state, &user, &channel_filter(uri.query()))
        .await?
        .into_iter()
        .filter(|(id, _)| user.grants.has_on("analytics.export", *id))
        .map(|(id, _)| id)
        .collect();
    let rows = deltas(&state, &channels, start_of(from), start_of(to + Days::new(1))).await?;
    let names: HashMap<Uuid, (String, String)> = sqlx::query_as::<_, (Uuid, String, String)>(
        "select t.id, p.title, c.display_name from post_targets t join posts p on p.id = t.post_id join channels c on c.id = t.channel_id
         where t.id = any($1)",
    )
    .bind(rows.iter().map(|r| r.target_id).collect::<Vec<_>>())
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .map(|(id, title, channel)| (id, (title, channel)))
    .collect();
    let mut csv = String::from("post;plattform;kanal;aufrufe;likes;kommentare;shares;gespeichert;reichweite;wiedergabezeit_min;durchschnitt_s\n");
    for r in &rows {
        let (title, channel) = names.get(&r.target_id).cloned().unwrap_or_default();
        let opt = |v: Option<String>| v.unwrap_or_default();
        csv.push_str(&format!(
            "{};{};{};{};{};{};{};{};{};{};{}\n",
            csv_field(&title),
            r.platform,
            csv_field(&channel),
            r.views,
            r.likes,
            r.comments,
            r.shares,
            opt(r.saves.map(|v| v.to_string())),
            opt(r.reach.map(|v| v.to_string())),
            opt(r.watch_time_minutes.map(|v| format!("{v:.1}"))),
            opt(r.avg_view_duration_s.map(|v| format!("{v:.1}"))),
        ));
    }
    let filename = format!("fanout-analytics-{from}-{to}.csv");
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{filename}\"")),
        ],
        csv,
    )
        .into_response())
}
