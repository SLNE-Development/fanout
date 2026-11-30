//! Series and recurring formats: a cadence (weekly on weekdays, or every N days) in Berlin local time, channels,
//! a template, a checklist. `GET /series/{id}/slots` lists the expected slots and which post fills each.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Datelike, Days, Duration, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{ChannelRef, trimmed};
use crate::auth::CurrentUser;
use crate::berlin;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

// ---------- cadence ----------

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cadence {
    /// On the given ISO weekdays (1 = Monday … 7 = Sunday), every `every_weeks` weeks counted from `start`.
    Weekly {
        weekdays: Vec<u32>,
        time: String,
        #[serde(default = "one")]
        every_weeks: u32,
        #[serde(default)]
        start: Option<NaiveDate>,
    },
    /// Every `every_days` days from `start`.
    Interval { every_days: u32, start: NaiveDate, time: String },
}

fn one() -> u32 {
    1
}

fn parse_time(s: &str) -> AppResult<NaiveTime> {
    NaiveTime::parse_from_str(s, "%H:%M").map_err(|_| AppError::Validation("Uhrzeit im Format HH:MM angeben".into()))
}

impl Cadence {
    pub fn parse(value: &Value) -> AppResult<Cadence> {
        let c: Cadence = serde_json::from_value(value.clone())
            .map_err(|_| AppError::Validation("Ungültiger Rhythmus (weekly mit weekdays/time oder interval mit every_days/start/time)".into()))?;
        match &c {
            Cadence::Weekly { weekdays, time, every_weeks, start } => {
                parse_time(time)?;
                if weekdays.is_empty() || weekdays.iter().any(|d| !(1..=7).contains(d)) {
                    return Err(AppError::Validation("Wähle mindestens einen Wochentag (1 = Montag … 7 = Sonntag)".into()));
                }
                if !(1..=52).contains(every_weeks) {
                    return Err(AppError::Validation("Alle 1 bis 52 Wochen".into()));
                }
                if *every_weeks > 1 && start.is_none() {
                    return Err(AppError::Validation("Für einen mehrwöchigen Rhythmus braucht es ein Startdatum".into()));
                }
            }
            Cadence::Interval { every_days, time, .. } => {
                parse_time(time)?;
                if !(1..=365).contains(every_days) {
                    return Err(AppError::Validation("Alle 1 bis 365 Tage".into()));
                }
            }
        }
        Ok(c)
    }

    fn time(&self) -> NaiveTime {
        match self {
            Cadence::Weekly { time, .. } | Cadence::Interval { time, .. } => parse_time(time).unwrap_or(NaiveTime::MIN),
        }
    }

    fn on(&self, day: NaiveDate) -> bool {
        match self {
            Cadence::Weekly { weekdays, every_weeks, start, .. } => {
                if !weekdays.contains(&berlin::weekday_number(day.weekday())) {
                    return false;
                }
                if let Some(s) = start {
                    if day < *s {
                        return false;
                    }
                    let monday = |d: NaiveDate| d - Duration::days(i64::from(d.weekday().num_days_from_monday()));
                    let weeks = (monday(day) - monday(*s)).num_days() / 7;
                    return weeks % i64::from(*every_weeks) == 0;
                }
                true
            }
            Cadence::Interval { every_days, start, .. } => day >= *start && (day - *start).num_days() % i64::from(*every_days) == 0,
        }
    }

    /// Slot instants on the local days `from..=to`.
    pub fn slots(&self, from: NaiveDate, to: NaiveDate) -> Vec<DateTime<Utc>> {
        let time = self.time();
        from.iter_days().take_while(|d| *d <= to).filter(|d| self.on(*d)).map(|d| berlin::from_local(d.and_time(time))).take(2000).collect()
    }
}

// ---------- series CRUD ----------

