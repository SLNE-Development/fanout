//! Trend radar (YouTube charts, keyword watchlists, the own channels' hashtags) and the ideas list.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{UserRef, trimmed};
use crate::auth::CurrentUser;
use crate::engage::quota;
use crate::engage::trends::{DEFAULT_REGION, MANUAL_SYNC_EVERY_MINUTES, SEARCH_KEYWORDS_PER_DAY};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

// ---------- watchlists ----------

#[derive(Serialize, sqlx::FromRow)]
pub struct Watchlist {
    id: Uuid,
    name: String,
    keywords: Vec<String>,
    region_code: String,
    category_id: Option<String>,
    created_at: DateTime<Utc>,
    last_search_at: Option<DateTime<Utc>>,
}

const WATCHLIST_COLUMNS: &str = "id, name, keywords, region_code, category_id, created_at, last_search_at";

#[derive(Deserialize)]
pub struct WatchlistInput {
    name: Option<String>,
    keywords: Option<Vec<String>>,
    region_code: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    category_id: Option<Option<String>>,
}

fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

fn keywords(list: &[String]) -> AppResult<Vec<String>> {
    let mut out: Vec<String> = list.iter().map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()).collect();
    out.sort_by_key(|k| k.to_lowercase());
    out.dedup_by_key(|k| k.to_lowercase());
    // Each keyword costs 101 quota units per daily search.
    if out.len() > SEARCH_KEYWORDS_PER_DAY {
        return Err(AppError::Validation(format!("Höchstens {SEARCH_KEYWORDS_PER_DAY} Suchbegriffe pro Merkliste")));
    }
    if out.iter().any(|k| k.chars().count() > 80) {
        return Err(AppError::Validation("Ein Suchbegriff darf höchstens 80 Zeichen haben".into()));
    }
    Ok(out)
}

fn region(code: &str) -> AppResult<String> {
    let c = code.trim().to_uppercase();
    if c.len() == 2 && c.chars().all(|ch| ch.is_ascii_uppercase()) {
        Ok(c)
    } else {
        Err(AppError::Validation("Die Region ist ein Ländercode aus zwei Buchstaben, z. B. DE".into()))
    }
}

fn category(c: Option<String>) -> AppResult<Option<String>> {
    match c.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()) {
        Some(c) if c.len() <= 4 && c.chars().all(|ch| ch.is_ascii_digit()) => Ok(Some(c)),
        Some(_) => Err(AppError::Validation("Die Kategorie ist eine YouTube-Kategorie-ID, z. B. 20".into())),
        None => Ok(None),
    }
}

pub async fn list_watchlists(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Watchlist>>> {
    user.grants.require_anywhere("trend.view")?;
    Ok(Json(
        sqlx::query_as(sqlx::AssertSqlSafe(format!("select {WATCHLIST_COLUMNS} from trend_watchlists order by name"))).fetch_all(&state.db).await?,
    ))
}

pub async fn create_watchlist(State(state): State<AppState>, user: CurrentUser, Json(input): Json<WatchlistInput>) -> AppResult<(StatusCode, Json<Watchlist>)> {
    user.grants.require_anywhere("trend.manage")?;
    let name = trimmed(input.name.as_deref().unwrap_or(""), "Name", 100)?;
    let kw = keywords(&input.keywords.unwrap_or_default())?;
    let region = region(input.region_code.as_deref().unwrap_or(DEFAULT_REGION))?;
    let cat = category(input.category_id.flatten())?;
    let w: Watchlist = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "insert into trend_watchlists (name, keywords, region_code, category_id, created_by) values ($1, $2, $3, $4, $5) returning {WATCHLIST_COLUMNS}"
    )))
    .bind(name)
    .bind(kw)
    .bind(region)
    .bind(cat)
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(w)))
}

