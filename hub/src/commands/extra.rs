//! Commands for the platform and collaboration features: comment inbox, ideas, trends, A/B tests, manual tasks
//! (YouTube community posts), retention/compare, best posting times, hashtags, series, calendar and timecode
//! comments on posts. Like `defs.rs`, executors call the HTTP handlers directly.

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Command, Risk, command};
use crate::api::{abtests, calendar, comments, community, compare, insights, series, trends};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

fn conv<T: DeserializeOwned>(v: impl Serialize) -> AppResult<T> {
    serde_json::to_value(v).and_then(serde_json::from_value).map_err(super::bad_input)
}

fn out<T: Serialize>(Json(v): Json<T>) -> AppResult<Value> {
    serde_json::to_value(v).map_err(AppError::internal)
}

fn id_of(v: &Value, key: &str) -> AppResult<Uuid> {
    v.get(key).and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok()).ok_or_else(|| AppError::Validation(format!("{key} fehlt")))
}

fn forbid_unless(ok: bool) -> AppResult<()> {
    if ok { Ok(()) } else { Err(AppError::Forbidden) }
}

// ---------- inputs ----------

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdIn {
    /// ID des Eintrags.
    id: Uuid,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CommentListIn {
    /// open (Standard, noch nicht erledigt), done oder all.
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    /// Nur Kommentare, auf die der Kanal noch nicht geantwortet hat.
    #[serde(skip_serializing_if = "Option::is_none")]
    unanswered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    post_id: Option<Uuid>,
    /// positive, neutral, negative, question oder none (noch ohne Einstufung).
    #[serde(skip_serializing_if = "Option::is_none")]
    sentiment: Option<String>,
    /// Suche in Text und Autor.
    #[serde(skip_serializing_if = "Option::is_none")]
    q: Option<String>,
    /// Nur Kommentare vor diesem Zeitpunkt (zum Blättern).
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<DateTime<Utc>>,
    /// Höchstens so viele (Standard 100, max. 500).
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<i64>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CommentReplyIn {
    #[serde(skip_serializing)]
    id: Uuid,
    /// Antwort im Namen des Kanals (höchstens 2.200 Zeichen).
    text: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CommentHideIn {
    #[serde(skip_serializing)]
    id: Uuid,
    /// true blendet aus (Standard), false zeigt wieder an.
    #[serde(default = "yes")]
    hidden: bool,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CommentDoneIn {
    #[serde(skip_serializing)]
    id: Uuid,
    /// true = erledigt (Standard), false = wieder offen.
    #[serde(default = "yes")]
    done: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SentimentLabelIn {
    id: Uuid,
    /// positive, neutral, negative, question oder null zum Entfernen.
    sentiment: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SentimentIn {
    /// Einstufungen (z. B. von der lokalen KI), höchstens 500.
    labels: Vec<SentimentLabelIn>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SearchIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    q: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdeaCreateIn {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    /// http(s)-Link, z. B. das Trend-Video.
    #[serde(skip_serializing_if = "Option::is_none")]
    source_link: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdeaUpdateIn {
    #[serde(skip_serializing)]
    id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    /// Neuer Link; leer lassen = unverändert.
    #[serde(skip_serializing_if = "Option::is_none")]
    source_link: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TrendListIn {
    /// z. B. chart:DE:0 oder search:<Merklisten-ID>:<Begriff>; leer = alles.
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    watchlist_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WatchlistCreateIn {
    name: String,
    /// Suchbegriffe (höchstens 10; jeder kostet täglich YouTube-Kontingent).
    #[serde(default)]
    keywords: Vec<String>,
    /// Ländercode, Standard DE.
    #[serde(skip_serializing_if = "Option::is_none")]
    region_code: Option<String>,
    /// YouTube-Kategorie-ID für die Charts (optional).
    #[serde(skip_serializing_if = "Option::is_none")]
    category_id: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AbVariantIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// Bild (JPEG/PNG) aus einem Upload über POST /api/media.
    #[serde(skip_serializing_if = "Option::is_none")]
    thumbnail_media_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AbCreateIn {
    /// Veröffentlichter YouTube-Kanal eines Posts (target id aus post.get).
    target_id: Uuid,
    /// 2–3 Varianten, alle mit Titel und/oder alle mit Thumbnail; Variante 1 ist der Ausgangszustand.
    variants: Vec<AbVariantIn>,
    /// Wechsel-Abstand in Minuten (60–10.080, Standard 180).
    #[serde(skip_serializing_if = "Option::is_none")]
    rotation_minutes: Option<i32>,
    /// Laufzeit in Stunden (2–720, Standard 168).
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_hours: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AbListIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    target_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    post_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TaskListIn {
    /// open (Standard), done, dismissed oder all.
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TaskDoneIn {
    #[serde(skip_serializing)]
    id: Uuid,
    /// Link zum Beitrag auf YouTube (https, optional).
    #[serde(skip_serializing_if = "Option::is_none")]
    remote_url: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChannelIn {
    channel_id: Uuid,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NextSlotIn {
    #[serde(skip_serializing)]
    channel_id: Uuid,
    /// Frühester Zeitpunkt (Standard: jetzt).
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<DateTime<Utc>>,
    /// Mindestabstand zu anderen Posts des Kanals in Stunden (Standard 3).
    #[serde(skip_serializing_if = "Option::is_none")]
    min_gap_hours: Option<i64>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HashtagsIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<Uuid>,
    /// youtube, tiktok oder instagram.
    #[serde(skip_serializing_if = "Option::is_none")]
    platform: Option<String>,
    /// Anfang des Hashtags (mit oder ohne #).
    #[serde(skip_serializing_if = "Option::is_none")]
    q: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<usize>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SeriesListIn {
    /// Nur aktive Serien.
    #[serde(skip_serializing_if = "Option::is_none")]
    active: Option<bool>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SlotsIn {
    #[serde(skip_serializing)]
    id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<NaiveDate>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CalendarRangeIn {
    /// Erster Tag (Standard: heute).
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<NaiveDate>,
    /// Feiertage mitliefern (Standard true).
    #[serde(skip_serializing_if = "Option::is_none")]
    holidays: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CalendarEventIn {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// holiday, event, campaign oder reminder.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    starts_on: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    ends_on: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    series_id: Option<Uuid>,
    /// Erinnerung so viele Tage vorher.
    #[serde(skip_serializing_if = "Option::is_none")]
    reminder_days_before: Option<i32>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostCommentIn {
    #[serde(skip_serializing)]
    post_id: Uuid,
    /// Kommentartext.
    body: String,
    /// Stelle im Video in Millisekunden (optional).
    #[serde(skip_serializing_if = "Option::is_none")]
    timecode_ms: Option<i64>,
    /// Antwort auf diesen Kommentar (optional).
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostCommentResolveIn {
    #[serde(skip_serializing)]
    post_id: Uuid,
    #[serde(skip_serializing)]
    id: Uuid,
    /// true = erledigt (Standard), false = wieder offen.
    #[serde(default = "yes")]
    resolved: bool,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostIdIn {
    post_id: Uuid,
}

// ---------- authorization checks for commands that can become proposals ----------

/// The inbox comment in `id` exists and the user may moderate it on its channel.
fn comment_check(s: AppState, u: CurrentUser, v: Value) -> super::CheckFuture {
    Box::pin(async move {
        let row: Option<(Uuid,)> = sqlx::query_as("select channel_id from comments where id = $1").bind(id_of(&v, "id")?).fetch_optional(&s.db).await?;
        let (channel,) = row.ok_or(AppError::NotFound)?;
        if !u.grants.has_on("comment.view", channel) {
            return Err(AppError::NotFound);
        }
        forbid_unless(u.grants.has_on("comment.moderate", channel))
    })
}

/// `abtest.manage` on the channel of the target in `target_id` (new test) or of the test in `id`.
fn abtest_check(s: AppState, u: CurrentUser, v: Value) -> super::CheckFuture {
    Box::pin(async move {
        let row: Option<(Uuid,)> = if v.get("target_id").is_some() {
            sqlx::query_as("select channel_id from post_targets where id = $1").bind(id_of(&v, "target_id")?).fetch_optional(&s.db).await?
        } else {
            sqlx::query_as("select channel_id from ab_tests where id = $1").bind(id_of(&v, "id")?).fetch_optional(&s.db).await?
        };
        let (channel,) = row.ok_or(AppError::NotFound)?;
        forbid_unless(u.grants.has_on("abtest.manage", channel))
    })
}

fn idea_delete_check(s: AppState, u: CurrentUser, v: Value) -> super::CheckFuture {
    Box::pin(async move {
        let row: Option<(Option<Uuid>,)> = sqlx::query_as("select created_by from ideas where id = $1").bind(id_of(&v, "id")?).fetch_optional(&s.db).await?;
        let (owner,) = row.ok_or(AppError::NotFound)?;
        forbid_unless((owner == Some(u.id) && u.grants.has_anywhere("post.create")) || u.grants.has("post.edit.any"))
    })
}

/// `post.publish` on the channel of the manual task in `id` (marking it done publishes the target).
fn manual_task_check(s: AppState, u: CurrentUser, v: Value) -> super::CheckFuture {
    Box::pin(async move {
        let row: Option<(Uuid,)> = sqlx::query_as("select channel_id from manual_tasks where id = $1").bind(id_of(&v, "id")?).fetch_optional(&s.db).await?;
        let (channel,) = row.ok_or(AppError::NotFound)?;
        if !u.grants.has_on("post.view", channel) {
            return Err(AppError::NotFound);
        }
        forbid_unless(u.grants.has_on("post.publish", channel))
    })
}

// ---------- catalog ----------

pub fn all() -> Vec<Command> {
    use Risk::*;
    vec![
        // comment inbox
        command("comment.list", "Kommentare auflisten", "Kommentar-Postfach (YouTube, Instagram): neueste zuerst, filterbar nach offen/erledigt, unbeantwortet, Kanal, Post, Stimmung und Text.")
            .perm(&["comment.view"])
            .scoped()
            .run(|s, u, i: CommentListIn| async move { out(community::list_comments(State(s), u, Query(conv(i)?)).await?) }),
        command("comment.reply", "Auf Kommentar antworten", "Antwortet öffentlich im Namen des Kanals. Für Agenten immer mit Freigabe.")
            .perm(&["comment.moderate"])
            .scoped()
            .risk(Publish)
            .authorize(comment_check)
            .run(|s, u, i: CommentReplyIn| async move {
                let id = i.id;
                out(community::reply(State(s), u, Path(id), Json(conv(i)?)).await?)
            }),
        command("comment.hide", "Kommentar ausblenden", "Blendet einen Kommentar öffentlich aus (oder wieder ein). Für Agenten immer mit Freigabe.")
            .perm(&["comment.moderate"])
            .scoped()
            .risk(Publish)
            .authorize(comment_check)
            .run(|s, u, i: CommentHideIn| async move {
                let id = i.id;
                out(community::hide(State(s), u, Path(id), Some(Json(conv(i)?))).await?)
            }),
        command("comment.mark_done", "Kommentar erledigen", "Markiert einen Kommentar im Postfach als erledigt (oder wieder offen). Ändert nichts auf der Plattform.")
            .perm(&["comment.moderate"])
            .scoped()
            .risk(Write)
            .run(|s, u, i: CommentDoneIn| async move {
                let id = i.id;
                out(community::done(State(s), u, Path(id), Some(Json(conv(i)?))).await?)
            }),
        command("comment.set_sentiment", "Stimmung setzen", "Setzt die Stimmung mehrerer Kommentare (positive, neutral, negative, question), z. B. aus der lokalen KI.")
            .perm(&["comment.moderate"])
            .scoped()
            .risk(Write)
            .run(|s, u, i: SentimentIn| async move { out(community::sentiment(State(s), u, Json(conv(i)?)).await?) }),
        // ideas
        command("idea.list", "Ideen auflisten", "Listet die gesammelten Ideen, optional mit Suchbegriff.")
            .perm(&["post.view"])
            .scoped()
            .run(|s, u, i: SearchIn| async move { out(trends::list_ideas(State(s), u, Query(conv(i)?)).await?) }),
        command("idea.create", "Idee anlegen", "Speichert eine Idee mit Notiz und Quelle (z. B. aus dem Trend-Radar).")
            .perm(&["post.create"])
            .scoped()
            .risk(Write)
            .run(|s, u, i: IdeaCreateIn| async move {
                let (_, idea) = trends::create_idea(State(s), u, Json(conv(i)?)).await?;
                out(idea)
            }),
        command("idea.update", "Idee bearbeiten", "Ändert Titel, Notiz oder Link einer Idee.")
            .perm(&["post.create"])
            .scoped()
            .risk(Write)
            .run(|s, u, i: IdeaUpdateIn| async move {
                let id = i.id;
                out(trends::update_idea(State(s), u, Path(id), Json(conv(i)?)).await?)
            }),
        command("idea.delete", "Idee löschen", "Löscht eine Idee endgültig.")
            .perm(&["post.create"])
            .scoped()
            .risk(Destructive)
            .authorize(idea_delete_check)
            .run(|s, u, i: IdIn| async move {
                trends::delete_idea(State(s), u, Path(i.id)).await?;
                Ok(json!({ "ok": true }))
            }),
        // trends
        command("trend.list", "Trends abrufen", "Trend-Radar: steigende Begriffe aus YouTube-Charts und Merklisten-Suchen, Top-Videos und die Hashtags der eigenen Posts.")
            .perm(&["trend.view"])
            .scoped()
            .run(|s, u, i: TrendListIn| async move { out(trends::list(State(s), u, Query(conv(i)?)).await?) }),
        command("trend.watchlists", "Trend-Merklisten auflisten", "Listet die Merklisten mit ihren Suchbegriffen.")
            .perm(&["trend.view"])
            .scoped()
            .run(|s, u, _: SearchIn| async move { out(trends::list_watchlists(State(s), u).await?) }),
        command("trend.watchlist_create", "Trend-Merkliste anlegen", "Legt eine Merkliste mit Nischen-Suchbegriffen an (einmal täglich gesucht, kostet YouTube-Kontingent).")
            .perm(&["trend.manage"])
            .scoped()
            .risk(Write)
            .run(|s, u, i: WatchlistCreateIn| async move {
                let (_, w) = trends::create_watchlist(State(s), u, Json(conv(i)?)).await?;
                out(w)
            }),
        // A/B tests
        command("abtest.list", "Titel-/Thumbnail-Tests auflisten", "Listet A/B-Tests, optional für einen Post oder Kanal-Eintrag.")
            .perm(&["analytics.view"])
            .scoped()
            .run(|s, u, i: AbListIn| async move { out(abtests::list(State(s), u, Query(conv(i)?)).await?) }),
        command("abtest.get", "Test-Status abrufen", "Status, aktuelle Variante, Aufrufe pro Stunde je Variante und Sieger eines A/B-Tests.")
            .perm(&["analytics.view", "abtest.manage"])
            .scoped()
            .run(|s, u, i: IdIn| async move { out(abtests::get(State(s), u, Path(i.id)).await?) }),
        command("abtest.create", "Titel-/Thumbnail-Test starten", "Wechselt Titel und/oder Thumbnail eines veröffentlichten YouTube-Videos reihum und übernimmt am Ende den Sieger. Für Agenten immer mit Freigabe.")
            .perm(&["abtest.manage"])
            .scoped()
            .risk(Publish)
            .authorize(abtest_check)
            .run(|s, u, i: AbCreateIn| async move {
                let (_, test) = abtests::create(State(s), u, Json(conv(i)?)).await?;
                out(test)
            }),
        command("abtest.cancel", "Test abbrechen", "Bricht einen geplanten oder laufenden Test ab; Variante 1 wird wiederhergestellt.")
            .perm(&["abtest.manage"])
            .scoped()
            .risk(Publish)
            .authorize(abtest_check)
            .run(|s, u, i: IdIn| async move { out(abtests::cancel(State(s), u, Path(i.id)).await?) }),
        // manual tasks
        command("manual_task.list", "Manuelle Aufgaben auflisten", "Fällige YouTube-Community-Posts, die von Hand gepostet werden müssen, mit vorbereitetem Inhalt und Link.")
            .perm(&["post.view"])
            .scoped()
            .run(|s, u, i: TaskListIn| async move { out(community::list_tasks(State(s), u, Query(conv(i)?)).await?) }),
        command("manual_task.done", "Aufgabe erledigt", "Markiert einen von Hand geposteten Community-Post als erledigt; der Kanal gilt dann als veröffentlicht.")
            .perm(&["post.publish"])
            .scoped()
            .risk(Publish)
            .authorize(manual_task_check)
            .run(|s, u, i: TaskDoneIn| async move {
                let id = i.id;
                out(community::task_done(State(s), u, Path(id), Some(Json(conv(i)?))).await?)
            }),
        // analytics
        command("analytics.retention", "Zuschauerbindung", "Zuschauerbindung eines YouTube-Videos über die Laufzeit (mit Zeitstempel je Punkt und stärkstem Abfall).")
            .perm(&["analytics.view"])
            .scoped()
            .run(|s, u, i: IdIn| async move { out(compare::retention(State(s), u, Path(i.id)).await?) }),
        command("analytics.compare", "Plattformen vergleichen", "Alle Kanäle eines Posts nebeneinander: Aufrufe, Wiedergabedauer, Interaktionen, Follower-Zuwachs.")
            .perm(&["analytics.view"])
            .scoped()
            .run(|s, u, i: IdIn| async move { out(compare::compare(State(s), u, Path(i.id)).await?) }),
        command("analytics.best_times", "Beste Posting-Zeiten", "Empfohlene Wochentage und Uhrzeiten für einen Kanal aus den bisherigen Ergebnissen.")
            .perm(&["analytics.view"])
            .scoped()
            .run(|s, u, i: ChannelIn| async move { out(insights::best_times(State(s), u, Path(i.channel_id)).await?) }),
        command("analytics.next_slot", "Nächster guter Termin", "Der nächste empfohlene Veröffentlichungszeitpunkt für einen Kanal.")
            .perm(&["analytics.view"])
            .scoped()
            .run(|s, u, i: NextSlotIn| async move {
                let channel = i.channel_id;
                out(insights::next_slot(State(s), u, Path(channel), Query(conv(i)?)).await?)
            }),
        command("analytics.hashtags", "Hashtag-Empfehlungen", "Hashtags der eigenen Posts mit ihrer Wirkung, optional nach Kanal, Plattform oder Anfang gefiltert.")
            .perm(&["analytics.view"])
            .scoped()
            .run(|s, u, i: HashtagsIn| async move { out(insights::hashtags(State(s), u, Query(conv(i)?)).await?) }),
        // series & calendar
        command("series.list", "Serien auflisten", "Listet Serien und wiederkehrende Formate.")
            .perm(&["post.view"])
            .scoped()
            .run(|s, u, i: SeriesListIn| async move { out(series::list(State(s), u, Query(conv(i)?)).await?) }),
        command("series.get", "Serie abrufen", "Eine Serie mit Rhythmus und Einstellungen.")
            .perm(&["post.view"])
            .scoped()
            .run(|s, u, i: IdIn| async move { out(series::get(State(s), u, Path(i.id)).await?) }),
        command("series.slots", "Serien-Termine", "Geplante Termine einer Serie im Zeitraum mit zugeordneten Posts und Lücken.")
            .perm(&["post.view"])
            .scoped()
            .run(|s, u, i: SlotsIn| async move {
                let id = i.id;
                out(series::slots(State(s), u, Path(id), Query(conv(i)?)).await?)
            }),
        command("calendar.events", "Anlässe abrufen", "Anlässe, Kampagnen-Termine und Feiertage im Zeitraum.")
            .perm(&["post.view"])
            .scoped()
            .run(|s, u, i: CalendarRangeIn| async move { out(calendar::range(State(s), u, Query(conv(i)?)).await?) }),
        command("calendar.event_create", "Anlass anlegen", "Legt einen Anlass, Kampagnen-Termin oder eine Erinnerung im Kalender an.")
            .perm(&["post.create"])
            .scoped()
            .risk(Write)
            .run(|s, u, i: CalendarEventIn| async move {
                let (_, e) = calendar::create(State(s), u, Json(conv(i)?)).await?;
                out(e)
            }),
        // timecode comments on posts (team feedback, not public)
        command("post_comment.list", "Feedback zu einem Post", "Team-Kommentare zu einem Post, auch mit Zeitstempel im Video.")
            .perm(&["post.view"])
            .scoped()
            .run(|s, u, i: PostIdIn| async move { out(comments::list(State(s), u, Path(i.post_id)).await?) }),
        command("post_comment.create", "Feedback schreiben", "Schreibt einen Team-Kommentar zu einem Post, optional an einer Stelle im Video.")
            .perm(&["post.view"])
            .scoped()
            .risk(Write)
            .run(|s, u, i: PostCommentIn| async move {
                let post = i.post_id;
                let (_, c) = comments::create(State(s), u, Path(post), Json(conv(i)?)).await?;
                out(c)
            }),
        command("post_comment.resolve", "Feedback erledigen", "Markiert einen Team-Kommentar als erledigt (oder wieder offen).")
            .perm(&["post.view"])
            .scoped()
            .risk(Write)
            .run(|s, u, i: PostCommentResolveIn| async move {
                let (post, id) = (i.post_id, i.id);
                out(comments::resolve(State(s), u, Path((post, id)), Some(Json(conv(i)?))).await?)
            }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gated_commands_are_checked_and_schemas_are_objects() {
        for c in all() {
            assert_eq!(c.input_schema["type"], "object", "{}", c.name);
            if c.approval() != "never" {
                assert!(c.has_check(), "{} can become a proposal but has no authorization check", c.name);
            }
        }
        let names: Vec<&str> = all().iter().map(|c| c.name).collect();
        let core: Vec<&str> = super::super::defs::all().iter().map(|c| c.name).collect();
        assert!(names.iter().all(|n| !core.contains(n)), "names clash with defs.rs");
    }
}