#[derive(Serialize)]
pub struct Series {
    id: Uuid,
    name: String,
    description: String,
    channels: Vec<ChannelRef>,
    cadence: Value,
    template_id: Option<Uuid>,
    checklist: Value,
    color: Option<String>,
    active: bool,
    post_count: i64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    description: String,
    cadence: Value,
    template_id: Option<Uuid>,
    checklist: Value,
    color: Option<String>,
    active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const SELECT: &str = "select s.id, s.name, s.description, s.cadence, s.template_id, s.checklist, s.color, s.active,
        s.created_at, s.updated_at from series s";

/// SQL condition "the caller may see post `p`" (the rule of `posts::can_view`); `all` and `channels` name the
/// placeholders bound to [`post_visibility`]'s values.
fn visible_post(all: &str, channels: &str) -> String {
    format!("({all} or exists (select 1 from post_targets vt where vt.post_id = p.id and vt.channel_id = any({channels})))")
}

/// `post.view` globally, and the channels with `post.view`: a post is visible when the first is true or one of
/// its targets is on such a channel (the rule of `posts::can_view`).
pub(crate) async fn post_visibility(state: &AppState, user: &CurrentUser) -> AppResult<(bool, Vec<Uuid>)> {
    let channels = sqlx::query_as::<_, (Uuid,)>("select id from channels")
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .map(|(id,)| id)
        .filter(|id| user.grants.has_on("post.view", *id))
        .collect();
    Ok((user.grants.has("post.view"), channels))
}

/// Whether the caller may see the series (needed to assign posts to it).
pub(crate) async fn can_see(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<bool> {
    match load(state, user, id).await {
        Ok(_) => Ok(true),
        Err(AppError::NotFound | AppError::Forbidden) => Ok(false),
        Err(e) => Err(e),
    }
}

async fn assemble(state: &AppState, user: &CurrentUser, rows: Vec<Row>) -> AppResult<Vec<Series>> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    // Only posts the caller may see are counted.
    let (all, channels) = post_visibility(state, user).await?;
    let counts: HashMap<Uuid, i64> = sqlx::query_as::<_, (Uuid, i64)>(sqlx::AssertSqlSafe(format!(
        "select p.series_id, count(*) from posts p
         where p.series_id = any($1) and {}
         group by p.series_id",
        visible_post("$2", "$3")
    )))
    .bind(&ids)
    .bind(all)
    .bind(&channels)
    .fetch_all(&state.db)
    .await?
    .into_iter()
    .collect();
    let links: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "select sc.series_id, c.id, c.platform, c.display_name from series_channels sc join channels c on c.id = sc.channel_id
         where sc.series_id = any($1) order by c.platform, c.display_name",
    )
    .bind(&ids)
    .fetch_all(&state.db)
    .await?;
    let mut by_series: HashMap<Uuid, Vec<ChannelRef>> = HashMap::new();
    for (s, id, platform, display_name) in links {
        by_series.entry(s).or_default().push(ChannelRef { id, platform, display_name });
    }
    Ok(rows
        .into_iter()
        .map(|r| Series {
            channels: by_series.remove(&r.id).unwrap_or_default(),
            id: r.id,
            name: r.name,
            description: r.description,
            cadence: r.cadence,
            template_id: r.template_id,
            checklist: r.checklist,
            color: r.color,
            active: r.active,
            post_count: counts.get(&r.id).copied().unwrap_or(0),
            created_at: r.created_at,
            updated_at: r.updated_at,
        })
        .collect())
}

/// Series without channels are visible to everyone with `post.view` somewhere; others need it on one channel.
fn visible(user: &CurrentUser, s: &Series) -> bool {
    user.grants.has("post.view") || s.channels.is_empty() || s.channels.iter().any(|c| user.grants.has_on("post.view", c.id))
}

async fn load(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<Series> {
    user.grants.require_anywhere("post.view")?;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} where s.id = $1"))).bind(id).fetch_all(&state.db).await?;
    let s = assemble(state, user, rows).await?.into_iter().next().ok_or(AppError::NotFound)?;
    if visible(user, &s) { Ok(s) } else { Err(AppError::NotFound) }
}

/// `planning.manage` on every channel (anywhere when there are none).
fn require_manage(user: &CurrentUser, channels: &[Uuid]) -> AppResult<()> {
    if channels.is_empty() {
        user.grants.require_anywhere("planning.manage")
    } else {
        channels.iter().try_for_each(|c| user.grants.require_on("planning.manage", *c))
    }
}

#[derive(Deserialize)]
pub struct ListQuery {
    active: Option<bool>,
}

pub async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<Series>>> {
    user.grants.require_anywhere("post.view")?;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} where ($1::boolean is null or s.active = $1) order by s.name")))
        .bind(q.active)
        .fetch_all(&state.db)
        .await?;
    Ok(Json(assemble(&state, &user, rows).await?.into_iter().filter(|s| visible(&user, s)).collect()))
}