pub async fn update_watchlist(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<WatchlistInput>,
) -> AppResult<Json<Watchlist>> {
    user.grants.require_anywhere("trend.manage")?;
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 100)).transpose()?;
    let kw = input.keywords.as_deref().map(keywords).transpose()?;
    let region = input.region_code.as_deref().map(region).transpose()?;
    let cat = input.category_id.map(category).transpose()?;
    let w: Option<Watchlist> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "update trend_watchlists set name = coalesce($2, name), keywords = coalesce($3, keywords), region_code = coalesce($4, region_code),
                category_id = case when $5 then $6 else category_id end
         where id = $1 returning {WATCHLIST_COLUMNS}"
    )))
    .bind(id)
    .bind(name)
    .bind(kw)
    .bind(region)
    .bind(cat.is_some())
    .bind(cat.flatten())
    .fetch_optional(&state.db)
    .await?;
    w.map(Json).ok_or(AppError::NotFound)
}

pub async fn delete_watchlist(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.grants.require_anywhere("trend.manage")?;
    let r = sqlx::query("delete from trend_watchlists where id = $1").bind(id).execute(&state.db).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    sqlx::query("delete from trend_terms where scope like 'search:' || $1::text || ':%'").bind(id).execute(&state.db).await?;
    sqlx::query("delete from trend_videos where scope like 'search:' || $1::text || ':%'").bind(id).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Queues a trend sync right away (charts; keyword searches only where the daily search is due).
pub async fn sync(State(state): State<AppState>, user: CurrentUser) -> AppResult<StatusCode> {
    user.grants.require_anywhere("trend.manage")?;
    if !quota::throttle(&state, "trend_manual_sync", None, Duration::minutes(MANUAL_SYNC_EVERY_MINUTES)).await? {
        return Err(AppError::Conflict("Die Trends wurden gerade erst aktualisiert – das geht höchstens einmal pro Stunde".into()));
    }
    // The recurring job is moved forward instead of adding a second chain.
    sqlx::query("update jobs set run_at = now() where kind = 'trend_sync' and status = 'queued' and run_at > now()").execute(&state.db).await?;
    Ok(StatusCode::ACCEPTED)
}

// ---------- trends ----------

#[derive(Serialize)]
pub struct Scope {
    scope: String,
    kind: &'static str,
    region: Option<String>,
    category_id: Option<String>,
    watchlist_id: Option<Uuid>,
    keyword: Option<String>,
    last_run_at: DateTime<Utc>,
}

fn describe(scope: String, last_run_at: DateTime<Utc>) -> Scope {
    let parts: Vec<&str> = scope.splitn(3, ':').collect();
    match parts.as_slice() {
        ["chart", region, cat] => Scope {
            kind: "chart",
            region: Some((*region).to_owned()),
            category_id: (*cat != "0").then(|| (*cat).to_owned()),
            watchlist_id: None,
            keyword: None,
            last_run_at,
            scope,
        },
        ["search", id, keyword] => Scope {
            kind: "search",
            region: None,
            category_id: None,
            watchlist_id: id.parse().ok(),
            keyword: Some((*keyword).to_owned()),
            last_run_at,
            scope,
        },
        _ => Scope { kind: "other", region: None, category_id: None, watchlist_id: None, keyword: None, last_run_at, scope },
    }
}

#[derive(Serialize)]
pub struct RisingTerm {
    term: String,
    scope: String,
    videos: i32,
    /// Views per hour of the videos using the term, in the latest run.
    velocity: f64,
    /// Average of the runs in the 7 days before (null = not seen before).
    previous_velocity: Option<f64>,
    growth: Option<f64>,
    is_new: bool,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TrendVideoOut {
    scope: String,
    video_id: String,
    title: String,
    channel_title: String,
    tags: Vec<String>,
    views: i64,
    published_at: Option<DateTime<Utc>>,
    rank: i32,
    #[sqlx(skip)]
    views_per_hour: f64,
    #[sqlx(skip)]
    url: String,
}

#[derive(Serialize)]
pub struct OwnHashtag {
    tag: String,
    posts: usize,
    views_last_7d: i64,
    views_previous_7d: i64,
    growth: Option<f64>,
}

#[derive(Serialize)]
pub struct Trends {
    scopes: Vec<Scope>,
    rising: Vec<RisingTerm>,
    top_videos: Vec<TrendVideoOut>,
    own_hashtags: Vec<OwnHashtag>,
}

#[derive(Deserialize)]
pub struct TrendQuery {
    scope: Option<String>,
    watchlist_id: Option<Uuid>,
}

pub async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<TrendQuery>) -> AppResult<Json<Trends>> {
    user.grants.require_anywhere("trend.view")?;
    let pattern = match (&q.scope, q.watchlist_id) {
        (Some(s), _) => s.replace(['%', '_'], ""),
        (None, Some(id)) => format!("search:{id}:%"),
        (None, None) => "%".into(),
    };
    let scopes: Vec<(String, DateTime<Utc>)> =
        sqlx::query_as("select scope, max(run_at) from trend_terms where scope like $1 group by scope order by scope").bind(&pattern).fetch_all(&state.db).await?;

    let rows: Vec<(String, String, i32, f64, Option<f64>, bool)> = sqlx::query_as(
        "with latest as (select scope, max(run_at) as run_at from trend_terms where scope like $1 group by scope),
              cur as (select t.scope, t.term, t.videos, t.velocity from trend_terms t join latest l on l.scope = t.scope and l.run_at = t.run_at),
              prev as (select t.scope, t.term, avg(t.velocity) as velocity from trend_terms t join latest l on l.scope = t.scope
                       where t.run_at < l.run_at and t.run_at >= l.run_at - interval '7 days' group by t.scope, t.term),
              history as (select distinct t.scope from trend_terms t join latest l on l.scope = t.scope
                          where t.run_at < l.run_at and t.run_at >= l.run_at - interval '7 days')
         select cur.scope, cur.term, cur.videos, cur.velocity, prev.velocity, history.scope is not null
         from cur left join prev on prev.scope = cur.scope and prev.term = cur.term left join history on history.scope = cur.scope",
    )
    .bind(&pattern)
    .fetch_all(&state.db)
    .await?;
    let mut rising: Vec<(f64, RisingTerm)> = rows
        .into_iter()
        .filter_map(|(scope, term, videos, velocity, prev, has_history)| {
            let growth = prev.filter(|p| *p > 0.0).map(|p| velocity / p);
            let is_new = prev.is_none() && has_history;
            // Rising: clearly faster than the week before, new since then, or (without history) used by several videos.
            let keep = growth.is_some_and(|g| g >= 1.2) || is_new || (!has_history && videos >= 2);
            let score = velocity * growth.unwrap_or(if is_new { 2.0 } else { 1.0 }).min(10.0) * f64::from(videos).sqrt();
            keep.then_some((score, RisingTerm { term, scope, videos, velocity, previous_velocity: prev, growth, is_new }))
        })
        .collect();
    rising.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut top_videos: Vec<TrendVideoOut> = sqlx::query_as(
        "with latest as (select scope, max(run_at) as run_at from trend_videos where scope like $1 group by scope)
         select v.scope, v.video_id, v.title, v.channel_title, v.tags, v.views, v.published_at, v.rank
         from trend_videos v join latest l on l.scope = v.scope and l.run_at = v.run_at order by v.scope, v.rank limit 200",
    )
    .bind(&pattern)
    .fetch_all(&state.db)
    .await?;
    let now = Utc::now();
    for v in &mut top_videos {
        let hours = v.published_at.map_or(168.0, |p| ((now - p).num_minutes() as f64 / 60.0).max(1.0));
        v.views_per_hour = v.views.max(0) as f64 / hours;
        v.url = format!("https://www.youtube.com/watch?v={}", v.video_id);
    }

    Ok(Json(Trends {
        scopes: scopes.into_iter().map(|(s, at)| describe(s, at)).collect(),
        rising: rising.into_iter().take(50).map(|(_, r)| r).collect(),
        top_videos,
        own_hashtags: own_hashtags(&state, &user).await?,
    }))
}

/// Hashtags (and YouTube tags) of the own published posts, ranked by the views their posts gained in the
/// last 7 days compared with the 7 days before (from the Hub's metric snapshots).
async fn own_hashtags(state: &AppState, user: &CurrentUser) -> AppResult<Vec<OwnHashtag>> {
    let channels: Vec<Uuid> = sqlx::query_as::<_, (Uuid,)>("select id from channels")
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .map(|(id,)| id)
        .filter(|id| user.grants.has_on("analytics.view", *id))
        .collect();
    let rows: Vec<(String, Value, i64, i64, i64)> = sqlx::query_as(
        "select p.description, t.options,
                coalesce((select views from metric_snapshots m where m.target_id = t.id order by at desc limit 1), 0),
                coalesce((select views from metric_snapshots m where m.target_id = t.id and at < now() - interval '7 days' order by at desc limit 1), 0),
                coalesce((select views from metric_snapshots m where m.target_id = t.id and at < now() - interval '14 days' order by at desc limit 1), 0)
         from post_targets t join posts p on p.id = t.post_id
         where t.status = 'published' and t.channel_id = any($1) and t.published_at > now() - interval '90 days'",
    )
    .bind(&channels)
    .fetch_all(&state.db)
    .await?;
    let mut tags: HashMap<String, (usize, i64, i64)> = HashMap::new();
    for (description, options, now, week, two) in rows {
        let text = options["description"].as_str().unwrap_or(&description).to_owned();
        let mut found: Vec<String> = hashtags(&text);
        found.extend(options["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|t| format!("#{}", t.trim().to_lowercase().replace(' ', ""))));
        found.sort();
        found.dedup();
        for tag in found {
            let e = tags.entry(tag).or_default();
            e.0 += 1;
            e.1 += (now - week).max(0);
            e.2 += (week - two).max(0);
        }
    }
    let mut out: Vec<OwnHashtag> = tags
        .into_iter()
        .map(|(tag, (posts, recent, previous))| OwnHashtag {
            tag,
            posts,
            views_last_7d: recent,
            views_previous_7d: previous,
            growth: (previous > 0).then(|| recent as f64 / previous as f64),
        })
        .collect();
    out.sort_by(|a, b| b.views_last_7d.cmp(&a.views_last_7d).then_with(|| a.tag.cmp(&b.tag)));
    out.truncate(50);
    Ok(out)
}

/// `#tags` in a text, lower-case.
pub fn hashtags(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|w| w.strip_prefix('#'))
        .map(|t| t.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>().to_lowercase())
        .filter(|t| t.chars().count() >= 2)
        .map(|t| format!("#{t}"))
        .collect()
}

// ---------- ideas ----------

#[derive(Serialize)]
pub struct Idea {
    id: Uuid,
    title: String,
    note: String,
    source_link: Option<String>,
    created_by: Option<UserRef>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

type IdeaRow = (Uuid, String, String, Option<String>, Option<Uuid>, Option<String>, Option<String>, DateTime<Utc>, DateTime<Utc>);

const IDEA_SELECT: &str = "select i.id, i.title, i.note, i.source_link, u.id, u.name, u.email, i.created_at, i.updated_at
 from ideas i left join users u on u.id = i.created_by";

fn idea((id, title, note, source_link, uid, name, email, created_at, updated_at): IdeaRow) -> Idea {
    Idea {
        id,
        title,
        note,
        source_link,
        created_by: uid.map(|id| UserRef { id, name: name.unwrap_or_default(), email: email.unwrap_or_default() }),
        created_at,
        updated_at,
    }
}

#[derive(Deserialize)]
pub struct IdeaInput {
    title: Option<String>,
    note: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    source_link: Option<Option<String>>,
}

fn link(l: Option<String>) -> AppResult<Option<String>> {
    match l.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()) {
        Some(l) if l.chars().count() <= 2000 && url::Url::parse(&l).is_ok_and(|u| u.scheme() == "https" || u.scheme() == "http") => Ok(Some(l)),
        Some(_) => Err(AppError::Validation("Der Link muss eine gültige http(s)-Adresse sein".into())),
        None => Ok(None),
    }
}

#[derive(Deserialize)]
pub struct IdeaQuery {
    q: Option<String>,
}

pub async fn list_ideas(State(state): State<AppState>, user: CurrentUser, Query(q): Query<IdeaQuery>) -> AppResult<Json<Vec<Idea>>> {
    user.grants.require_anywhere("post.view")?;
    let rows: Vec<IdeaRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{IDEA_SELECT} where ($1::text is null or i.title ilike '%' || $1 || '%' or i.note ilike '%' || $1 || '%')
         order by i.created_at desc limit 500"
    )))
    .bind(q.q.filter(|s| !s.trim().is_empty()).map(|s| s.replace(['%', '_'], "")))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows.into_iter().map(idea).collect()))
}

