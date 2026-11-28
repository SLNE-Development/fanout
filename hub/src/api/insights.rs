//! Recommendations from the Hub's own data: best posting time per channel and hashtags that performed well.
//!
//! Performance of a published target = its metrics at about 7 days after publishing (latest snapshot within the
//! first 7 days, else the earliest one after), views scaled to a 7-day age, compared with the channel's median:
//! `score = 0.7 × views / median views + 0.3 × engagement rate / median engagement rate` (1.0 = typical post).
//! Targets younger than 48 hours or without snapshots have no score.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Datelike, Duration, Timelike, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ChannelRef;
use crate::auth::CurrentUser;
use crate::berlin;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

const MATURE_HOURS: f64 = 48.0;
const REFERENCE_HOURS: f64 = 168.0;
/// Below this many scored posts only platform defaults are used; below `OWN_DATA` they are mixed in.
const MIN_FOR_MIXED: usize = 4;
const OWN_DATA: usize = 12;

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct PerfRow {
    pub target_id: Uuid,
    pub channel_id: Uuid,
    pub platform: String,
    pub published_at: DateTime<Utc>,
    pub text: String,
    pub views: Option<i64>,
    pub likes: Option<i64>,
    pub comments: Option<i64>,
    pub shares: Option<i64>,
    pub age_hours: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Perf {
    pub row: PerfRow,
    /// `None` when the target is too young or has no metrics.
    pub score: Option<f64>,
    pub engagement_rate: Option<f64>,
    pub views: Option<i64>,
}

async fn load_rows(state: &AppState, channels: &[Uuid]) -> AppResult<Vec<PerfRow>> {
    Ok(sqlx::query_as(
        "select t.id as target_id, t.channel_id, c.platform, t.published_at,
                coalesce(nullif(t.options ->> 'description', ''), p.description) as text,
                m.views, m.likes, m.comments, m.shares,
                (extract(epoch from (m.at - t.published_at)) / 3600.0)::float8 as age_hours
         from post_targets t
         join posts p on p.id = t.post_id
         join channels c on c.id = t.channel_id
         left join lateral (
             select s.* from metric_snapshots s where s.target_id = t.id
             order by (s.at <= t.published_at + interval '7 days') desc,
                      case when s.at <= t.published_at + interval '7 days' then s.at end desc nulls last,
                      s.at asc
             limit 1
         ) m on true
         where t.status = 'published' and t.published_at is not null and t.channel_id = any($1)
           and t.published_at > now() - interval '365 days'",
    )
    .bind(channels)
    .fetch_all(&state.db)
    .await?)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let mid = v.len() / 2;
    Some(if v.len().is_multiple_of(2) { (v[mid - 1] + v[mid]) / 2.0 } else { v[mid] })
}

/// Scores the rows, normalized per channel.
pub fn score(rows: Vec<PerfRow>) -> Vec<Perf> {
    struct Raw {
        adj_views: f64,
        er: f64,
    }
    let raw: Vec<Option<Raw>> = rows
        .iter()
        .map(|r| {
            let (views, age) = (r.views?, r.age_hours?);
            if age < MATURE_HOURS {
                return None;
            }
            let age = age.min(REFERENCE_HOURS);
            let adj_views = views.max(0) as f64 * (1.0 + REFERENCE_HOURS).ln() / (1.0 + age).ln();
            let interactions = (r.likes.unwrap_or(0) + r.comments.unwrap_or(0) + r.shares.unwrap_or(0)).max(0) as f64;
            Some(Raw { adj_views, er: interactions / (views.max(1) as f64) })
        })
        .collect();
    let mut medians: HashMap<Uuid, (Option<f64>, Option<f64>)> = HashMap::new();
    for r in &rows {
        medians.entry(r.channel_id).or_insert_with(|| {
            let mine = rows.iter().zip(&raw).filter(|(x, _)| x.channel_id == r.channel_id).filter_map(|(_, s)| s.as_ref());
            let views: Vec<f64> = mine.clone().map(|s| s.adj_views).collect();
            let ers: Vec<f64> = mine.map(|s| s.er).collect();
            (median(views), median(ers))
        });
    }
    rows.into_iter()
        .zip(raw)
        .map(|(row, raw)| {
            let views = row.views;
            let (mv, me) = medians.get(&row.channel_id).copied().unwrap_or((None, None));
            let score = raw.as_ref().map(|s| {
                let v = match mv {
                    Some(m) if m > 0.0 => (s.adj_views / m).min(10.0),
                    _ => 1.0,
                };
                let e = match me {
                    Some(m) if m > 0.0 => (s.er / m).min(10.0),
                    _ => 1.0,
                };
                0.7 * v + 0.3 * e
            });
            Perf { engagement_rate: raw.map(|s| s.er), score, views, row }
        })
        .collect()
}

async fn channel(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<ChannelRef> {
    // Recommendations are derived from the channel's posts, so the caller must also be allowed to see those.
    user.grants.require_on("analytics.view", id)?;
    user.grants.require_on("post.view", id)?;
    sqlx::query_as("select id, platform, display_name from channels where id = $1").bind(id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)
}

// ---------- best posting time ----------

/// Typical good times per platform (Berlin local time) when there is too little own data:
/// (weekdays, hours).
fn defaults(platform: &str) -> Vec<(u32, u32)> {
    let table: &[(&[u32], &[u32])] = match platform {
        "youtube" => &[(&[1, 2, 3, 4], &[17, 18]), (&[5], &[16, 17]), (&[6, 7], &[11, 15, 16])],
        "tiktok" => &[(&[2, 3, 4], &[18, 19, 20]), (&[1, 5], &[18, 19]), (&[6, 7], &[11, 19])],
        _ => &[(&[1, 2, 3, 4, 5], &[12, 18, 19]), (&[6, 7], &[10, 11])],
    };
    table.iter().flat_map(|(days, hours)| days.iter().flat_map(move |d| hours.iter().map(move |h| (*d, *h)))).collect()
}

#[derive(Serialize, Clone, Debug)]
pub struct Bucket {
    /// 1 = Monday … 7 = Sunday (Berlin local time).
    weekday: u32,
    hour: u32,
    posts: usize,
    /// Average score of the posts in this hour (1.0 = typical post of the channel).
    score: f64,
    confidence: &'static str,
}

#[derive(Serialize, Clone, Debug)]
pub struct Recommendation {
    weekday: u32,
    hour: u32,
    score: f64,
    confidence: &'static str,
    /// Posts that support it (neighbouring hours count half).
    posts: f64,
    /// `own_data` or `default`.
    source: &'static str,
}

#[derive(Serialize)]
pub struct BestTimes {
    channel: ChannelRef,
    /// `own_data`, `mixed` (own data topped up with platform defaults) or `defaults`.
    source: &'static str,
    note: String,
    /// Published posts with a score (≥ 48 h old, with metrics).
    sample_size: usize,
    published: usize,
    buckets: Vec<Bucket>,
    recommendations: Vec<Recommendation>,
}

fn confidence(samples: f64) -> &'static str {
    if samples >= 6.0 {
        "high"
    } else if samples >= 3.0 {
        "medium"
    } else {
        "low"
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Raw buckets and smoothed recommendations from scored posts, topped up with defaults when data is thin.
pub fn recommend(platform: &str, perf: &[Perf]) -> (&'static str, Vec<Bucket>, Vec<Recommendation>) {
    let scored: Vec<(u32, u32, f64)> = perf
        .iter()
        .filter_map(|p| {
            let local = berlin::to_local(p.row.published_at);
            p.score.map(|s| (berlin::weekday_number(local.weekday()), local.hour(), s))
        })
        .collect();
    let mut raw: HashMap<(u32, u32), Vec<f64>> = HashMap::new();
    for (d, h, s) in &scored {
        raw.entry((*d, *h)).or_default().push(*s);
    }
    let mut buckets: Vec<Bucket> = raw
        .iter()
        .map(|((d, h), v)| Bucket {
            weekday: *d,
            hour: *h,
            posts: v.len(),
            score: round2(v.iter().sum::<f64>() / v.len() as f64),
            confidence: confidence(v.len() as f64),
        })
        .collect();
    buckets.sort_by_key(|b| (b.weekday, b.hour));

    let source = if scored.len() >= OWN_DATA {
        "own_data"
    } else if scored.len() >= MIN_FOR_MIXED {
        "mixed"
    } else {
        "defaults"
    };
    let mut recs: Vec<Recommendation> = Vec::new();
    if source != "defaults" {
        // Smooth over neighbouring hours of the same weekday (weight 0.5) and shrink towards 1.0 (typical post).
        for d in 1..=7u32 {
            for h in 0..24u32 {
                let (mut sum, mut weight) = (0.0, 0.0);
                for (dh, w) in [(-1i32, 0.5), (0, 1.0), (1, 0.5)] {
                    let hh = (h as i32 + dh).rem_euclid(24) as u32;
                    if let Some(v) = raw.get(&(d, hh)) {
                        sum += v.iter().sum::<f64>() * w;
                        weight += v.len() as f64 * w;
                    }
                }
                if raw.get(&(d, h)).is_none_or(Vec::is_empty) {
                    continue;
                }
                let shrunk = (sum + 1.0) / (weight + 1.0);
                if shrunk > 1.0 {
                    recs.push(Recommendation { weekday: d, hour: h, score: round2(shrunk), confidence: confidence(weight), posts: weight, source: "own_data" });
                }
            }
        }
        recs.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.posts.total_cmp(&a.posts)));
        recs.truncate(5);
    }
    if recs.len() < 5 {
        for (d, h) in defaults(platform) {
            if recs.len() >= 5 {
                break;
            }
            if !recs.iter().any(|r| r.weekday == d && r.hour == h) {
                recs.push(Recommendation { weekday: d, hour: h, score: 1.0, confidence: "low", posts: 0.0, source: "default" });
            }
        }
    }
    (source, buckets, recs)
}

fn note(source: &str, n: usize) -> String {
    match source {
        "own_data" => format!("Berechnet aus {n} eigenen Posts dieses Kanals."),
        "mixed" => format!("Erst {n} auswertbare Posts – ergänzt um typische gute Zeiten der Plattform."),
        _ => "Zu wenig eigene Daten – das sind typische gute Zeiten der Plattform, keine eigenen Werte.".into(),
    }
}

pub async fn best_times(State(state): State<AppState>, user: CurrentUser, Path(channel_id): Path<Uuid>) -> AppResult<Json<BestTimes>> {
    let channel = channel(&state, &user, channel_id).await?;
    let perf = score(load_rows(&state, &[channel_id]).await?);
    let sample_size = perf.iter().filter(|p| p.score.is_some()).count();
    let (source, buckets, recommendations) = recommend(&channel.platform, &perf);
    Ok(Json(BestTimes { source, note: note(source, sample_size), sample_size, published: perf.len(), buckets, recommendations, channel }))
}

#[derive(Deserialize)]
pub struct NextQuery {
    after: Option<DateTime<Utc>>,
    /// Keep this many hours away from other posts on the channel (default 3).
    min_gap_hours: Option<i64>,
}

#[derive(Serialize)]
pub struct NextSlot {
    at: DateTime<Utc>,
    /// Berlin wall-clock time, e.g. `2026-12-01T18:00:00`.
    local: chrono::NaiveDateTime,
    weekday: u32,
    hour: u32,
    score: f64,
    confidence: &'static str,
    source: &'static str,
    note: String,
}

pub async fn next_slot(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(channel_id): Path<Uuid>,
    Query(q): Query<NextQuery>,
) -> AppResult<Json<NextSlot>> {
    let channel = channel(&state, &user, channel_id).await?;
    let now = Utc::now();
    let after = q.after.unwrap_or(now).max(now);
    if after > now + Duration::days(365) {
        return Err(AppError::Validation("Höchstens ein Jahr im Voraus".into()));
    }
    let gap = Duration::hours(q.min_gap_hours.unwrap_or(3).clamp(0, 48));
    let perf = score(load_rows(&state, &[channel_id]).await?);
    let n = perf.iter().filter(|p| p.score.is_some()).count();
    let (source, _, recs) = recommend(&channel.platform, &perf);

    let busy: Vec<(DateTime<Utc>,)> = sqlx::query_as(
        "select coalesce(t.scheduled_at, p.scheduled_at) from post_targets t join posts p on p.id = t.post_id
         where t.channel_id = $1 and coalesce(t.scheduled_at, p.scheduled_at) between $2 and $3
           and t.status in ('pending', 'scheduled', 'uploading', 'processing')",
    )
    .bind(channel_id)
    .bind(after - gap)
    .bind(after + Duration::days(15) + gap)
    .fetch_all(&state.db)
    .await?;
    let free = |at: DateTime<Utc>| busy.iter().all(|(b,)| (*b - at).abs() >= gap || gap.is_zero());

    // Earliest free hour among the best recommendations (score within 10 % of the best), else among all, within 14 days.
    let local_start = berlin::to_local(after);
    let first = local_start.date().and_hms_opt(local_start.hour(), 0, 0).expect("valid") + Duration::hours(1);
    let pick = |top: &[Recommendation]| {
        (0..14 * 24).map(|i| first + Duration::hours(i)).find_map(|local| {
            let (d, h) = (berlin::weekday_number(local.weekday()), local.hour());
            let at = berlin::from_local(local);
            top.iter().find(|r| r.weekday == d && r.hour == h).filter(|_| at > after && free(at)).map(|r| (local, at, r.clone()))
        })
    };
    let best = recs.iter().map(|r| r.score).fold(0.0, f64::max);
    let top: Vec<Recommendation> = recs.iter().filter(|r| r.score >= best * 0.9).cloned().collect();
    let (local, at, rec) = pick(&top)
        .or_else(|| pick(&recs))
        .ok_or_else(|| AppError::Conflict("In den nächsten 14 Tagen ist kein guter freier Termin zu finden".into()))?;
    Ok(Json(NextSlot { at, local, weekday: rec.weekday, hour: rec.hour, score: rec.score, confidence: rec.confidence, source, note: note(source, n) }))
}

// ---------- hashtags ----------

/// Hashtags in a text, lower-cased, in order of appearance (no duplicates). A tag starts with `#` that is not
/// preceded by a letter/digit and contains letters, digits or `_`; pure numbers (`#1`) are skipped.
pub fn extract_hashtags(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '#')) {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let tag: String = chars[start..j].iter().collect();
            if !tag.is_empty() && tag.chars().count() <= 100 && !tag.chars().all(|c| c.is_ascii_digit()) {
                let key = tag.to_lowercase();
                if !out.iter().any(|(k, _)| *k == key) {
                    out.push((key, tag));
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Deserialize)]
pub struct TagQuery {
    channel_id: Option<Uuid>,
    platform: Option<String>,
    /// Prefix filter, with or without `#`.
    q: Option<String>,
    limit: Option<usize>,
}

#[derive(Serialize, Debug)]
pub struct TagStat {
    /// Most frequent spelling, with `#`.
    tag: String,
    uses: usize,
    /// Uses with a performance score.
    scored_uses: usize,
    /// Average score (1.0 = typical post of the channel), shrunk towards 1.0 for rarely used tags.
    score: Option<f64>,
    avg_engagement_rate: Option<f64>,
    total_views: i64,
    channels: usize,
    last_used_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct Tags {
    sample_size: usize,
    note: String,
    tags: Vec<TagStat>,
}

pub fn tag_stats(perf: &[Perf], prefix: Option<&str>) -> Vec<TagStat> {
    struct Acc {
        spellings: HashMap<String, usize>,
        uses: usize,
        scores: Vec<f64>,
        ers: Vec<f64>,
        views: i64,
        channels: Vec<Uuid>,
        last: DateTime<Utc>,
    }
    let mut acc: HashMap<String, Acc> = HashMap::new();
    for p in perf {
        for (key, spelling) in extract_hashtags(&p.row.text) {
            if prefix.is_some_and(|q| !key.starts_with(q)) {
                continue;
            }
            let a = acc.entry(key).or_insert_with(|| Acc {
                spellings: HashMap::new(),
                uses: 0,
                scores: vec![],
                ers: vec![],
                views: 0,
                channels: vec![],
                last: p.row.published_at,
            });
            *a.spellings.entry(spelling).or_default() += 1;
            a.uses += 1;
            a.scores.extend(p.score);
            a.ers.extend(p.engagement_rate);
            a.views += p.views.unwrap_or(0).max(0);
            if !a.channels.contains(&p.row.channel_id) {
                a.channels.push(p.row.channel_id);
            }
            a.last = a.last.max(p.row.published_at);
        }
    }
    const PRIOR: f64 = 2.0;
    let mut out: Vec<TagStat> = acc
        .into_values()
        .map(|a| {
            let tag = a.spellings.iter().max_by(|x, y| x.1.cmp(y.1).then(y.0.cmp(x.0))).map(|(s, _)| format!("#{s}")).unwrap_or_default();
            TagStat {
                tag,
                uses: a.uses,
                scored_uses: a.scores.len(),
                score: (!a.scores.is_empty()).then(|| round2((a.scores.iter().sum::<f64>() + PRIOR) / (a.scores.len() as f64 + PRIOR))),
                avg_engagement_rate: (!a.ers.is_empty()).then(|| (a.ers.iter().sum::<f64>() / a.ers.len() as f64 * 10_000.0).round() / 10_000.0),
                total_views: a.views,
                channels: a.channels.len(),
                last_used_at: a.last,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.score.unwrap_or(0.0).total_cmp(&a.score.unwrap_or(0.0)).then(b.uses.cmp(&a.uses)).then(a.tag.cmp(&b.tag))
    });
    out
}

pub async fn hashtags(State(state): State<AppState>, user: CurrentUser, Query(q): Query<TagQuery>) -> AppResult<Json<Tags>> {
    user.grants.require_anywhere("analytics.view")?;
    let channels: Vec<Uuid> = sqlx::query_as::<_, (Uuid, String)>("select id, platform from channels")
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .filter(|(id, platform)| {
            // Tags come from post texts: only channels whose posts the caller may see.
            user.grants.has_on("analytics.view", *id)
                && user.grants.has_on("post.view", *id)
                && q.channel_id.is_none_or(|c| c == *id)
                && q.platform.as_deref().is_none_or(|p| p == platform)
        })
        .map(|(id, _)| id)
        .collect();
    let perf = score(load_rows(&state, &channels).await?);
    let prefix = q.q.as_deref().map(|s| s.trim().trim_start_matches('#').to_lowercase()).filter(|s| !s.is_empty());
    let mut tags = tag_stats(&perf, prefix.as_deref());
    tags.truncate(q.limit.unwrap_or(20).clamp(1, 100));
    let sample_size = perf.iter().filter(|p| p.score.is_some()).count();
    let note = if sample_size < MIN_FOR_MIXED {
        "Noch wenige auswertbare Posts – die Werte sind nur ein erster Anhaltspunkt.".into()
    } else {
        format!("Aus {} veröffentlichten Posts der letzten 12 Monate; 1,0 entspricht einem typischen Post des Kanals.", perf.len())
    };
    Ok(Json(Tags { sample_size, note, tags }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashtag_extraction() {
        let tags = extract_hashtags("Neu: #Fanout und #fanout, C# ist kein Tag, #1 auch nicht, #Über_uns! ##doppelt");
        let keys: Vec<&str> = tags.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["fanout", "über_uns"]);
    }

    fn row(channel: Uuid, hour_utc: u32, views: i64, age: f64, text: &str) -> PerfRow {
        PerfRow {
            target_id: Uuid::new_v4(),
            channel_id: channel,
            platform: "youtube".into(),
            published_at: format!("2026-06-03T{hour_utc:02}:00:00Z").parse().unwrap(),
            text: text.into(),
            views: Some(views),
            likes: Some(views / 10),
            comments: Some(0),
            shares: Some(0),
            age_hours: Some(age),
        }
    }

    #[test]
    fn thin_data_falls_back_to_defaults() {
        let c = Uuid::new_v4();
        let perf = score(vec![row(c, 16, 100, 100.0, ""), row(c, 16, 100, 10.0, "")]);
        assert_eq!(perf.iter().filter(|p| p.score.is_some()).count(), 1);
        let (source, _, recs) = recommend("youtube", &perf);
        assert_eq!(source, "defaults");
        assert_eq!(recs.len(), 5);
        assert!(recs.iter().all(|r| r.source == "default"));
    }

    #[test]
    fn strong_hour_wins_with_own_data() {
        let c = Uuid::new_v4();
        let mut rows = vec![];
        for _ in 0..8 {
            rows.push(row(c, 16, 1000, 168.0, "#gut")); // Wednesday 18:00 Berlin (summer time)
            rows.push(row(c, 6, 100, 168.0, "#schwach"));
        }
        let perf = score(rows);
        let (source, buckets, recs) = recommend("youtube", &perf);
        assert_eq!(source, "own_data");
        assert_eq!(buckets.len(), 2);
        assert_eq!((recs[0].weekday, recs[0].hour, recs[0].source), (3, 18, "own_data"));
        assert_eq!(recs[0].confidence, "high");
        let tags = tag_stats(&perf, None);
        assert_eq!(tags[0].tag, "#gut");
        assert!(tags[0].score.unwrap() > tags[1].score.unwrap());
        assert_eq!(tag_stats(&perf, Some("sch")).len(), 1);
    }
}