pub async fn get(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Series>> {
    Ok(Json(load(&state, &user, id).await?))
}

#[derive(Deserialize)]
pub struct Input {
    name: Option<String>,
    description: Option<String>,
    channel_ids: Option<Vec<Uuid>>,
    cadence: Option<Value>,
    #[serde(default, deserialize_with = "double_option")]
    template_id: Option<Option<Uuid>>,
    checklist: Option<Value>,
    #[serde(default, deserialize_with = "double_option")]
    color: Option<Option<String>>,
    active: Option<bool>,
}

fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// Accepts `["Thumbnail", …]` or `[{ "label": "Thumbnail" }, …]`, stores the object form.
fn checklist(value: &Value) -> AppResult<Value> {
    let bad = || AppError::Validation("Die Checkliste muss eine Liste von Punkten sein (höchstens 50, je bis 200 Zeichen)".into());
    let items = value.as_array().ok_or_else(bad)?;
    if items.len() > 50 {
        return Err(bad());
    }
    let mut out = Vec::new();
    for item in items {
        let label = item.as_str().or_else(|| item["label"].as_str()).ok_or_else(bad)?.trim();
        if label.is_empty() || label.chars().count() > 200 {
            return Err(bad());
        }
        out.push(json!({ "label": label }));
    }
    Ok(Value::Array(out))
}

fn color(value: &str) -> AppResult<String> {
    let v = value.trim();
    if v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(v.to_ascii_lowercase())
    } else {
        Err(AppError::Validation("Farbe im Format #rrggbb angeben".into()))
    }
}

async fn check_template(state: &AppState, id: Option<Uuid>) -> AppResult<()> {
    if let Some(t) = id {
        let row: Option<(Uuid,)> = sqlx::query_as("select id from templates where id = $1").bind(t).fetch_optional(&state.db).await?;
        if row.is_none() {
            return Err(AppError::Validation("Diese Vorlage gibt es nicht".into()));
        }
    }
    Ok(())
}

async fn write_channels(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: Uuid, channels: &[Uuid]) -> AppResult<()> {
    sqlx::query("delete from series_channels where series_id = $1").bind(id).execute(&mut **tx).await?;
    sqlx::query("insert into series_channels (series_id, channel_id) select $1, c from unnest($2::uuid[]) as c on conflict do nothing")
        .bind(id)
        .bind(channels)
        .execute(&mut **tx)
        .await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => AppError::Validation("Ein ausgewählter Kanal existiert nicht".into()),
            other => other,
        })?;
    Ok(())
}

pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(input): Json<Input>) -> AppResult<(StatusCode, Json<Series>)> {
    let channels = input.channel_ids.clone().unwrap_or_default();
    require_manage(&user, &channels)?;
    let name = trimmed(input.name.as_deref().unwrap_or(""), "Name", 120)?;
    let description = input.description.unwrap_or_default();
    if description.chars().count() > 2000 {
        return Err(AppError::Validation("Die Beschreibung ist zu lang (maximal 2.000 Zeichen)".into()));
    }
    let cadence = input.cadence.ok_or_else(|| AppError::Validation("Rhythmus fehlt".into()))?;
    Cadence::parse(&cadence)?;
    let template_id = input.template_id.flatten();
    check_template(&state, template_id).await?;
    let checklist = checklist(&input.checklist.unwrap_or_else(|| json!([])))?;
    let color = input.color.flatten().map(|c| color(&c)).transpose()?;

    let mut tx = state.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into series (name, description, cadence, template_id, checklist, color, active, created_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8) returning id",
    )
    .bind(&name)
    .bind(&description)
    .bind(&cadence)
    .bind(template_id)
    .bind(&checklist)
    .bind(&color)
    .bind(input.active.unwrap_or(true))
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;
    write_channels(&mut tx, id, &channels).await?;
    tx.commit().await?;
    crate::audit::record(&state.db, Some(user.id), "series.create", Some(name), json!({ "series_id": id })).await;
    Ok((StatusCode::CREATED, Json(load(&state, &user, id).await?)))
}