async fn load_idea(state: &AppState, id: Uuid) -> AppResult<Idea> {
    let row: Option<IdeaRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{IDEA_SELECT} where i.id = $1"))).bind(id).fetch_optional(&state.db).await?;
    row.map(idea).ok_or(AppError::NotFound)
}

pub async fn create_idea(State(state): State<AppState>, user: CurrentUser, Json(input): Json<IdeaInput>) -> AppResult<(StatusCode, Json<Idea>)> {
    user.grants.require_anywhere("post.create")?;
    let title = trimmed(input.title.as_deref().unwrap_or(""), "Titel", 200)?;
    let note = input.note.unwrap_or_default();
    if note.chars().count() > 5000 {
        return Err(AppError::Validation("Die Notiz darf höchstens 5.000 Zeichen haben".into()));
    }
    let (id,): (Uuid,) = sqlx::query_as("insert into ideas (title, note, source_link, created_by) values ($1, $2, $3, $4) returning id")
        .bind(title)
        .bind(note.trim())
        .bind(link(input.source_link.flatten())?)
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(load_idea(&state, id).await?)))
}

fn may_edit(user: &CurrentUser, idea: &Idea) -> AppResult<()> {
    let own = idea.created_by.as_ref().is_some_and(|u| u.id == user.id) && user.grants.has_anywhere("post.create");
    if own || user.grants.has("post.edit.any") { Ok(()) } else { Err(AppError::Forbidden) }
}

