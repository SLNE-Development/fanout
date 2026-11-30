//! The command catalog. Inputs are typed (their schema is what agents see and what is validated); executors pass
//! them on to the existing handlers, which keep doing every permission check and validation.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::proposals::{self, Proposal};
use super::{Command, Risk, command};
use crate::api::media::{MEDIA_COLUMNS, Media, viewable_via_post};
use crate::api::{analytics, assets, channels, posts, system, templates};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Re-shapes a command input into the handler's input type (same JSON field names).
fn conv<T: DeserializeOwned>(v: impl Serialize) -> AppResult<T> {
    serde_json::to_value(v).and_then(serde_json::from_value).map_err(super::bad_input)
}

fn out<T: Serialize>(Json(v): Json<T>) -> AppResult<Value> {
    serde_json::to_value(v).map_err(AppError::internal)
}

fn done() -> AppResult<Value> {
    Ok(json!({ "ok": true }))
}

/// Distinguishes "field absent" (None) from "field set to null" (Some(None)).
fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

// ---------- inputs ----------

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoInput {}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdInput {
    /// ID des Eintrags.
    id: Uuid,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostListInput {
    /// Nur Posts mit diesem Status: draft, in_review, approved, scheduled, publishing, published, partially_failed, failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    /// Nur Posts dieser Kampagne.
    #[serde(skip_serializing_if = "Option::is_none")]
    campaign: Option<String>,
    /// Suche im Titel.
    #[serde(skip_serializing_if = "Option::is_none")]
    q: Option<String>,
    /// Beginn des Zeitraums (Veröffentlichung bzw. Planung), ISO 8601.
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<DateTime<Utc>>,
    /// Ende des Zeitraums, ISO 8601.
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<DateTime<Utc>>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CalendarInput {
    /// Beginn des Zeitraums, ISO 8601 (z. B. 2026-12-01T00:00:00Z).
    from: DateTime<Utc>,
    /// Ende des Zeitraums, ISO 8601.
    to: DateTime<Utc>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TargetIn {
    /// Kanal, auf dem veröffentlicht wird (siehe channel.list).
    channel_id: Uuid,
    /// Plattform-Optionen (YouTube: title, privacy, tags …; TikTok: privacy_level …; Instagram: media_type …), siehe docs/api.md.
    #[serde(default)]
    options: Value,
    /// Eigener Veröffentlichungszeitpunkt für diesen Kanal (optional).
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled_at: Option<DateTime<Utc>>,
    /// Eigenes Video nur für diesen Kanal (Media-ID, z. B. eine Fassung im passenden Format). Fehlt das Feld,
    /// bleibt die bisherige Datei des Kanals (außer das Video des Posts wechselt); null = das Video des Posts.
    #[serde(default, deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    media_id: Option<Option<Uuid>>,
}

#[derive(Deserialize, Serialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum PostKind {
    /// Ein Video (media_id).
    Video,
    /// Bilder und/oder Videos in Reihenfolge (media_items): Instagram-Bild/-Karussell, TikTok-Foto-Post.
    Gallery,
    /// YouTube-Community-Post (Text, Bilder oder Umfrage) – wird zur geplanten Zeit als Aufgabe von Hand gepostet.
    YoutubeCommunity,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MediaItemIn {
    /// Bild oder Video aus einem Upload über POST /api/media.
    media_id: Uuid,
    /// Alternativtext (Instagram-Bilder, höchstens 1.000 Zeichen).
    #[serde(default)]
    alt_text: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostCreateInput {
    /// Titel (höchstens 200 Zeichen).
    title: String,
    /// Beschreibung bzw. Caption.
    #[serde(default)]
    description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    campaign: Option<String>,
    /// Art des Posts (Standard video).
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<PostKind>,
    /// Einträge einer Galerie bzw. Bilder eines Community-Posts, in Reihenfolge (höchstens 35).
    #[serde(skip_serializing_if = "Option::is_none")]
    media_items: Option<Vec<MediaItemIn>>,
    /// Video (Media-ID aus einem Upload über POST /api/media).
    #[serde(skip_serializing_if = "Option::is_none")]
    media_id: Option<Uuid>,
    /// Cover: {"kind":"frame","time_ms":1200} oder {"kind":"image","media_id":"…"}.
    #[serde(skip_serializing_if = "Option::is_none")]
    cover: Option<Value>,
    /// Gewünschter Veröffentlichungszeitpunkt (wird erst mit post.schedule verbindlich).
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled_at: Option<DateTime<Utc>>,
    /// Kanäle mit ihren Plattform-Optionen.
    #[serde(default)]
    targets: Vec<TargetIn>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostUpdateInput {
    /// ID des Posts.
    #[serde(skip_serializing)]
    id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// null entfernt die Kampagne.
    #[serde(default, deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    campaign: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<PostKind>,
    /// Ersetzt alle Galerie-Einträge.
    #[serde(skip_serializing_if = "Option::is_none")]
    media_items: Option<Vec<MediaItemIn>>,
    /// null entfernt das Video.
    #[serde(default, deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    media_id: Option<Option<Uuid>>,
    /// null entfernt das Cover.
    #[serde(default, deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    cover: Option<Option<Value>>,
    #[serde(default, deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    scheduled_at: Option<Option<DateTime<Utc>>>,
    /// Ersetzt alle Kanäle des Posts.
    #[serde(skip_serializing_if = "Option::is_none")]
    targets: Option<Vec<TargetIn>>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RejectIn {
    #[serde(skip_serializing)]
    id: Uuid,
    /// Begründung für die Ablehnung.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ScheduleIn {
    #[serde(skip_serializing)]
    id: Uuid,
    /// Veröffentlichungszeitpunkt (ISO 8601); leer oder in der Vergangenheit = sofort.
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MediaUploadIn {
    /// Dateiname inklusive Endung (z. B. clip.mp4).
    filename: String,
    /// media = Video, Cover oder Untertitel für einen Post; asset = Datei für die Asset-Bibliothek.
    #[serde(default)]
    target: UploadTarget,
    /// Ordner in der Asset-Bibliothek (nur für asset).
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize, JsonSchema, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum UploadTarget {
    #[default]
    Media,
    Asset,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AssetListIn {
    /// Ordner-ID oder "root" für Assets ohne Ordner.
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_id: Option<String>,
    /// audio, image, video, font oder other.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    /// Suche in Name und Tags.
    #[serde(skip_serializing_if = "Option::is_none")]
    q: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AssetUpdateIn {
    #[serde(skip_serializing)]
    id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// null = ohne Ordner.
    #[serde(default, deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    folder_id: Option<Option<Uuid>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    license_note: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum TemplateKind {
    Text,
    Hashtags,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TemplateCreateIn {
    /// text = Textbaustein, hashtags = Hashtag-Set.
    kind: TemplateKind,
    name: String,
    body: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TemplateUpdateIn {
    #[serde(skip_serializing)]
    id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AnalyticsIn {
    /// Erster Tag (JJJJ-MM-TT), Standard: vor 28 Tagen.
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<NaiveDate>,
    /// Letzter Tag (JJJJ-MM-TT), Standard: heute.
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<NaiveDate>,
    /// Nur diese Kanäle (leer = alle sichtbaren).
    #[serde(default, skip_serializing)]
    channel_ids: Vec<Uuid>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChannelAnalyticsIn {
    #[serde(skip_serializing)]
    channel_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<NaiveDate>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DecisionIn {
    /// ID des Vorschlags.
    id: Uuid,
    /// Notiz zur Entscheidung.
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

// ---------- output schemas (documentation only) ----------

#[allow(dead_code)]
mod schema {
    use super::*;

    #[derive(JsonSchema)]
    pub struct UserOut {
        id: Uuid,
        name: String,
        email: String,
    }

    #[derive(JsonSchema)]
    pub struct ChannelOut {
        id: Uuid,
        /// youtube, tiktok oder instagram.
        platform: String,
        display_name: String,
    }

    #[derive(JsonSchema)]
    pub struct StudioChannelOut {
        id: Uuid,
        platform: String,
        display_name: String,
        /// connected, expiring oder expired.
        status: String,
    }

    #[derive(JsonSchema)]
    pub struct MediaOut {
        id: Uuid,
        filename: String,
        content_type: String,
        size: i64,
        duration_ms: Option<i32>,
        width: Option<i32>,
        height: Option<i32>,
        created_at: DateTime<Utc>,
    }

    #[derive(JsonSchema)]
    pub struct MediaDetailOut {
        #[serde(flatten)]
        media: MediaOut,
        /// Download (mit Anmeldung).
        content_url: String,
    }

    #[derive(JsonSchema)]
    pub struct TargetOut {
        id: Uuid,
        channel: ChannelOut,
        options: Value,
        scheduled_at: Option<DateTime<Utc>>,
        /// pending, scheduled, uploading, processing, published oder failed.
        status: String,
        remote_id: Option<String>,
        remote_url: Option<String>,
        error: Option<String>,
        published_at: Option<DateTime<Utc>>,
        /// Eigenes Video dieses Kanals; null = das Video des Posts.
        media_id: Option<Uuid>,
        /// Die Datei, die dieser Kanal veröffentlicht (eigenes Video, sonst das des Posts).
        media: Option<MediaOut>,
    }

    #[derive(JsonSchema)]
    pub struct PostOut {
        id: Uuid,
        title: String,
        description: String,
        campaign: Option<String>,
        /// draft, in_review, approved, scheduled, publishing, published, partially_failed oder failed.
        status: String,
        media: Option<MediaOut>,
        cover: Option<Value>,
        scheduled_at: Option<DateTime<Utc>>,
        created_by: UserOut,
        approved_by: Option<UserOut>,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
        targets: Vec<TargetOut>,
    }

    #[derive(JsonSchema)]
    pub struct CampaignOut {
        name: String,
        count: i64,
    }

    #[derive(JsonSchema)]
    pub struct TemplateOut {
        id: Uuid,
        kind: String,
        name: String,
        body: String,
        updated_at: DateTime<Utc>,
    }

    #[derive(JsonSchema)]
    pub struct FolderOut {
        id: Uuid,
        parent_id: Option<Uuid>,
        name: String,
        asset_count: i64,
    }

    #[derive(JsonSchema)]
    pub struct AssetOut {
        id: Uuid,
        folder_id: Option<Uuid>,
        name: String,
        /// audio, image, video, font oder other.
        kind: String,
        content_type: String,
        size: i64,
        duration_ms: Option<i32>,
        width: Option<i32>,
        height: Option<i32>,
        tags: Vec<String>,
        license_note: String,
        uploaded_by: UserOut,
        created_at: DateTime<Utc>,
        used_in: Vec<Value>,
    }

    #[derive(JsonSchema)]
    pub struct Ok {
        ok: bool,
    }

    #[derive(JsonSchema)]
    pub struct UploadInfo {
        /// Erster Schritt des empfohlenen Upload-Ablaufs (Upload-Sitzung anlegen).
        method: String,
        url: String,
        headers: BTreeMap<String, String>,
        /// JSON-Body für das Anlegen der Upload-Sitzung (size = Dateigröße in Bytes ergänzen).
        body: Value,
        /// Alle Schritte des Ablaufs in Teilen (Sitzung, Teile, Abschluss).
        steps: Vec<String>,
        /// Alternative für kleine Dateien: die ganze Datei in einem Request (scheitert hinter Proxys bei großen Dateien).
        single_request: Value,
        /// Hinweise zum Upload.
        notes: String,
    }

    #[derive(JsonSchema)]
    pub struct SystemOut {
        version: String,
        db_bytes: i64,
        media_bytes: i64,
        asset_bytes: i64,
        jobs: JobCounts,
    }

    #[derive(JsonSchema)]
    pub struct JobCounts {
        queued: i64,
        running: i64,
        failed_24h: i64,
    }

    /// Kennzahlen (views, likes, comments, shares, saves, reach, watch_time_minutes, avg_view_duration_s), Vergleich
    /// mit dem Vorzeitraum, Aufteilung nach Plattform, Tageswerte und Top-Posts.
    #[derive(JsonSchema)]
    pub struct Overview {
        totals: Value,
        previous_totals: Value,
        by_platform: Vec<Value>,
        daily: Vec<Value>,
        top_posts: Vec<Value>,
        last_sync_at: Option<DateTime<Utc>>,
    }

    /// Kennzahlen je Kanal des Posts: letzter Stand und Verlauf.
    #[derive(JsonSchema)]
    pub struct PostAnalytics {
        targets: Vec<Value>,
    }
}

// ---------- executors that are not plain handler calls ----------

async fn duplicate(state: AppState, user: CurrentUser, id: Uuid) -> AppResult<Value> {
    let original = out(posts::get(State(state.clone()), user.clone(), Path(id)).await?)?;
    let title: String = original["title"].as_str().unwrap_or_default().chars().take(190).collect();
    let targets: Vec<Value> = original["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| json!({ "channel_id": t["channel"]["id"], "options": t["options"], "media_id": t["media_id"] }))
        .collect();
    let input = json!({
        "title": format!("Kopie: {title}"),
        "description": original["description"],
        "campaign": original["campaign"],
        "media_id": original["media"]["id"],
        "cover": original["cover"],
        "targets": targets,
    });
    let (_, post) = posts::create(State(state), user, Json(conv(input)?)).await?;
    out(post)
}

async fn media_get(state: AppState, user: CurrentUser, id: Uuid) -> AppResult<Value> {
    user.grants.require_anywhere("post.view").or_else(|_| user.grants.require_anywhere("post.create"))?;
    let media: Option<Media> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("select {MEDIA_COLUMNS} from media where id = $1 and deleted_at is null")))
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let media = media.ok_or(AppError::NotFound)?;
    let (owner,): (Option<Uuid>,) = sqlx::query_as("select uploaded_by from media where id = $1").bind(id).fetch_one(&state.db).await?;
    if owner != Some(user.id) && !viewable_via_post(&state, &user, id).await? {
        return Err(AppError::NotFound);
    }
    let mut value = serde_json::to_value(media).map_err(AppError::internal)?;
    value["content_url"] = json!(format!("/api/media/{id}/content"));
    Ok(value)
}

fn upload_info(state: &AppState, user: &CurrentUser, input: MediaUploadIn) -> AppResult<Value> {
    let asset = input.target == UploadTarget::Asset;
    user.grants.require_anywhere(if asset { "asset.upload" } else { "post.create" })?;
    let base = state.cfg.public_base_url.as_str().trim_end_matches('/').to_owned();
    let mut single = state.cfg.public_base_url.clone();
    single.set_path(if asset { "/api/assets" } else { "/api/media" });
    {
        let mut q = single.query_pairs_mut();
        q.append_pair("filename", &input.filename);
        if let (true, Some(folder)) = (asset, input.folder_id) {
            q.append_pair("folder_id", &folder.to_string());
        }
    }
    let content_type = crate::storage::content_type_for(&input.filename, None);
    let mut body = json!({
        "kind": if asset { "asset" } else { "media" },
        "filename": input.filename,
        "content_type": content_type,
        "size": "<Dateigröße in Bytes>",
        "part_size": crate::api::uploads::DEFAULT_PART_SIZE,
    });
    if let (true, Some(folder)) = (asset, input.folder_id) {
        body["folder_id"] = json!(folder);
    }
    let part = crate::api::uploads::DEFAULT_PART_SIZE;
    Ok(json!({
        "method": "POST",
        "url": format!("{base}/api/uploads"),
        "headers": { "Authorization": "Bearer <dein Token>", "Content-Type": "application/json" },
        "body": body,
        "steps": [
            format!("1. POST {base}/api/uploads mit dem JSON-Body → Sitzung mit id, part_size und part_count."),
            format!("2. Die Datei in Stücke von part_size Bytes ({} MiB, das letzte Stück ist der Rest) teilen und jedes als rohen Body \
                     senden: PUT {base}/api/uploads/<id>/parts/<n> (n ab 1, Reihenfolge egal, ein Teil darf wiederholt werden).",
                    part / 1024 / 1024),
            format!("3. Nach einem Fehler GET {base}/api/uploads/<id> → parts zeigt, welche Teile schon angekommen sind; nur die fehlenden erneut senden."),
            format!("4. POST {base}/api/uploads/<id>/complete → die Mediendatei bzw. das Asset (wie beim Einzel-Upload). DELETE {base}/api/uploads/<id> bricht ab."),
        ],
        "single_request": {
            "method": "POST",
            "url": single.to_string(),
            "headers": { "Authorization": "Bearer <dein Token>", "Content-Type": content_type },
        },
        "notes": "Empfohlen ist der Upload in Teilen: Jeder Request bleibt klein und kurz, so scheitern große Videos nicht an \
                  Proxy-Zeitlimits. Für kleine Dateien (wenige MB) reicht single_request: die Datei als rohen Request-Body senden \
                  (kein multipart). duration_ms, width und height gehören in den Sitzungs-Body bzw. als Query-Parameter an \
                  single_request. Die Antwort enthält die ID, die bei post.create/post.update als media_id dient.",
    }))
}

fn analytics_uri(channels: &[Uuid]) -> AppResult<axum::http::Uri> {
    let query: Vec<String> = channels.iter().map(|c| format!("channel_id={c}")).collect();
    format!("/api/analytics/overview?{}", query.join("&")).parse().map_err(AppError::internal)
}

// ---------- authorization checks (for proposals) ----------

fn id_of(v: &Value, key: &str) -> AppResult<Uuid> {
    v.get(key).and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok()).ok_or_else(|| AppError::Validation(format!("{key} fehlt")))
}

/// Author and *all* channels of a post the user can view (the same visibility rule as `GET /api/posts/:id`);
/// `404` otherwise, so nothing about invisible posts leaks.
async fn visible_post(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<(Uuid, Vec<Uuid>)> {
    let row: Option<(Uuid,)> = sqlx::query_as("select created_by from posts where id = $1").bind(id).fetch_optional(&state.db).await?;
    let (created_by,) = row.ok_or(AppError::NotFound)?;
    let channels: Vec<Uuid> = sqlx::query_as::<_, (Uuid,)>("select channel_id from post_targets where post_id = $1")
        .bind(id)
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .map(|(c,)| c)
        .collect();
    if crate::api::posts::visible_to(user, created_by, &channels) { Ok((created_by, channels)) } else { Err(AppError::NotFound) }
}

// Permission checks shared with the post handlers (own channel-less drafts: see `on_post`).
use crate::api::posts::{on_all, on_post};

fn forbid_unless(ok: bool) -> AppResult<()> {
    if ok { Ok(()) } else { Err(AppError::Forbidden) }
}

/// Post command needing `permission` on all channels of the post in `id`.
fn post_check(permission: &'static str) -> impl Fn(AppState, CurrentUser, Value) -> super::CheckFuture + Send + Sync + 'static {
    move |s, u, v| {
        Box::pin(async move {
            let (created_by, channels) = visible_post(&s, &u, id_of(&v, "id")?).await?;
            forbid_unless(on_post(&u, permission, created_by, &channels))
        })
    }
}

fn post_update_check(s: AppState, u: CurrentUser, v: Value) -> super::CheckFuture {
    Box::pin(async move {
        let (created_by, mut channels) = visible_post(&s, &u, id_of(&v, "id")?).await?;
        let new: Vec<Uuid> = v
            .get("targets")
            .and_then(Value::as_array)
            .map(|t| t.iter().filter_map(|t| t["channel_id"].as_str().and_then(|c| Uuid::parse_str(c).ok())).collect())
            .unwrap_or_default();
        if v.get("targets").is_some_and(|t| !t.is_null()) {
            forbid_unless(on_post(&u, "post.create", created_by, &new))?;
        }
        channels.extend(new);
        let own = created_by == u.id && on_post(&u, "post.edit.own", created_by, &channels);
        forbid_unless(own || on_all(&u, "post.edit.any", &channels))
    })
}

fn asset_delete_check(s: AppState, u: CurrentUser, v: Value) -> super::CheckFuture {
    Box::pin(async move {
        let row: Option<(Uuid,)> = sqlx::query_as("select uploaded_by from assets where id = $1").bind(id_of(&v, "id")?).fetch_optional(&s.db).await?;
        let (owner,) = row.ok_or(AppError::NotFound)?;
        forbid_unless(owner == u.id || u.grants.has_anywhere("asset.manage"))
    })
}

fn template_delete_check(s: AppState, u: CurrentUser, v: Value) -> super::CheckFuture {
    Box::pin(async move {
        u.grants.require_anywhere("post.create")?;
        let row: Option<(Uuid,)> = sqlx::query_as("select id from templates where id = $1").bind(id_of(&v, "id")?).fetch_optional(&s.db).await?;
        row.map(|_| ()).ok_or(AppError::NotFound)
    })
}

// ---------- catalog ----------

pub fn all() -> Vec<Command> {
    use Risk::*;
    vec![
        // posts
        command("post.list", "Posts auflisten", "Listet Posts, optional gefiltert nach Status, Kampagne, Titel und Zeitraum (höchstens 500).")
            .perm(&["post.view"])
            .scoped()
            .output::<Vec<schema::PostOut>>()
            .run(|s, u, i: PostListInput| async move { out(posts::list(State(s), u, Query(conv(i)?)).await?) }),
        command("post.get", "Post abrufen", "Liefert einen Post mit Video, Kanälen, Status und Plattform-Optionen.")
            .perm(&["post.view"])
            .scoped()
            .output::<schema::PostOut>()
            .run(|s, u, i: IdInput| async move { out(posts::get(State(s), u, Path(i.id)).await?) }),
        command("post.campaigns", "Kampagnen auflisten", "Listet alle Kampagnen mit der Zahl ihrer Posts.")
            .perm(&["post.view"])
            .scoped()
            .output::<Vec<schema::CampaignOut>>()
            .run(|s, u, _: NoInput| async move { out(posts::campaigns(State(s), u).await?) }),
        command(
            "calendar.list",
            "Kalender abrufen",
            "Alle Posts, die im Zeitraum geplant oder veröffentlicht sind (Redaktionskalender).",
        )
        .perm(&["post.view"])
        .scoped()
        .output::<Vec<schema::PostOut>>()
        .run(|s, u, i: CalendarInput| async move {
            if i.from > i.to {
                return Err(AppError::Validation("Der Beginn muss vor dem Ende liegen".into()));
            }
            out(posts::list(State(s), u, Query(conv(json!({ "from": i.from, "to": i.to }))?)).await?)
        }),
        command(
            "post.create",
            "Post anlegen",
            "Legt einen Entwurf an. Das Video vorher über POST /api/media hochladen (siehe media.upload_info) und als media_id angeben.",
        )
        .perm(&["post.create"])
        .scoped()
        .risk(Write)
        .output::<schema::PostOut>()
        .run(|s, u, i: PostCreateInput| async move {
            let (_, post) = posts::create(State(s), u, Json(conv(i)?)).await?;
            out(post)
        }),
        command(
            "post.update",
            "Post bearbeiten",
            "Ändert Titel, Beschreibung, Kampagne, Video, Cover oder Kanäle eines Entwurfs. Ein freigegebener Post wird dadurch \
             wieder zum Entwurf; für Agenten braucht das eine Freigabe.",
        )
        .perm(&["post.edit.own", "post.edit.any"])
        .scoped()
        .risk(Write)
        .gate_released_post()
        .authorize(post_update_check)
        .output::<schema::PostOut>()
        .run(|s, u, i: PostUpdateInput| async move {
            let id = i.id;
            out(posts::update(State(s), u, Path(id), Json(conv(i)?)).await?)
        }),
        command("post.duplicate", "Post duplizieren", "Legt eine Kopie des Posts als neuen Entwurf an (gleiches Video, gleiche Kanäle).")
            .perm(&["post.create"])
            .scoped()
            .risk(Write)
            .output::<schema::PostOut>()
            .run(|s, u, i: IdInput| duplicate(s, u, i.id)),
        command("post.submit", "Zur Freigabe einreichen", "Reicht einen Entwurf zur Freigabe ein.")
            .perm(&["post.submit"])
            .scoped()
            .risk(Write)
            .output::<schema::PostOut>()
            .run(|s, u, i: IdInput| async move { out(posts::submit(State(s), u, Path(i.id)).await?) }),
        command("post.approve", "Post freigeben", "Gibt einen Entwurf oder eingereichten Post frei.")
            .perm(&["post.approve"])
            .scoped()
            .risk(Publish)
            .authorize(post_check("post.approve"))
            .output::<schema::PostOut>()
            .run(|s, u, i: IdInput| async move { out(posts::approve(State(s), u, Path(i.id)).await?) }),
        command("post.reject", "Post ablehnen", "Lehnt einen eingereichten Post ab; er wird wieder zum Entwurf.")
            .perm(&["post.approve"])
            .scoped()
            .risk(Write)
            .output::<schema::PostOut>()
            .run(|s, u, i: RejectIn| async move {
                let id = i.id;
                out(posts::reject(State(s), u, Path(id), Some(Json(conv(i)?))).await?)
            }),
        command(
            "post.schedule",
            "Post planen",
            "Plant einen freigegebenen Post zum angegebenen Zeitpunkt auf allen seinen Kanälen.",
        )
        .perm(&["post.publish"])
        .scoped()
        .risk(Publish)
        .authorize(post_check("post.publish"))
        .output::<schema::PostOut>()
        .run(|s, u, i: ScheduleIn| async move {
            let id = i.id;
            out(posts::schedule(State(s), u, Path(id), Some(Json(conv(i)?))).await?)
        }),
        command("post.publish_now", "Sofort veröffentlichen", "Veröffentlicht einen freigegebenen Post sofort auf allen seinen Kanälen.")
            .perm(&["post.publish"])
            .scoped()
            .risk(Publish)
            .authorize(post_check("post.publish"))
            .output::<schema::PostOut>()
            .run(|s, u, i: IdInput| async move { out(posts::schedule(State(s), u, Path(i.id), None).await?) }),
        command("post.unschedule", "Planung aufheben", "Nimmt einen geplanten Post zurück, soweit er noch nicht veröffentlicht ist.")
            .perm(&["post.publish"])
            .scoped()
            .risk(Publish)
            .authorize(post_check("post.publish"))
            .output::<schema::PostOut>()
            .run(|s, u, i: IdInput| async move { out(posts::unschedule(State(s), u, Path(i.id)).await?) }),
        command("post.delete", "Post löschen", "Löscht einen Post endgültig (bei YouTube auch ein schon hochgeladenes, noch privates Video).")
            .perm(&["post.delete"])
            .scoped()
            .risk(Destructive)
            .authorize(post_check("post.delete"))
            .output::<schema::Ok>()
            .run(|s, u, i: IdInput| async move {
                posts::delete(State(s), u, Path(i.id)).await?;
                done()
            }),
        // channels
        command("channel.list", "Kanäle auflisten", "Listet die verbundenen Kanäle (YouTube, TikTok, Instagram) mit ihrem Verbindungsstatus.")
            .perm(&["channel.view"])
            .scoped()
            .output::<Vec<schema::StudioChannelOut>>()
            .run(|s, u, _: NoInput| async move { out(channels::studio_channels(State(s), u).await?) }),
        // media & assets
        command("media.get", "Mediendatei abrufen", "Metadaten einer hochgeladenen Mediendatei (Video, Cover, Untertitel).")
            .perm(&["post.view", "post.create"])
            .scoped()
            .output::<schema::MediaDetailOut>()
            .run(|s, u, i: IdInput| media_get(s, u, i.id)),
        command(
            "media.upload_info",
            "Upload vorbereiten",
            "Beschreibt, wie eine Datei hochgeladen wird (Dateien gehen nicht über Befehle, sondern direkt an den Hub).",
        )
        .perm(&["post.create", "asset.upload"])
        .scoped()
        .output::<schema::UploadInfo>()
        .run(|s, u, i: MediaUploadIn| async move { upload_info(&s, &u, i) }),
        command("asset.list", "Assets auflisten", "Listet Dateien der Asset-Bibliothek, optional nach Ordner, Art oder Suchbegriff.")
            .perm(&["asset.view"])
            .scoped()
            .output::<Vec<schema::AssetOut>>()
            .run(|s, u, i: AssetListIn| async move { out(assets::list(State(s), u, Query(conv(i)?)).await?) }),
        command("asset.folders", "Asset-Ordner auflisten", "Listet die Ordner der Asset-Bibliothek.")
            .perm(&["asset.view"])
            .scoped()
            .output::<Vec<schema::FolderOut>>()
            .run(|s, u, _: NoInput| async move { out(assets::list_folders(State(s), u).await?) }),
        command("asset.update", "Asset bearbeiten", "Ändert Name, Ordner, Tags oder Lizenz-Notiz eines Assets.")
            .perm(&["asset.upload", "asset.manage"])
            .scoped()
            .risk(Write)
            .output::<schema::AssetOut>()
            .run(|s, u, i: AssetUpdateIn| async move {
                let id = i.id;
                out(assets::update(State(s), u, Path(id), Json(conv(i)?)).await?)
            }),
        command("asset.delete", "Asset löschen", "Löscht ein Asset endgültig.")
            .perm(&["asset.upload", "asset.manage"])
            .scoped()
            .risk(Destructive)
            .authorize(asset_delete_check)
            .output::<schema::Ok>()
            .run(|s, u, i: IdInput| async move {
                assets::delete(State(s), u, Path(i.id)).await?;
                done()
            }),
        // templates
        command("template.list", "Vorlagen auflisten", "Listet Textbausteine und Hashtag-Sets.")
            .perm(&["post.view"])
            .scoped()
            .output::<Vec<schema::TemplateOut>>()
            .run(|s, u, _: NoInput| async move { out(templates::list(State(s), u).await?) }),
        command("template.create", "Vorlage anlegen", "Legt einen Textbaustein oder ein Hashtag-Set an.")
            .perm(&["post.create"])
            .scoped()
            .risk(Write)
            .output::<schema::TemplateOut>()
            .run(|s, u, i: TemplateCreateIn| async move {
                let (_, t) = templates::create(State(s), u, Json(conv(i)?)).await?;
                out(t)
            }),
        command("template.update", "Vorlage bearbeiten", "Ändert Name oder Text einer Vorlage.")
            .perm(&["post.create"])
            .scoped()
            .risk(Write)
            .output::<schema::TemplateOut>()
            .run(|s, u, i: TemplateUpdateIn| async move {
                let id = i.id;
                out(templates::update(State(s), u, Path(id), Json(conv(i)?)).await?)
            }),
        command("template.delete", "Vorlage löschen", "Löscht eine Vorlage.")
            .perm(&["post.create"])
            .scoped()
            .risk(Destructive)
            .authorize(template_delete_check)
            .output::<schema::Ok>()
            .run(|s, u, i: IdInput| async move {
                templates::delete(State(s), u, Path(i.id)).await?;
                done()
            }),
        // analytics
        command(
            "analytics.summary",
            "Analytics-Übersicht",
            "Kennzahlen im Zeitraum (Standard: letzte 28 Tage) mit Vergleich zum Vorzeitraum, nach Plattform, pro Tag und Top-Posts.",
        )
        .perm(&["analytics.view"])
        .scoped()
        .output::<schema::Overview>()
        .run(|s, u, i: AnalyticsIn| async move {
            let uri = analytics_uri(&i.channel_ids)?;
            out(analytics::overview(State(s), u, Query(conv(i)?), uri).await?)
        }),
        command("analytics.post", "Analytics eines Posts", "Kennzahlen eines Posts je Kanal: aktueller Stand und Verlauf.")
            .perm(&["analytics.view"])
            .scoped()
            .output::<schema::PostAnalytics>()
            .run(|s, u, i: IdInput| async move { out(analytics::post(State(s), u, Path(i.id)).await?) }),
        command("analytics.channel", "Analytics eines Kanals", "Kennzahlen eines einzelnen Kanals im Zeitraum (Standard: letzte 28 Tage).")
            .perm(&["analytics.view"])
            .scoped()
            .output::<schema::Overview>()
            .run(|s, u, i: ChannelAnalyticsIn| async move {
                u.grants.require_on("analytics.view", i.channel_id)?;
                let uri = analytics_uri(&[i.channel_id])?;
                out(analytics::overview(State(s), u, Query(conv(i)?), uri).await?)
            }),
        // system
        command("system.status", "Systemstatus", "Version, Speicherbelegung und Warteschlange des Hubs.")
            .perm(&["admin.access", "audit.view"])
            .all()
            .output::<schema::SystemOut>()
            .run(|s, u, _: NoInput| async move { out(system::system(State(s), u).await?) }),
        // proposals
        command(
            "proposal.list",
            "Vorschläge auflisten",
            "Listet Vorschläge, die auf eine Freigabe warten oder entschieden sind. Agenten sehen nur ihre eigenen.",
        )
        .output::<Vec<Proposal>>()
        .run(|s, u, i: proposals::ListQuery| async move {
            serde_json::to_value(proposals::list_for(&s, &u, i).await?).map_err(AppError::internal)
        }),
        command("proposal.get", "Vorschlag abrufen", "Liefert einen Vorschlag mit Status, Entscheidung und Ergebnis.")
            .output::<Proposal>()
            .run(|s, u, i: IdInput| async move { serde_json::to_value(proposals::get_for(&s, &u, i.id).await?).map_err(AppError::internal) }),
        command("proposal.approve", "Vorschlag freigeben", "Führt den vorgeschlagenen Befehl mit deinen Rechten aus.")
            .human_only()
            .risk(Write)
            .output::<Proposal>()
            .run(|s, u, i: DecisionIn| async move {
                serde_json::to_value(proposals::approve_for(&s, u, i.id, i.note).await?).map_err(AppError::internal)
            }),
        command("proposal.reject", "Vorschlag ablehnen", "Lehnt einen Vorschlag ab; der Befehl wird nicht ausgeführt.")
            .human_only()
            .risk(Write)
            .output::<Proposal>()
            .run(|s, u, i: DecisionIn| async move {
                serde_json::to_value(proposals::reject_for(&s, u, i.id, i.note).await?).map_err(AppError::internal)
            }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_schemas_are_objects() {
        let all = all();
        let mut names: Vec<&str> = all.iter().map(|c| c.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all.len());
        for c in &all {
            assert_eq!(c.input_schema["type"], "object", "{}", c.name);
            assert!(c.name.chars().all(|ch| ch.is_ascii_lowercase() || ch == '.' || ch == '_'), "{}", c.name);
        }
    }

    #[test]
    fn every_gated_command_has_an_authorization_check() {
        for c in all() {
            if c.approval() != "never" {
                assert!(c.has_check(), "{} can become a proposal but has no authorization check", c.name);
            }
        }
    }

    #[test]
    fn update_keeps_null_apart_from_absent() {
        let i: PostUpdateInput = serde_json::from_value(json!({ "id": Uuid::nil(), "campaign": null, "title": "x" })).unwrap();
        let v = serde_json::to_value(&i).unwrap();
        assert_eq!(v, json!({ "title": "x", "campaign": null }));
    }
}