pub async fn update(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<Input>) -> AppResult<Json<Series>> {
    let existing = load(&state, &user, id).await?;
    let mut channels: Vec<Uuid> = existing.channels.iter().map(|c| c.id).collect();
    require_manage(&user, &channels)?;
    if let Some(new) = &input.channel_ids {
        require_manage(&user, new)?;
        channels = new.clone();
    }
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 120)).transpose()?;
    if input.description.as_ref().is_some_and(|d| d.chars().count() > 2000) {
        return Err(AppError::Validation("Die Beschreibung ist zu lang (maximal 2.000 Zeichen)".into()));
    }
    if let Some(c) = &input.cadence {
        Cadence::parse(c)?;
    }
    check_template(&state, input.template_id.flatten()).await?;
    let checklist = input.checklist.as_ref().map(checklist).transpose()?;
    let color = input.color.as_ref().map(|c| c.as_deref().map(color).transpose()).transpose()?;

    let mut tx = state.db.begin().await?;
    sqlx::query(
        "update series set name = coalesce($2, name), description = coalesce($3, description), cadence = coalesce($4, cadence),
                template_id = case when $5 then $6 else template_id end, checklist = coalesce($7, checklist),
                color = case when $8 then $9 else color end, active = coalesce($10, active), updated_at = now()
         where id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(input.description)
    .bind(input.cadence)
    .bind(input.template_id.is_some())
    .bind(input.template_id.flatten())
    .bind(checklist)
    .bind(color.is_some())
    .bind(color.flatten())
    .bind(input.active)
    .execute(&mut *tx)
    .await?;
    if input.channel_ids.is_some() {
        write_channels(&mut tx, id, &channels).await?;
    }
    tx.commit().await?;
    Ok(Json(load(&state, &user, id).await?))
}

/// Posts keep existing; they just lose their series reference.
pub async fn delete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let existing = load(&state, &user, id).await?;
    require_manage(&user, &existing.channels.iter().map(|c| c.id).collect::<Vec<_>>())?;
    sqlx::query("delete from series where id = $1").bind(id).execute(&state.db).await?;
    crate::audit::record(&state.db, Some(user.id), "series.delete", Some(existing.name), json!({ "series_id": id })).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- slots ----------

#[derive(Deserialize)]
pub struct SlotQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

#[derive(Serialize, Clone, Debug, sqlx::FromRow)]
pub struct SlotPost {
    id: Uuid,
    title: String,
    status: String,
    episode: Option<i32>,
    /// Published, else scheduled time.
    at: Option<DateTime<Utc>>,
}

#[derive(Serialize, Debug)]
pub struct Slot {
    at: DateTime<Utc>,
    /// Local date in Berlin.
    date: NaiveDate,
    /// `filled`, `missing` (past, nothing posted) or `open` (future, nothing planned yet).
    status: &'static str,
    post: Option<SlotPost>,
}

#[derive(Serialize)]
pub struct Slots {
    series_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
    slots: Vec<Slot>,
    /// Posts of the series in the range (or without a date) that fill no slot.
    unassigned: Vec<SlotPost>,
}

const MAX_TOLERANCE_HOURS: i64 = 72;

/// Assigns each post to the nearest free slot within that slot's tolerance (half the distance to its
/// neighbours, at most 3 days). Returns the slots and the posts that did not fit.
pub fn match_slots(slots: &[DateTime<Utc>], posts: Vec<SlotPost>, now: DateTime<Utc>) -> (Vec<Slot>, Vec<SlotPost>) {
    let cap = Duration::hours(MAX_TOLERANCE_HOURS);
    let tolerance: Vec<Duration> = (0..slots.len())
        .map(|i| {
            let prev = i.checked_sub(1).map(|p| (slots[i] - slots[p]) / 2).unwrap_or(cap);
            let next = slots.get(i + 1).map(|n| (*n - slots[i]) / 2).unwrap_or(cap);
            prev.min(next).min(cap)
        })
        .collect();
    let mut filled: Vec<Option<SlotPost>> = vec![None; slots.len()];
    let mut rest = Vec::new();
    let mut posts = posts;
    posts.sort_by_key(|p| p.at);
    for p in posts {
        let Some(at) = p.at else {
            rest.push(p);
            continue;
        };
        let best = (0..slots.len())
            .filter(|i| filled[*i].is_none() && (at - slots[*i]).abs() <= tolerance[*i])
            .min_by_key(|i| (at - slots[*i]).abs());
        match best {
            Some(i) => filled[i] = Some(p),
            None => rest.push(p),
        }
    }
    let out = slots
        .iter()
        .zip(filled)
        .map(|(at, post)| Slot {
            at: *at,
            date: berlin::to_local(*at).date(),
            status: if post.is_some() {
                "filled"
            } else if *at < now {
                "missing"
            } else {
                "open"
            },
            post,
        })
        .collect();
    (out, rest)
}

