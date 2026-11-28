//! Calendar occasions (holidays, events, campaigns, reminders) plus computed German public holidays, and the
//! hourly `calendar_reminders` job that sends reminder notifications.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Datelike, Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ChannelRef, UserRef, trimmed};
use crate::berlin;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::holidays::{self, Holiday};
use crate::notify::{self, Event, Message};
use crate::state::AppState;

const KINDS: &[&str] = &["holiday", "event", "campaign", "reminder"];

#[derive(Serialize)]
pub struct CalendarEvent {
    id: Uuid,
    title: String,
    description: String,
    kind: String,
    starts_on: NaiveDate,
    ends_on: Option<NaiveDate>,
    channel: Option<ChannelRef>,
    series_id: Option<Uuid>,
    reminder_days_before: Option<i32>,
    created_by: Option<UserRef>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    title: String,
    description: String,
    kind: String,
    starts_on: NaiveDate,
    ends_on: Option<NaiveDate>,
    channel_id: Option<Uuid>,
    platform: Option<String>,
    display_name: Option<String>,
    series_id: Option<Uuid>,
    reminder_days_before: Option<i32>,
    created_by: Option<Uuid>,
    user_name: Option<String>,
    user_email: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

const SELECT: &str = "select e.id, e.title, e.description, e.kind, e.starts_on, e.ends_on, e.channel_id, c.platform, c.display_name,
        e.series_id, e.reminder_days_before, e.created_by, u.name as user_name, u.email as user_email, e.created_at, e.updated_at
     from calendar_events e left join channels c on c.id = e.channel_id left join users u on u.id = e.created_by";

impl From<Row> for CalendarEvent {
    fn from(r: Row) -> Self {
        CalendarEvent {
            id: r.id,
            title: r.title,
            description: r.description,
            kind: r.kind,
            starts_on: r.starts_on,
            ends_on: r.ends_on,
            channel: match (r.channel_id, r.platform, r.display_name) {
                (Some(id), Some(platform), Some(display_name)) => Some(ChannelRef { id, platform, display_name }),
                _ => None,
            },
            series_id: r.series_id,
            reminder_days_before: r.reminder_days_before,
            created_by: match (r.created_by, r.user_name, r.user_email) {
                (Some(id), Some(name), Some(email)) => Some(UserRef { id, name, email }),
                _ => None,
            },
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

fn visible(user: &CurrentUser, channel: Option<Uuid>) -> bool {
    match channel {
        None => user.grants.has_anywhere("post.view"),
        Some(c) => user.grants.has_on("post.view", c),
    }
}

fn require_manage(user: &CurrentUser, channel: Option<Uuid>) -> AppResult<()> {
    match channel {
        None => user.grants.require_anywhere("planning.manage"),
        Some(c) => user.grants.require_on("planning.manage", c),
    }
}

fn check_range(from: NaiveDate, to: NaiveDate, max_days: i64) -> AppResult<()> {
    if from > to || (to - from).num_days() > max_days || from.year() < 2000 || to.year() > 2100 {
        return Err(AppError::Validation(format!("Ungültiger Zeitraum (höchstens {max_days} Tage, 2000 bis 2100)")));
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct RangeQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    /// Include public holidays (default true).
    holidays: Option<bool>,
    channel_id: Option<Uuid>,
}

#[derive(Serialize)]
pub struct Range {
    from: NaiveDate,
    to: NaiveDate,
    events: Vec<CalendarEvent>,
    holidays: Vec<Holiday>,
}

pub async fn range(State(state): State<AppState>, user: CurrentUser, Query(q): Query<RangeQuery>) -> AppResult<Json<Range>> {
    user.grants.require_anywhere("post.view")?;
    let today = berlin::today();
    let from = q.from.unwrap_or(today.with_day(1).unwrap_or(today));
    let to = q.to.unwrap_or(from + Days::new(41));
    check_range(from, to, 400)?;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} where e.starts_on <= $2 and coalesce(e.ends_on, e.starts_on) >= $1
           and ($3::uuid is null or e.channel_id = $3 or e.channel_id is null)
         order by e.starts_on, e.title"
    )))
    .bind(from)
    .bind(to)
    .bind(q.channel_id)
    .fetch_all(&state.db)
    .await?;
    let events = rows.into_iter().filter(|r| visible(&user, r.channel_id)).map(CalendarEvent::from).collect();
    let holidays = if q.holidays.unwrap_or(true) { holidays::between(from, to) } else { vec![] };
    Ok(Json(Range { from, to, events, holidays }))
}

#[derive(Deserialize)]
pub struct HolidayQuery {
    year: Option<i32>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

/// Public holidays only (any signed-in user).
pub async fn holidays(_user: CurrentUser, Query(q): Query<HolidayQuery>) -> AppResult<Json<Vec<Holiday>>> {
    let (from, to) = match (q.from, q.to, q.year) {
        (Some(f), Some(t), _) => (f, t),
        (_, _, year) => {
            let y = year.unwrap_or_else(|| berlin::today().year());
            if !(2000..=2100).contains(&y) {
                return Err(AppError::Validation("Jahr muss zwischen 2000 und 2100 liegen".into()));
            }
            (NaiveDate::from_ymd_opt(y, 1, 1).expect("valid"), NaiveDate::from_ymd_opt(y, 12, 31).expect("valid"))
        }
    };
    check_range(from, to, 3 * 366)?;
    Ok(Json(holidays::between(from, to)))
}

#[derive(Deserialize)]
pub struct Input {
    title: Option<String>,
    description: Option<String>,
    kind: Option<String>,
    starts_on: Option<NaiveDate>,
    #[serde(default, deserialize_with = "double_option")]
    ends_on: Option<Option<NaiveDate>>,
    #[serde(default, deserialize_with = "double_option")]
    channel_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "double_option")]
    series_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "double_option")]
    reminder_days_before: Option<Option<i32>>,
}

fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// The full, validated state of an event.
struct Values {
    title: String,
    description: String,
    kind: String,
    starts_on: NaiveDate,
    ends_on: Option<NaiveDate>,
    channel_id: Option<Uuid>,
    series_id: Option<Uuid>,
    reminder_days_before: Option<i32>,
}

async fn validate(state: &AppState, v: &Values) -> AppResult<()> {
    if !KINDS.contains(&v.kind.as_str()) {
        return Err(AppError::Validation("Art muss holiday, event, campaign oder reminder sein".into()));
    }
    if v.description.chars().count() > 2000 {
        return Err(AppError::Validation("Die Beschreibung ist zu lang (maximal 2.000 Zeichen)".into()));
    }
    check_range(v.starts_on, v.ends_on.unwrap_or(v.starts_on), 366)?;
    if v.reminder_days_before.is_some_and(|d| !(0..=365).contains(&d)) {
        return Err(AppError::Validation("Erinnerung 0 bis 365 Tage vorher".into()));
    }
    if let Some(c) = v.channel_id {
        let row: Option<(Uuid,)> = sqlx::query_as("select id from channels where id = $1").bind(c).fetch_optional(&state.db).await?;
        row.ok_or_else(|| AppError::Validation("Diesen Kanal gibt es nicht".into()))?;
    }
    if let Some(s) = v.series_id {
        let row: Option<(Uuid,)> = sqlx::query_as("select id from series where id = $1").bind(s).fetch_optional(&state.db).await?;
        row.ok_or_else(|| AppError::Validation("Diese Serie gibt es nicht".into()))?;
    }
    Ok(())
}

async fn load(state: &AppState, id: Uuid) -> AppResult<Row> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} where e.id = $1"))).bind(id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)
}

pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(input): Json<Input>) -> AppResult<(StatusCode, Json<CalendarEvent>)> {
    let channel_id = input.channel_id.flatten();
    require_manage(&user, channel_id)?;
    let v = Values {
        title: trimmed(input.title.as_deref().unwrap_or(""), "Titel", 200)?,
        description: input.description.unwrap_or_default(),
        kind: input.kind.unwrap_or_else(|| "event".into()),
        starts_on: input.starts_on.ok_or_else(|| AppError::Validation("Datum fehlt".into()))?,
        ends_on: input.ends_on.flatten(),
        channel_id,
        series_id: input.series_id.flatten(),
        reminder_days_before: input.reminder_days_before.flatten(),
    };
    validate(&state, &v).await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into calendar_events (title, description, kind, starts_on, ends_on, channel_id, series_id, reminder_days_before, created_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id",
    )
    .bind(&v.title)
    .bind(&v.description)
    .bind(&v.kind)
    .bind(v.starts_on)
    .bind(v.ends_on)
    .bind(v.channel_id)
    .bind(v.series_id)
    .bind(v.reminder_days_before)
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(load(&state, id).await?.into())))
}