pub async fn update_idea(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<IdeaInput>) -> AppResult<Json<Idea>> {
    let current = load_idea(&state, id).await?;
    may_edit(&user, &current)?;
    let title = input.title.as_deref().map(|t| trimmed(t, "Titel", 200)).transpose()?;
    if input.note.as_ref().is_some_and(|n| n.chars().count() > 5000) {
        return Err(AppError::Validation("Die Notiz darf höchstens 5.000 Zeichen haben".into()));
    }
    let source = input.source_link.map(link).transpose()?;
    sqlx::query(
        "update ideas set title = coalesce($2, title), note = coalesce($3, note),
                source_link = case when $4 then $5 else source_link end, updated_at = now() where id = $1",
    )
    .bind(id)
    .bind(title)
    .bind(input.note.map(|n| n.trim().to_owned()))
    .bind(source.is_some())
    .bind(source.flatten())
    .execute(&state.db)
    .await?;
    Ok(Json(load_idea(&state, id).await?))
}

pub async fn delete_idea(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let current = load_idea(&state, id).await?;
    may_edit(&user, &current)?;
    sqlx::query("delete from ideas where id = $1").bind(id).execute(&state.db).await?;
    crate::audit::record(&state.db, Some(user.id), "idea.delete", Some(current.title), json!({ "idea_id": id })).await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_hashtags() {
        assert_eq!(hashtags("Neu! #Winter, #drop2026 und #x #ä_b"), vec!["#winter", "#drop2026", "#ä_b"]);
    }
}