pub async fn slots(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Query(q): Query<SlotQuery>) -> AppResult<Json<Slots>> {
    let series = load(&state, &user, id).await?;
    let today = berlin::today();
    let from = q.from.unwrap_or(today - Days::new(28));
    let to = q.to.unwrap_or(today + Days::new(28));
    if from > to || (to - from).num_days() > 400 || from.year() < 2000 || to.year() > 2100 {
        return Err(AppError::Validation("Ungültiger Zeitraum (höchstens 400 Tage)".into()));
    }
    let cadence = Cadence::parse(&series.cadence)?;
    let slot_times = cadence.slots(from, to);
    let start = berlin::from_local(from.and_time(NaiveTime::MIN));
    let end = berlin::from_local((to + Days::new(1)).and_time(NaiveTime::MIN));
    let margin = Duration::hours(MAX_TOLERANCE_HOURS);
    // Only posts the caller may see (others' titles must not leak through the series).
    let (all, visible_channels) = post_visibility(&state, &user).await?;
    let posts: Vec<SlotPost> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "select id, title, status, episode, at from (
             select p.id, p.title, p.status, p.episode,
                    coalesce((select min(t.published_at) from post_targets t where t.post_id = p.id), p.scheduled_at,
                             (select min(t.scheduled_at) from post_targets t where t.post_id = p.id)) as at
             from posts p where p.series_id = $1 and {}
         ) x
         where at is null or at between $2 and $3
         order by at nulls last limit 1000",
        visible_post("$4", "$5")
    )))
    .bind(id)
    .bind(start - margin)
    .bind(end + margin)
    .bind(all)
    .bind(&visible_channels)
    .fetch_all(&state.db)
    .await?;
    let (slots, rest) = match_slots(&slot_times, posts, Utc::now());
    // Posts just outside the range that matched nothing are not this range's business.
    let unassigned = rest.into_iter().filter(|p| p.at.is_none_or(|a| a >= start && a < end)).collect();
    Ok(Json(Slots { series_id: id, from, to, slots, unassigned }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn weekly_slots_in_local_time() {
        let c = Cadence::parse(&json!({ "kind": "weekly", "weekdays": [1, 4], "time": "18:00" })).unwrap();
        let s = c.slots(d("2026-11-30"), d("2026-12-06"));
        assert_eq!(s, vec!["2026-11-30T17:00:00Z".parse::<DateTime<Utc>>().unwrap(), "2026-12-03T17:00:00Z".parse().unwrap()]);
    }

    #[test]
    fn biweekly_and_interval() {
        let c = Cadence::parse(&json!({ "kind": "weekly", "weekdays": [3], "time": "09:30", "every_weeks": 2, "start": "2026-12-02" })).unwrap();
        assert_eq!(c.slots(d("2026-11-25"), d("2026-12-31")).len(), 3);
        let c = Cadence::parse(&json!({ "kind": "interval", "every_days": 3, "start": "2026-07-01", "time": "12:00" })).unwrap();
        let s = c.slots(d("2026-07-01"), d("2026-07-07"));
        assert_eq!(s.len(), 3);
        assert_eq!(s[0], "2026-07-01T10:00:00Z".parse::<DateTime<Utc>>().unwrap());
        assert!(Cadence::parse(&json!({ "kind": "weekly", "weekdays": [8], "time": "18:00" })).is_err());
        assert!(Cadence::parse(&json!({ "kind": "interval", "every_days": 3, "time": "12:00" })).is_err());
    }

    #[test]
    fn matching_posts_to_slots() {
        let t = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        let slots = [t("2026-12-01T17:00:00Z"), t("2026-12-08T17:00:00Z"), t("2026-12-15T17:00:00Z")];
        let post = |id: u128, at: Option<&str>| SlotPost { id: Uuid::from_u128(id), title: "x".into(), status: "published".into(), episode: None, at: at.map(t) };
        let (out, rest) = match_slots(&slots, vec![post(1, Some("2026-12-02T10:00:00Z")), post(2, Some("2026-12-11T23:00:00Z")), post(3, None)], t("2026-12-10T00:00:00Z"));
        assert_eq!(out[0].status, "filled");
        assert_eq!(out[1].status, "missing");
        assert_eq!(out[2].status, "open");
        assert_eq!(rest.len(), 2);
    }
}