pub async fn update(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<Input>) -> AppResult<Json<CalendarEvent>> {
    let old = load(&state, id).await?;
    if !visible(&user, old.channel_id) {
        return Err(AppError::NotFound);
    }
    require_manage(&user, old.channel_id)?;
    let v = Values {
        title: match &input.title {
            Some(t) => trimmed(t, "Titel", 200)?,
            None => old.title.clone(),
        },
        description: input.description.unwrap_or(old.description),
        kind: input.kind.unwrap_or(old.kind),
        starts_on: input.starts_on.unwrap_or(old.starts_on),
        ends_on: input.ends_on.unwrap_or(old.ends_on),
        channel_id: input.channel_id.unwrap_or(old.channel_id),
        series_id: input.series_id.unwrap_or(old.series_id),
        reminder_days_before: input.reminder_days_before.unwrap_or(old.reminder_days_before),
    };
    require_manage(&user, v.channel_id)?;
    validate(&state, &v).await?;
    // A new date or lead time re-arms the reminder.
    let rearm = v.starts_on != old.starts_on || v.reminder_days_before != old.reminder_days_before;
    sqlx::query(
        "update calendar_events set title = $2, description = $3, kind = $4, starts_on = $5, ends_on = $6, channel_id = $7,
                series_id = $8, reminder_days_before = $9, reminded_at = case when $10 then null else reminded_at end, updated_at = now()
         where id = $1",
    )
    .bind(id)
    .bind(&v.title)
    .bind(&v.description)
    .bind(&v.kind)
    .bind(v.starts_on)
    .bind(v.ends_on)
    .bind(v.channel_id)
    .bind(v.series_id)
    .bind(v.reminder_days_before)
    .bind(rearm)
    .execute(&state.db)
    .await?;
    Ok(Json(load(&state, id).await?.into()))
}

pub async fn delete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let old = load(&state, id).await?;
    if !visible(&user, old.channel_id) {
        return Err(AppError::NotFound);
    }
    require_manage(&user, old.channel_id)?;
    sqlx::query("delete from calendar_events where id = $1").bind(id).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- reminders ----------

#[derive(sqlx::FromRow)]
struct Due {
    id: Uuid,
    title: String,
    description: String,
    starts_on: NaiveDate,
    display_name: Option<String>,
}

fn when(days: i64) -> String {
    match days {
        0 => "heute".into(),
        1 => "morgen".into(),
        n => format!("in {n} Tagen"),
    }
}

/// Sends reminders that are due today (Berlin time) and not sent yet. Returns how many were sent.
pub async fn send_due_reminders(state: &AppState) -> AppResult<usize> {
    let today = berlin::today();
    let due: Vec<Due> = sqlx::query_as(
        "update calendar_events e set reminded_at = now()
         from (select id from calendar_events
               where reminder_days_before is not null and reminded_at is null
                 and starts_on >= $1 and starts_on - reminder_days_before <= $1
               for update skip locked) d
         where e.id = d.id
         returning e.id, e.title, e.description, e.starts_on,
                   (select c.display_name from channels c where c.id = e.channel_id) as display_name",
    )
    .bind(today)
    .fetch_all(&state.db)
    .await?;
    for d in &due {
        let mut fields = vec![("Datum".to_owned(), d.starts_on.format("%d.%m.%Y").to_string())];
        if let Some(c) = &d.display_name {
            fields.push(("Kanal".into(), c.clone()));
        }
        let text = if d.description.is_empty() { format!("Termin {}", when((d.starts_on - today).num_days())) } else { d.description.clone() };
        let msg = Message { title: format!("Erinnerung: {} ({})", d.title, when((d.starts_on - today).num_days())), text, fields, ..Message::default() };
        notify::emit(state, Event::Reminder, msg).await;
        tracing::info!(event = %d.id, "calendar reminder sent");
    }
    Ok(due.len())
}

/// The hourly `calendar_reminders` job.
pub async fn reminders_job(state: &AppState) -> AppResult<()> {
    send_due_reminders(state).await?;
    sqlx::query("insert into jobs (kind, run_at) values ('calendar_reminders', now() + interval '1 hour')").execute(&state.db).await?;
    Ok(())
}
