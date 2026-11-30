//! Posts and their per-channel targets: drafting, review, approval, scheduling and post-publish actions.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::media::{self, MEDIA_COLUMNS, Media};
use super::{ChannelRef, UserRef, trimmed};
use crate::audit;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::platforms::{self, Platform};
use crate::scheduler::refresh_post_status;
use crate::state::AppState;

#[derive(Serialize)]
pub struct Target {
    id: Uuid,
    channel: ChannelRef,
    options: Value,
    scheduled_at: Option<DateTime<Utc>>,
    status: String,
    remote_id: Option<String>,
    remote_url: Option<String>,
    error: Option<String>,
    published_at: Option<DateTime<Utc>>,
    /// Result of the automatic first comment (`{ status: 'pending' | 'done' | 'failed', comment_id?, error? }`).
    first_comment: Option<Value>,
    /// The target's own file (e.g. a render for this platform's preset); null = it publishes the post's video.
    media_id: Option<Uuid>,
    /// The file this target publishes: its own file, else the post's video.
    media: Option<Media>,
}

/// One entry of a gallery post (or the images of a community post), in order.
#[derive(Serialize)]
pub struct MediaItem {
    #[serde(flatten)]
    media: Media,
    alt_text: String,
}

#[derive(Serialize)]
pub struct Post {
    id: Uuid,
    title: String,
    description: String,
    campaign: Option<String>,
    status: String,
    kind: String,
    media: Option<Media>,
    media_items: Vec<MediaItem>,
    cover: Option<Value>,
    scheduled_at: Option<DateTime<Utc>>,
    created_by: UserRef,
    approved_by: Option<UserRef>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    targets: Vec<Target>,
    #[serde(flatten)]
    collab: super::collab::PostCollab,
}

#[derive(sqlx::FromRow)]
struct PostRow {
    id: Uuid,
    title: String,
    description: String,
    campaign: Option<String>,
    status: String,
    kind: String,
    media_id: Option<Uuid>,
    cover: Option<Value>,
    scheduled_at: Option<DateTime<Utc>>,
    created_by: Uuid,
    approved_by: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct TargetRow {
    id: Uuid,
    post_id: Uuid,
    channel_id: Uuid,
    platform: String,
    display_name: String,
    options: Value,
    scheduled_at: Option<DateTime<Utc>>,
    status: String,
    remote_id: Option<String>,
    remote_url: Option<String>,
    error: Option<String>,
    published_at: Option<DateTime<Utc>>,
    first_comment: Option<Value>,
    media_id: Option<Uuid>,
}

const POST_COLUMNS: &str =
    "p.id, p.title, p.description, p.campaign, p.status, p.kind, p.media_id, p.cover, p.scheduled_at, p.created_by, p.approved_by, p.created_at, p.updated_at";

async fn assemble(state: &AppState, rows: Vec<PostRow>) -> AppResult<Vec<Post>> {
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let targets: Vec<TargetRow> = sqlx::query_as(
        "select t.id, t.post_id, t.channel_id, c.platform, c.display_name, t.options, t.scheduled_at, t.status,
                t.remote_id, t.remote_url, t.error, t.published_at, t.progress -> 'first_comment' as first_comment, t.media_id
         from post_targets t join channels c on c.id = t.channel_id
         where t.post_id = any($1) order by c.platform",
    )
    .bind(&ids)
    .fetch_all(&state.db)
    .await?;
    let items: Vec<(Uuid, Uuid, String)> =
        sqlx::query_as("select post_id, media_id, alt_text from post_media_items where post_id = any($1) order by post_id, position")
            .bind(&ids)
            .fetch_all(&state.db)
            .await?;
    let mut media_ids: Vec<Uuid> = rows.iter().filter_map(|r| r.media_id).collect();
    media_ids.extend(items.iter().map(|(_, m, _)| *m));
    media_ids.extend(targets.iter().filter_map(|t| t.media_id));
    let media: Vec<Media> = sqlx::query_as(sqlx::AssertSqlSafe(format!("select {MEDIA_COLUMNS} from media where id = any($1)")))
        .bind(&media_ids)
        .fetch_all(&state.db)
        .await?;
    let user_ids: Vec<Uuid> = rows.iter().flat_map(|r| [Some(r.created_by), r.approved_by]).flatten().collect();
    let users: Vec<UserRef> = sqlx::query_as("select id, name, email from users where id = any($1)").bind(&user_ids).fetch_all(&state.db).await?;

    let media: HashMap<Uuid, Media> = media.into_iter().map(|m| (m.id, m)).collect();
    let post_video: HashMap<Uuid, Option<Uuid>> = rows.iter().map(|r| (r.id, r.media_id)).collect();
    let mut by_post: HashMap<Uuid, Vec<Target>> = HashMap::new();
    for t in targets {
        let effective = t.media_id.or_else(|| post_video.get(&t.post_id).copied().flatten());
        by_post.entry(t.post_id).or_default().push(Target {
            id: t.id,
            channel: ChannelRef { id: t.channel_id, platform: t.platform, display_name: t.display_name },
            options: t.options,
            scheduled_at: t.scheduled_at,
            status: t.status,
            remote_id: t.remote_id,
            remote_url: t.remote_url,
            error: t.error,
            published_at: t.published_at,
            first_comment: t.first_comment,
            media_id: t.media_id,
            media: effective.and_then(|m| media.get(&m).cloned()),
        });
    }
    let users: HashMap<Uuid, UserRef> = users.into_iter().map(|u| (u.id, u)).collect();
    let mut items_by_post: HashMap<Uuid, Vec<MediaItem>> = HashMap::new();
    for (post_id, media_id, alt_text) in items {
        if let Some(m) = media.get(&media_id) {
            items_by_post.entry(post_id).or_default().push(MediaItem { media: m.clone(), alt_text });
        }
    }
    let mut collab = super::collab::extras(&state.db, &ids).await?;
    let unknown = |id: Uuid| UserRef { id, name: "Unbekannt".into(), email: String::new() };
    Ok(rows
        .into_iter()
        .map(|r| Post {
            id: r.id,
            title: r.title,
            description: r.description,
            campaign: r.campaign,
            status: r.status,
            kind: r.kind,
            media: r.media_id.and_then(|m| media.get(&m).cloned()),
            media_items: items_by_post.remove(&r.id).unwrap_or_default(),
            cover: r.cover,
            scheduled_at: r.scheduled_at,
            created_by: users.get(&r.created_by).cloned().unwrap_or_else(|| unknown(r.created_by)),
            approved_by: r.approved_by.map(|a| users.get(&a).cloned().unwrap_or_else(|| unknown(a))),
            created_at: r.created_at,
            updated_at: r.updated_at,
            targets: by_post.remove(&r.id).unwrap_or_default(),
            collab: collab.remove(&r.id).unwrap_or_default(),
        })
        .collect())
}

async fn load(state: &AppState, id: Uuid) -> AppResult<Post> {
    let rows: Vec<PostRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("select {POST_COLUMNS} from posts p where p.id = $1")))
        .bind(id)
        .fetch_all(&state.db)
        .await?;
    let mut post = assemble(state, rows).await?.into_iter().next().ok_or(AppError::NotFound)?;
    post.collab.project = Some(super::collab::project(&state.db, id).await?);
    Ok(post)
}

fn channels_of(post: &Post) -> Vec<Uuid> {
    post.targets.iter().map(|t| t.channel.id).collect()
}

/// The permission holds for every channel of the post (globally when it has none).
pub(crate) fn on_all(user: &CurrentUser, permission: &str, channels: &[Uuid]) -> bool {
    if channels.is_empty() { user.grants.has(permission) } else { channels.iter().all(|c| user.grants.has_on(permission, *c)) }
}

/// Permissions an author uses on their own draft before it has a channel.
const OWN_DRAFT_PERMISSIONS: [&str; 3] = ["post.create", "post.edit.own", "post.submit"];

/// Like [`on_all`] for an existing post. The author's own channel-less draft (the Studio's "Neuer Post" creates the
/// draft before a channel is chosen) only needs the owner-type permissions on some channel, as creating it did;
/// everything else on a channel-less post (delete, approve, edit.any, someone else's draft) still needs the global
/// grant.
pub(crate) fn on_post(user: &CurrentUser, permission: &str, created_by: Uuid, channels: &[Uuid]) -> bool {
    if channels.is_empty() && created_by == user.id && OWN_DRAFT_PERMISSIONS.contains(&permission) {
        return user.grants.has_anywhere(permission);
    }
    on_all(user, permission, channels)
}

/// The visibility rule of a post from its author and channels (shared with comments and commands).
pub(crate) fn visible_to(user: &CurrentUser, created_by: Uuid, channels: &[Uuid]) -> bool {
    user.grants.has("post.view")
        || channels.iter().any(|c| user.grants.has_on("post.view", *c))
        // Channel-scoped users create channel-less drafts too (the Studio's "Neuer Post"); they keep seeing their own.
        || (channels.is_empty() && created_by == user.id && user.grants.has_anywhere("post.view"))
}

fn require_all(user: &CurrentUser, permission: &str, channels: &[Uuid]) -> AppResult<()> {
    if on_all(user, permission, channels) { Ok(()) } else { Err(AppError::Forbidden) }
}

fn can_view(user: &CurrentUser, post: &Post) -> bool {
    visible_to(user, post.created_by.id, &channels_of(post))
}

async fn load_visible(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<Post> {
    let post = load(state, id).await?;
    if can_view(user, &post) { Ok(post) } else { Err(AppError::NotFound) }
}

/// What the user gets to see of a post: someone with `post.view` only on some channels sees only those targets.
fn redact(user: &CurrentUser, mut post: Post) -> Post {
    if !user.grants.has("post.view") {
        post.targets.retain(|t| user.grants.has_on("post.view", t.channel.id));
    }
    post
}

async fn respond(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<Json<Post>> {
    Ok(Json(redact(user, load(state, id).await?)))
}

type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

/// Locks the post row for the rest of the transaction, so concurrent workflow actions on the same post are
/// serialized; the post must be (re)loaded after this to see the current state.
async fn lock_post(tx: &mut Tx<'_>, id: Uuid) -> AppResult<()> {
    let row: Option<(Uuid,)> = sqlx::query_as("select id from posts where id = $1 for update").bind(id).fetch_optional(&mut **tx).await?;
    row.map(|_| ()).ok_or(AppError::NotFound)
}

fn changed_meanwhile() -> AppError {
    AppError::Conflict("Der Post wurde inzwischen geändert – bitte neu laden".into())
}

// ---------- list / read ----------

#[derive(Deserialize)]
pub struct ListQuery {
    status: Option<String>,
    campaign: Option<String>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    q: Option<String>,
}

pub async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<Post>>> {
    user.grants.require_anywhere("post.view")?;
    let rows: Vec<PostRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "select {POST_COLUMNS} from posts p
         where ($1::text is null or p.status = $1)
           and ($2::text is null or p.campaign = $2)
           and ($3::text is null or p.title ilike '%' || $3 || '%')
           and (($4::timestamptz is null and $5::timestamptz is null) or
                coalesce((select min(coalesce(t.published_at, t.scheduled_at, p.scheduled_at)) from post_targets t where t.post_id = p.id),
                         p.scheduled_at) between coalesce($4, '-infinity') and coalesce($5, 'infinity'))
         order by coalesce(p.scheduled_at, p.updated_at) desc
         limit 500"
    )))
    .bind(q.status)
    .bind(q.campaign)
    .bind(q.q.filter(|s| !s.trim().is_empty()).map(|s| s.replace(['%', '_'], "")))
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.db)
    .await?;
    let posts = assemble(&state, rows).await?;
    Ok(Json(posts.into_iter().filter(|p| can_view(&user, p)).map(|p| redact(&user, p)).collect()))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Campaign {
    name: String,
    count: i64,
}

pub async fn campaigns(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Campaign>>> {
    user.grants.require_anywhere("post.view")?;
    // Only count posts the caller can see: everything with global post.view, else posts with a visible channel.
    let visible: Vec<Uuid> = sqlx::query_as::<_, (Uuid,)>("select id from channels")
        .fetch_all(&state.db)
        .await?
        .into_iter()
        .map(|(id,)| id)
        .filter(|id| user.grants.has_on("post.view", *id))
        .collect();
    let rows: Vec<Campaign> = sqlx::query_as(
        "select campaign as name, count(*) as count from posts p
         where campaign is not null
           and ($1 or exists (select 1 from post_targets t where t.post_id = p.id and t.channel_id = any($2)))
         group by campaign order by campaign",
    )
    .bind(user.grants.has("post.view"))
    .bind(&visible)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn get(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Post>> {
    Ok(Json(redact(&user, load_visible(&state, &user, id).await?)))
}

// ---------- create / update ----------

#[derive(Deserialize)]
pub struct TargetInput {
    channel_id: Uuid,
    #[serde(default)]
    options: Value,
    scheduled_at: Option<DateTime<Utc>>,
    /// The target's own video. Absent = keep the target's current file (unless the post's video changes),
    /// null = use the post's video.
    #[serde(default, deserialize_with = "double_option")]
    media_id: Option<Option<Uuid>>,
}

impl TargetInput {
    /// The target's own video, when the input names one.
    fn own_media(&self) -> Option<Uuid> {
        self.media_id.flatten()
    }
}

#[derive(Deserialize)]
pub struct MediaItemInput {
    media_id: Uuid,
    #[serde(default)]
    alt_text: String,
}

#[derive(Deserialize)]
pub struct PostInput {
    title: Option<String>,
    description: Option<String>,
    kind: Option<String>,
    media_items: Option<Vec<MediaItemInput>>,
    #[serde(default, deserialize_with = "double_option")]
    campaign: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    media_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "double_option")]
    cover: Option<Option<Value>>,
    #[serde(default, deserialize_with = "double_option")]
    scheduled_at: Option<Option<DateTime<Utc>>>,
    targets: Option<Vec<TargetInput>>,
    #[serde(flatten)]
    collab: super::collab::PostCollabInput,
}

/// Distinguishes "field absent" (None) from "field set to null" (Some(None)).
fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

async fn channel_platforms(state: &AppState, ids: &[Uuid]) -> AppResult<HashMap<Uuid, Platform>> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as("select id, platform from channels where id = any($1) and disconnected_at is null")
        .bind(ids)
        .fetch_all(&state.db)
        .await?;
    let map: HashMap<Uuid, Platform> = rows.into_iter().map(|(id, p)| Ok((id, Platform::parse(&p)?))).collect::<AppResult<_>>()?;
    if ids.iter().any(|id| !map.contains_key(id)) {
        return Err(AppError::Validation("Ein ausgewählter Kanal ist nicht (mehr) verbunden".into()));
    }
    Ok(map)
}

#[derive(Clone, Copy)]
enum MediaRole {
    Video,
    Cover,
    Caption,
    /// Gallery / community post entry: image or video.
    Item,
}

pub const POST_KINDS: [&str; 3] = ["video", "gallery", "youtube_community"];
/// Instagram carousels take up to 20 items, TikTok photo posts up to 35; this is the overall cap.
const MAX_ITEMS: usize = 35;

const MAX_COVER_BYTES: i64 = 2 * 1024 * 1024;
const MAX_CAPTION_BYTES: i64 = 1024 * 1024;

/// A media file a post refers to must exist, have the right type and size for its role, and belong to the
/// caller: uploaded by them or already used by a post they can see (no borrowing other people's media ids).
async fn check_media(state: &AppState, user: &CurrentUser, id: Uuid, role: MediaRole) -> AppResult<()> {
    let what = match role {
        MediaRole::Video => "Video",
        MediaRole::Cover => "Cover-Bild",
        MediaRole::Caption => "Untertitel",
        MediaRole::Item => "Bild oder Video",
    };
    let row: Option<(String, i64, Option<Uuid>)> =
        sqlx::query_as("select content_type, size, uploaded_by from media where id = $1 and deleted_at is null")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let (content_type, size, owner) = row.ok_or_else(|| AppError::Validation(format!("{what} nicht gefunden")))?;
    if owner != Some(user.id) && !media::viewable_via_post(state, user, id).await? {
        return Err(AppError::Forbidden);
    }
    let ct = media::essence(&content_type);
    match role {
        MediaRole::Video if ct.starts_with("video/") => Ok(()),
        MediaRole::Video => Err(AppError::Validation("Die Datei ist kein Video".into())),
        MediaRole::Cover if !["image/jpeg", "image/png", "image/webp"].contains(&ct.as_str()) => {
            Err(AppError::Validation("Das Cover muss ein JPEG-, PNG- oder WebP-Bild sein".into()))
        }
        MediaRole::Cover if size > MAX_COVER_BYTES => Err(AppError::Validation("Das Cover-Bild darf höchstens 2 MB groß sein".into())),
        MediaRole::Caption if !["text/vtt", "application/x-subrip"].contains(&ct.as_str()) => {
            Err(AppError::Validation("Untertitel müssen .vtt- oder .srt-Dateien sein".into()))
        }
        MediaRole::Caption if size > MAX_CAPTION_BYTES => Err(AppError::Validation("Untertitel dürfen höchstens 1 MB groß sein".into())),
        MediaRole::Item if ct.starts_with("video/") || ct.starts_with("image/") => Ok(()),
        MediaRole::Item => Err(AppError::Validation("Ein Galerie-Eintrag muss ein Bild oder Video sein".into())),
        MediaRole::Cover | MediaRole::Caption => Ok(()),
    }
}

fn cover_media(cover: &Value) -> Option<Uuid> {
    if cover["kind"] != "image" {
        return None;
    }
    cover["media_id"].as_str().and_then(|m| Uuid::parse_str(m).ok())
}

fn caption_media(options: &Value) -> Vec<Uuid> {
    options
        .get("captions")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|c| c["media_id"].as_str()).filter_map(|m| Uuid::parse_str(m).ok()).collect())
        .unwrap_or_default()
}

/// Checks every media file referenced by video, the targets' own videos, gallery items, cover and the targets'
/// captions.
async fn check_references<'a>(
    state: &AppState,
    user: &CurrentUser,
    video: Option<Uuid>,
    target_videos: &[Uuid],
    items: &[Uuid],
    cover: Option<&Value>,
    target_options: impl IntoIterator<Item = &'a Value>,
) -> AppResult<()> {
    for m in video.iter().chain(target_videos) {
        check_media(state, user, *m, MediaRole::Video).await?;
    }
    if items.len() > MAX_ITEMS {
        return Err(AppError::Validation(format!("Höchstens {MAX_ITEMS} Bilder oder Videos pro Post")));
    }
    for m in items {
        check_media(state, user, *m, MediaRole::Item).await?;
    }
    if let Some(c) = cover {
        validate_cover(c)?;
        if let Some(m) = cover_media(c) {
            check_media(state, user, m, MediaRole::Cover).await?;
        }
    }
    let captions: Vec<Uuid> = target_options.into_iter().flat_map(caption_media).collect();
    for m in captions {
        check_media(state, user, m, MediaRole::Caption).await?;
    }
    Ok(())
}

fn validate_cover(cover: &Value) -> AppResult<()> {
    match cover["kind"].as_str() {
        Some("frame") if cover["time_ms"].as_i64().is_some_and(|t| t >= 0) => Ok(()),
        Some("image") if cover["media_id"].as_str().is_some_and(|m| Uuid::parse_str(m).is_ok()) => Ok(()),
        _ => Err(AppError::Validation("Ungültiges Cover".into())),
    }
}

fn parse_kind(kind: Option<&str>) -> AppResult<Option<String>> {
    match kind {
        None => Ok(None),
        Some(k) if POST_KINDS.contains(&k) => Ok(Some(k.to_owned())),
        Some(_) => Err(AppError::Validation("Unbekannte Post-Art".into())),
    }
}

async fn write_items(tx: &mut Tx<'_>, post_id: Uuid, items: &[MediaItemInput]) -> AppResult<()> {
    sqlx::query("delete from post_media_items where post_id = $1").bind(post_id).execute(&mut **tx).await?;
    for (i, item) in items.iter().enumerate() {
        if item.alt_text.chars().count() > 1000 {
            return Err(AppError::Validation("Der Alternativtext darf höchstens 1.000 Zeichen haben".into()));
        }
        sqlx::query("insert into post_media_items (post_id, position, media_id, alt_text) values ($1, $2, $3, $4)")
            .bind(post_id)
            .bind(i as i32)
            .bind(item.media_id)
            .bind(item.alt_text.trim())
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// Replaces the post's targets. A target whose input has no `media_id` keeps the own file it had so far,
/// unless `keep_media` is false (the post's video changed, so renders of the old video no longer fit).
async fn write_targets(state: &AppState, tx: &mut Tx<'_>, post_id: Uuid, targets: &[TargetInput], keep_media: bool) -> AppResult<()> {
    let previous: HashMap<Uuid, Option<Uuid>> =
        sqlx::query_as::<_, (Uuid, Option<Uuid>)>("select channel_id, media_id from post_targets where post_id = $1")
            .bind(post_id)
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .collect();
    sqlx::query("delete from post_targets where post_id = $1").bind(post_id).execute(&mut **tx).await?;
    let ids: Vec<Uuid> = targets.iter().map(|t| t.channel_id).collect();
    let platforms = channel_platforms(state, &ids).await?;
    for t in targets {
        let options = normalize_options(platforms[&t.channel_id], &t.options)?;
        let media_id = match t.media_id {
            Some(m) => m,
            None if keep_media => previous.get(&t.channel_id).copied().flatten(),
            None => None,
        };
        sqlx::query("insert into post_targets (post_id, channel_id, options, scheduled_at, media_id) values ($1, $2, $3, $4, $5)")
            .bind(post_id)
            .bind(t.channel_id)
            .bind(options)
            .bind(t.scheduled_at)
            .bind(media_id)
            .execute(&mut **tx)
            .await
            .map_err(|e| match AppError::from(e) {
                AppError::Conflict(_) => AppError::Validation("Jeder Kanal darf nur einmal vorkommen".into()),
                other => other,
            })?;
    }
    Ok(())
}

pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(input): Json<PostInput>) -> AppResult<(StatusCode, Json<Post>)> {
    let targets = input.targets.unwrap_or_default();
    let channels: Vec<Uuid> = targets.iter().map(|t| t.channel_id).collect();
    if channels.is_empty() {
        user.grants.require_anywhere("post.create")?;
    } else {
        require_all(&user, "post.create", &channels)?;
    }
    let title = trimmed(input.title.as_deref().unwrap_or(""), "Titel", 200)?;
    let description = input.description.unwrap_or_default();
    let media_id = input.media_id.flatten();
    let cover = input.cover.flatten();
    let kind = parse_kind(input.kind.as_deref())?.unwrap_or_else(|| "video".into());
    let items = input.media_items.unwrap_or_default();
    let item_ids: Vec<Uuid> = items.iter().map(|i| i.media_id).collect();
    let target_videos: Vec<Uuid> = targets.iter().filter_map(TargetInput::own_media).collect();
    check_references(&state, &user, media_id, &target_videos, &item_ids, cover.as_ref(), targets.iter().map(|t| &t.options)).await?;
    let campaign = input.campaign.flatten().map(|c| c.trim().to_owned()).filter(|c| !c.is_empty());
    input.collab.validate(&state, &user).await?;

    let mut tx = state.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into posts (title, description, campaign, media_id, cover, scheduled_at, created_by, kind)
         values ($1, $2, $3, $4, $5, $6, $7, $8) returning id",
    )
    .bind(&title)
    .bind(&description)
    .bind(&campaign)
    .bind(media_id)
    .bind(&cover)
    .bind(input.scheduled_at.flatten())
    .bind(user.id)
    .bind(&kind)
    .fetch_one(&mut *tx)
    .await?;
    write_items(&mut tx, id, &items).await?;
    write_targets(&state, &mut tx, id, &targets, false).await?;
    input.collab.apply(&mut tx, id).await?;
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "post.create", Some(title), json!({ "post_id": id })).await;
    Ok((StatusCode::CREATED, respond(&state, &user, id).await?))
}

fn require_edit(user: &CurrentUser, post: &Post, channels: &[Uuid]) -> AppResult<()> {
    let own = post.created_by.id == user.id && on_post(user, "post.edit.own", post.created_by.id, channels);
    if own || on_all(user, "post.edit.any", channels) { Ok(()) } else { Err(AppError::Forbidden) }
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<PostInput>,
) -> AppResult<Json<Post>> {
    let mut tx = state.db.begin().await?;
    lock_post(&mut tx, id).await?;
    let post = load_visible(&state, &user, id).await?;
    let mut channels = channels_of(&post);
    if let Some(t) = &input.targets {
        channels.extend(t.iter().map(|t| t.channel_id));
    }
    require_edit(&user, &post, &channels)?;
    if !["draft", "in_review", "approved"].contains(&post.status.as_str()) {
        return Err(AppError::Conflict("Geplante oder veröffentlichte Posts können nicht mehr bearbeitet werden".into()));
    }
    if let Some(t) = &input.targets {
        let new: Vec<Uuid> = t.iter().map(|t| t.channel_id).collect();
        if !on_post(&user, "post.create", post.created_by.id, &new) {
            return Err(AppError::Forbidden);
        }
    }
    let title = input.title.as_deref().map(|t| trimmed(t, "Titel", 200)).transpose()?;
    let kind = parse_kind(input.kind.as_deref())?;
    let item_ids: Vec<Uuid> = input.media_items.iter().flatten().map(|i| i.media_id).collect();
    let target_videos: Vec<Uuid> = input.targets.iter().flatten().filter_map(TargetInput::own_media).collect();
    check_references(
        &state,
        &user,
        input.media_id.flatten(),
        &target_videos,
        &item_ids,
        input.cover.as_ref().and_then(Option::as_ref),
        input.targets.iter().flatten().map(|t| &t.options),
    )
    .await?;
    let campaign = input.campaign.map(|c| c.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()));
    input.collab.validate(&state, &user).await?;

    let updated = sqlx::query(
        "update posts set
           title = coalesce($2, title),
           description = coalesce($3, description),
           campaign = case when $4 then $5 else campaign end,
           media_id = case when $6 then $7 else media_id end,
           cover = case when $8 then $9 else cover end,
           scheduled_at = case when $10 then $11 else scheduled_at end,
           kind = coalesce($12, kind),
           status = case when status = 'approved' then 'draft' else status end,
           approved_by = case when status = 'approved' then null else approved_by end,
           updated_at = now()
         where id = $1 and status in ('draft', 'in_review', 'approved')",
    )
    .bind(id)
    .bind(&title)
    .bind(&input.description)
    .bind(campaign.is_some())
    .bind(campaign.flatten())
    .bind(input.media_id.is_some())
    .bind(input.media_id.flatten())
    .bind(input.cover.is_some())
    .bind(input.cover.flatten())
    .bind(input.scheduled_at.is_some())
    .bind(input.scheduled_at.flatten())
    .bind(&kind)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(changed_meanwhile());
    }
    if let Some(items) = &input.media_items {
        write_items(&mut tx, id, items).await?;
    }
    // The targets' own files are renders of the post's video: a different post video makes them stale.
    let video_changed = input.media_id.is_some_and(|m| m != post.media.as_ref().map(|m| m.id));
    if let Some(targets) = &input.targets {
        write_targets(&state, &mut tx, id, targets, !video_changed).await?;
    } else if video_changed {
        sqlx::query("update post_targets set media_id = null where post_id = $1").bind(id).execute(&mut *tx).await?;
    }
    input.collab.apply(&mut tx, id).await?;
    tx.commit().await?;
    respond(&state, &user, id).await
}

pub async fn delete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    lock_post(&mut tx, id).await?;
    let post = load_visible(&state, &user, id).await?;
    require_all(&user, "post.delete", &channels_of(&post))?;
    if post.targets.iter().any(|t| t.status == "uploading" || t.status == "processing") {
        return Err(AppError::Conflict("Der Post wird gerade veröffentlicht – bitte warten".into()));
    }
    // Queued jobs go away; one the scheduler is running right now makes this a 409.
    let targets: Vec<Uuid> = post.targets.iter().map(|t| t.id).collect();
    stop_jobs(&mut tx, &targets).await?;
    // Videos already uploaded to YouTube (private, released later via publishAt) would otherwise still go live.
    for t in post.targets.iter().filter(|t| youtube_uploaded(t)) {
        delete_youtube_video(&state, t).await?;
    }
    sqlx::query("delete from posts where id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "post.delete", Some(post.title), json!({ "post_id": id })).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- workflow ----------

/// Moves the post to `status` only if it is still in one of the `expected` states (409 otherwise), so two
/// concurrent requests cannot both pass the status check.
async fn set_status(state: &AppState, id: Uuid, expected: &[&str], status: &str, approved_by: Option<Option<Uuid>>) -> AppResult<()> {
    let r = sqlx::query(
        "update posts set status = $2, approved_by = case when $3 then $4 else approved_by end, updated_at = now()
         where id = $1 and status = any($5)",
    )
    .bind(id)
    .bind(status)
    .bind(approved_by.is_some())
    .bind(approved_by.flatten())
    .bind(expected)
    .execute(&state.db)
    .await?;
    if r.rows_affected() == 0 { Err(changed_meanwhile()) } else { Ok(()) }
}

/// A YouTube target whose video is already on YouTube (private, waiting for its publishAt release).
fn youtube_uploaded(t: &Target) -> bool {
    t.channel.platform == "youtube" && t.status == "scheduled" && t.remote_id.is_some()
}

async fn delete_youtube_video(state: &AppState, t: &Target) -> AppResult<()> {
    let Some(video_id) = t.remote_id.as_deref() else { return Ok(()) };
    let auth = platforms::channel_auth(state, t.channel.id).await?;
    platforms::youtube::delete_video(state, &auth, video_id).await?;
    Ok(())
}

/// Removes the queued jobs of these targets; fails with 409 when one of them is being run right now.
async fn stop_jobs(tx: &mut Tx<'_>, targets: &[Uuid]) -> AppResult<()> {
    sqlx::query("delete from jobs where target_id = any($1) and status = 'queued'").bind(targets).execute(&mut **tx).await?;
    let (running,): (i64,) = sqlx::query_as("select count(*) from jobs where target_id = any($1) and status = 'running'")
        .bind(targets)
        .fetch_one(&mut **tx)
        .await?;
    if running > 0 {
        return Err(AppError::Conflict("Der Post wird gerade veröffentlicht – bitte warten".into()));
    }
    Ok(())
}

pub async fn submit(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Post>> {
    let post = load_visible(&state, &user, id).await?;
    if !on_post(&user, "post.submit", post.created_by.id, &channels_of(&post)) {
        return Err(AppError::Forbidden);
    }
    if post.status != "draft" {
        return Err(AppError::Conflict("Nur Entwürfe können zur Freigabe eingereicht werden".into()));
    }
    set_status(&state, id, &["draft"], "in_review", None).await?;
    crate::notify::review_requested(&state, id, &post.title, &user.name).await;
    audit::record(&state.db, Some(user.id), "post.submit", Some(post.title), json!({ "post_id": id })).await;
    respond(&state, &user, id).await
}

pub async fn approve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Post>> {
    let post = load_visible(&state, &user, id).await?;
    require_all(&user, "post.approve", &channels_of(&post))?;
    if post.status != "draft" && post.status != "in_review" {
        return Err(AppError::Conflict("Dieser Post kann nicht freigegeben werden".into()));
    }
    set_status(&state, id, &["draft", "in_review"], "approved", Some(Some(user.id))).await?;
    audit::record(&state.db, Some(user.id), "post.approve", Some(post.title), json!({ "post_id": id })).await;
    respond(&state, &user, id).await
}

#[derive(Deserialize, Default)]
pub struct RejectInput {
    reason: Option<String>,
}

pub async fn reject(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    input: Option<Json<RejectInput>>,
) -> AppResult<Json<Post>> {
    let post = load_visible(&state, &user, id).await?;
    require_all(&user, "post.approve", &channels_of(&post))?;
    if post.status != "in_review" {
        return Err(AppError::Conflict("Nur eingereichte Posts können abgelehnt werden".into()));
    }
    set_status(&state, id, &["in_review"], "draft", Some(None)).await?;
    let reason = input.and_then(|i| i.0.reason);
    audit::record(&state.db, Some(user.id), "post.reject", Some(post.title), json!({ "post_id": id, "reason": reason })).await;
    respond(&state, &user, id).await
}

#[derive(Deserialize, Default)]
pub struct ScheduleInput {
    scheduled_at: Option<DateTime<Utc>>,
}

pub async fn schedule(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    input: Option<Json<ScheduleInput>>,
) -> AppResult<Json<Post>> {
    let mut tx = state.db.begin().await?;
    lock_post(&mut tx, id).await?;
    let post = load_visible(&state, &user, id).await?;
    let channels = channels_of(&post);
    if channels.is_empty() {
        return Err(AppError::Validation("Wähle mindestens einen Kanal aus".into()));
    }
    require_all(&user, "post.publish", &channels)?;
    let self_approve = on_all(&user, "post.approve", &channels);
    match post.status.as_str() {
        "approved" => {}
        "draft" | "in_review" if self_approve => {}
        "draft" | "in_review" => return Err(AppError::Conflict("Der Post muss erst freigegeben werden".into())),
        _ => return Err(AppError::Conflict("Der Post ist schon geplant oder veröffentlicht".into())),
    }
    // A video post needs a file for every target: the target's own one or the post's video.
    let is_video = post.kind == "video";
    if is_video && post.targets.iter().any(|t| t.media.is_none()) {
        return Err(AppError::Validation("Lade zuerst ein Video hoch".into()));
    }
    let video = if is_video { post.media.as_ref().map(|m| m.id) } else { None };
    let target_videos: Vec<Uuid> = if is_video { post.targets.iter().filter_map(|t| t.media_id).collect() } else { vec![] };
    let item_ids: Vec<Uuid> = post.media_items.iter().map(|i| i.media.id).collect();
    let cover = if is_video { post.cover.as_ref() } else { None };
    check_references(&state, &user, video, &target_videos, &item_ids, cover, post.targets.iter().map(|t| &t.options)).await?;
    for t in &post.targets {
        check_publishable(Platform::parse(&t.channel.platform)?, &post, t.media.as_ref(), &t.options)?;
    }
    let now = Utc::now();
    let scheduled_at = input.and_then(|i| i.0.scheduled_at).filter(|t| *t > now).unwrap_or(now);
    if scheduled_at > now + Duration::days(365) {
        return Err(AppError::Validation("Höchstens ein Jahr im Voraus planen".into()));
    }

    sqlx::query(
        "update posts set status = 'scheduled', scheduled_at = $2, approved_by = coalesce(approved_by, $3), updated_at = now() where id = $1",
    )
    .bind(id)
    .bind(scheduled_at)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    for t in &post.targets {
        let at = t.scheduled_at.filter(|s| *s > now).unwrap_or(scheduled_at);
        // YouTube gets the video right away (private + publishAt); the others are posted at the release time,
        // and so is the reminder for a community post.
        let run_at = if t.channel.platform == "youtube" && post.kind == "video" { now } else { at };
        sqlx::query("update post_targets set status = 'scheduled', progress = '{}', error = null, remote_id = null, remote_url = null where id = $1")
            .bind(t.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("insert into jobs (kind, run_at, post_id, target_id) values ('publish', $1, $2, $3)")
            .bind(run_at)
            .bind(id)
            .bind(t.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "post.schedule", Some(post.title), json!({ "post_id": id, "scheduled_at": scheduled_at })).await;
    respond(&state, &user, id).await
}

pub async fn unschedule(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Post>> {
    let mut tx = state.db.begin().await?;
    lock_post(&mut tx, id).await?;
    let post = load_visible(&state, &user, id).await?;
    require_all(&user, "post.publish", &channels_of(&post))?;
    if post.status != "scheduled" && post.status != "publishing" {
        return Err(AppError::Conflict("Nur geplante Posts können zurückgezogen werden".into()));
    }
    // Targets still waiting for their job, plus YouTube videos that are uploaded but not released yet
    // (those are deleted on YouTube). Uploads on the other platforms cannot be taken back.
    let waiting: Vec<&Target> = post
        .targets
        .iter()
        .filter(|t| t.status == "manual" || (t.status == "scheduled" && (t.remote_id.is_none() || youtube_uploaded(t))))
        .collect();
    if waiting.is_empty() {
        return Err(AppError::Conflict("Es gibt nichts mehr, dessen Planung aufgehoben werden kann".into()));
    }
    let ids: Vec<Uuid> = waiting.iter().map(|t| t.id).collect();
    stop_jobs(&mut tx, &ids).await?;
    for t in waiting.iter().filter(|t| youtube_uploaded(t)) {
        delete_youtube_video(&state, t).await?;
    }
    let r = sqlx::query(
        "update post_targets set status = 'pending', remote_id = null, remote_url = null, progress = '{}', error = null
         where id = any($1) and status in ('scheduled', 'manual')",
    )
    .bind(&ids)
    .execute(&mut *tx)
    .await?;
    sqlx::query("delete from manual_tasks where target_id = any($1) and status = 'open'").bind(&ids).execute(&mut *tx).await?;
    if r.rows_affected() != ids.len() as u64 {
        return Err(changed_meanwhile());
    }
    let all_back = post.targets.iter().all(|t| ids.contains(&t.id) || t.status == "pending");
    if all_back {
        sqlx::query("update posts set status = 'approved', updated_at = now() where id = $1").bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if !all_back {
        refresh_post_status(&state, id).await?;
    }
    audit::record(&state.db, Some(user.id), "post.unschedule", Some(post.title), json!({ "post_id": id })).await;
    respond(&state, &user, id).await
}

#[derive(Deserialize)]
pub struct VisibilityInput {
    privacy: String,
}

pub async fn visibility(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, target_id)): Path<(Uuid, Uuid)>,
    Json(input): Json<VisibilityInput>,
) -> AppResult<Json<Target>> {
    let mut post = load_visible(&state, &user, id).await?;
    let idx = post.targets.iter().position(|t| t.id == target_id).ok_or(AppError::NotFound)?;
    let target = &post.targets[idx];
    user.grants.require_on("post.visibility", target.channel.id)?;
    if target.channel.platform != "youtube" {
        return Err(AppError::Conflict("Die Sichtbarkeit lässt sich nur bei YouTube nachträglich ändern".into()));
    }
    if !["private", "unlisted", "public"].contains(&input.privacy.as_str()) {
        return Err(AppError::Validation("Unbekannte Sichtbarkeit".into()));
    }
    let video_id = target.remote_id.clone().ok_or_else(|| AppError::Conflict("Das Video ist noch nicht bei YouTube".into()))?;
    let auth = platforms::channel_auth(&state, target.channel.id).await?;
    platforms::youtube::set_privacy(&state, &auth, &video_id, &input.privacy).await?;
    let mut options = target.options.clone();
    options["privacy"] = json!(input.privacy);
    sqlx::query("update post_targets set options = $2 where id = $1").bind(target_id).bind(&options).execute(&state.db).await?;
    audit::record(&state.db, Some(user.id), "target.visibility", Some(video_id), json!({ "privacy": input.privacy })).await;
    post = load(&state, id).await?;
    let target = post.targets.into_iter().find(|t| t.id == target_id).ok_or(AppError::NotFound)?;
    Ok(Json(target))
}

pub async fn retry(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, target_id)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<Target>> {
    let post = load_visible(&state, &user, id).await?;
    let target = post.targets.iter().find(|t| t.id == target_id).ok_or(AppError::NotFound)?;
    user.grants.require_on("post.publish", target.channel.id)?;
    if target.status != "failed" {
        return Err(AppError::Conflict("Nur fehlgeschlagene Kanäle können erneut versucht werden".into()));
    }
    let mut tx = state.db.begin().await?;
    // Conditional, so a double click queues only one job: the second update no longer finds a failed target.
    let claimed: Option<(Uuid,)> = sqlx::query_as(
        "update post_targets set status = 'scheduled', error = null where id = $1 and post_id = $2 and status = 'failed' returning id",
    )
    .bind(target_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if claimed.is_none() {
        return Err(AppError::Conflict("Nur fehlgeschlagene Kanäle können erneut versucht werden".into()));
    }
    sqlx::query("insert into jobs (kind, post_id, target_id) values ('publish', $1, $2)").bind(id).bind(target_id).execute(&mut *tx).await?;
    tx.commit().await?;
    refresh_post_status(&state, id).await?;
    audit::record(&state.db, Some(user.id), "target.retry", Some(target_id.to_string()), json!({ "post_id": id })).await;
    let post = load(&state, id).await?;
    Ok(Json(post.targets.into_iter().find(|t| t.id == target_id).ok_or(AppError::NotFound)?))
}

// ---------- options ----------

fn bool_or(v: &Value, key: &str, default: bool) -> AppResult<Value> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(json!(default)),
        Some(Value::Bool(b)) => Ok(json!(b)),
        Some(_) => Err(AppError::Validation(format!("{key} muss true oder false sein"))),
    }
}

fn string_list(v: &Value, key: &str) -> AppResult<Value> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(json!([])),
        Some(Value::Array(a)) if a.iter().all(Value::is_string) => Ok(json!(a)),
        Some(_) => Err(AppError::Validation(format!("{key} muss eine Liste von Texten sein"))),
    }
}

fn opt_string(v: &Value, key: &str, max: usize) -> AppResult<Value> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(s)) if s.chars().count() <= max => Ok(json!(s)),
        Some(Value::String(_)) => Err(AppError::Validation(format!("{key} ist zu lang"))),
        Some(_) => Err(AppError::Validation(format!("{key} muss Text sein"))),
    }
}

fn one_of(v: &Value, key: &str, allowed: &[&str], default: &str) -> AppResult<Value> {
    match v.get(key).and_then(Value::as_str) {
        None => Ok(json!(default)),
        Some(s) if allowed.contains(&s) => Ok(json!(s)),
        Some(s) => Err(AppError::Validation(format!("Ungültiger Wert für {key}: {s}"))),
    }
}

/// Fills defaults and checks types of the per-platform options (see docs/api.md).
pub fn normalize_options(platform: Platform, v: &Value) -> AppResult<Value> {
    let v = if v.is_object() { v.clone() } else { json!({}) };
    let description = opt_string(&v, "description", 5000)?;
    Ok(match platform {
        Platform::YouTube => {
            let captions = match v.get("captions") {
                None | Some(Value::Null) => json!([]),
                Some(Value::Array(a)) => {
                    for c in a {
                        if !c["media_id"].as_str().is_some_and(|m| Uuid::parse_str(m).is_ok()) || !c["language"].is_string() {
                            return Err(AppError::Validation("Untertitel brauchen Datei und Sprache".into()));
                        }
                    }
                    json!(a)
                }
                Some(_) => return Err(AppError::Validation("captions muss eine Liste sein".into())),
            };
            json!({
                "description": description,
                "title": opt_string(&v, "title", 100)?,
                "privacy": one_of(&v, "privacy", &["private", "unlisted", "public"], "public")?,
                "category_id": opt_string(&v, "category_id", 4)?.as_str().map_or(json!("22"), |c| json!(c)),
                "playlist_id": opt_string(&v, "playlist_id", 64)?,
                "tags": string_list(&v, "tags")?,
                "language": opt_string(&v, "language", 12)?,
                "made_for_kids": bool_or(&v, "made_for_kids", false)?,
                "notify_subscribers": bool_or(&v, "notify_subscribers", true)?,
                "embeddable": bool_or(&v, "embeddable", true)?,
                "public_stats_viewable": bool_or(&v, "public_stats_viewable", true)?,
                "license": one_of(&v, "license", &["youtube", "creativeCommon"], "youtube")?,
                "paid_product_placement": bool_or(&v, "paid_product_placement", false)?,
                "contains_synthetic_media": bool_or(&v, "contains_synthetic_media", false)?,
                "captions": captions,
                // YouTube allows 10,000 characters per comment.
                "first_comment": opt_string(&v, "first_comment", 10_000)?,
                // Community posts only: 2–5 answers of a poll (checked when scheduling).
                "poll_options": string_list(&v, "poll_options")?,
            })
        }
        Platform::TikTok => {
            if v.get("first_comment").and_then(Value::as_str).is_some_and(|c| !c.trim().is_empty()) {
                return Err(AppError::Validation(
                    "TikTok: Ein erster Kommentar kann nicht automatisch gepostet werden – TikTok bietet dafür keine Schnittstelle".into(),
                ));
            }
            json!({
                "description": description,
                "privacy_level": opt_string(&v, "privacy_level", 40)?.as_str().map_or(json!("PUBLIC_TO_EVERYONE"), |p| json!(p)),
                "disable_comment": bool_or(&v, "disable_comment", false)?,
                "disable_duet": bool_or(&v, "disable_duet", false)?,
                "disable_stitch": bool_or(&v, "disable_stitch", false)?,
                "brand_content_toggle": bool_or(&v, "brand_content_toggle", false)?,
                "brand_organic_toggle": bool_or(&v, "brand_organic_toggle", false)?,
                "is_aigc": bool_or(&v, "is_aigc", false)?,
                // Photo posts only: own title (max. 90 characters, default: post title) and automatic music.
                "title": opt_string(&v, "title", 90)?,
                "auto_add_music": bool_or(&v, "auto_add_music", true)?,
                "photo_cover_index": match v.get("photo_cover_index") {
                    None | Some(Value::Null) => json!(0),
                    Some(Value::Number(n)) if n.as_u64().is_some_and(|i| i < 35) => json!(n),
                    Some(_) => return Err(AppError::Validation("photo_cover_index muss eine Zahl von 0 bis 34 sein".into())),
                },
            })
        }
        Platform::Instagram => json!({
            "description": description,
            // FEED: image / carousel post of a gallery. Videos are REELS or STORIES.
            "media_type": one_of(&v, "media_type", &["REELS", "STORIES", "FEED"], "REELS")?,
            "share_to_feed": bool_or(&v, "share_to_feed", true)?,
            "location_id": opt_string(&v, "location_id", 64)?,
            "collaborators": string_list(&v, "collaborators")?,
            "user_tags": string_list(&v, "user_tags")?,
            "audio_name": opt_string(&v, "audio_name", 100)?,
            "trial_reel": bool_or(&v, "trial_reel", false)?,
            "trial_graduation": one_of(&v, "trial_graduation", &["MANUAL", "SS_PERFORMANCE"], "MANUAL")?,
            "is_ai_generated": bool_or(&v, "is_ai_generated", false)?,
            "first_comment": opt_string(&v, "first_comment", 2200)?,
        }),
    })
}

fn is_image(m: &Media) -> bool {
    media::essence(&m.content_type).starts_with("image/")
}

fn mb(bytes: i64) -> i64 {
    bytes / (1024 * 1024)
}

/// Final checks before anything is sent to a platform.
/// `video` is the file the target publishes (video posts: its own file or the post's video).
fn check_publishable(platform: Platform, post: &Post, video: Option<&Media>, options: &Value) -> AppResult<()> {
    let text = options["description"].as_str().unwrap_or(&post.description);
    let len = text.chars().count();
    let fail = |m: String| Err(AppError::Validation(format!("{}: {m}", platform.label())));
    let items = &post.media_items;
    match (platform, post.kind.as_str()) {
        (Platform::YouTube, "video") => {
            let title = options["title"].as_str().unwrap_or(&post.title);
            if title.chars().count() > 100 {
                return fail("Der Titel darf höchstens 100 Zeichen haben".into());
            }
            if len > 5000 {
                return fail("Die Beschreibung darf höchstens 5.000 Zeichen haben".into());
            }
            if text.contains('<') || text.contains('>') || title.contains('<') || title.contains('>') {
                return fail("Titel und Beschreibung dürfen kein < oder > enthalten".into());
            }
        }
        (Platform::YouTube, "youtube_community") => {
            let polls = options["poll_options"].as_array().map_or(0, Vec::len);
            if text.trim().is_empty() && items.is_empty() {
                return fail("Ein Community-Post braucht Text oder Bilder".into());
            }
            if polls > 0 && !items.is_empty() {
                return fail("Ein Community-Post hat entweder Bilder oder eine Umfrage, nicht beides".into());
            }
            if polls == 1 || polls > 5 {
                return fail("Eine Umfrage braucht 2 bis 5 Antworten".into());
            }
            if options["poll_options"].as_array().into_iter().flatten().any(|o| o.as_str().is_none_or(|s| s.trim().is_empty() || s.chars().count() > 65)) {
                return fail("Jede Umfrage-Antwort braucht 1 bis 65 Zeichen".into());
            }
            if items.len() > 10 {
                return fail("Höchstens 10 Bilder pro Community-Post".into());
            }
            if items.iter().any(|i| !is_image(&i.media)) {
                return fail("Community-Posts können nur Bilder enthalten".into());
            }
            if items.iter().any(|i| i.media.size > 16 * 1024 * 1024) {
                return fail("Bilder für Community-Posts dürfen höchstens 16 MB groß sein".into());
            }
        }
        (Platform::YouTube, _) => return fail("Galerien lassen sich auf YouTube nicht posten – nutze einen Community-Post".into()),
        (_, "youtube_community") => return fail("Community-Posts gibt es nur auf YouTube".into()),
        (Platform::TikTok, "video") => {
            if len > 2200 {
                return fail("Die Caption darf höchstens 2.200 Zeichen haben".into());
            }
        }
        (Platform::TikTok, _) => {
            // Photo post (Content Posting API, media_type PHOTO): JPEG/WebP, ≤ 20 MB, ≤ 1080p, 1–35 photos.
            if items.is_empty() {
                return fail("Füge mindestens ein Foto hinzu".into());
            }
            if items.len() > 35 {
                return fail("Höchstens 35 Fotos pro Post".into());
            }
            if len > 4000 {
                return fail("Die Beschreibung eines Foto-Posts darf höchstens 4.000 Zeichen haben".into());
            }
            let title = options["title"].as_str().unwrap_or(&post.title);
            if title.encode_utf16().count() > 90 {
                return fail("Der Titel eines Foto-Posts darf höchstens 90 Zeichen haben".into());
            }
            if options["photo_cover_index"].as_u64().is_some_and(|i| i as usize >= items.len()) {
                return fail("Das gewählte Titelbild gibt es nicht".into());
            }
            for (n, i) in items.iter().enumerate() {
                let ct = media::essence(&i.media.content_type);
                if !is_image(&i.media) {
                    return fail("Foto-Posts können keine Videos enthalten".into());
                }
                if ct != "image/jpeg" && ct != "image/webp" {
                    return fail(format!("Foto {}: TikTok akzeptiert nur JPEG- und WebP-Bilder", n + 1));
                }
                if i.media.size > 20 * 1024 * 1024 {
                    return fail(format!("Foto {}: höchstens 20 MB (ist {} MB)", n + 1, mb(i.media.size)));
                }
                if let (Some(w), Some(h)) = (i.media.width, i.media.height)
                    && (w.min(h) > 1080 || w.max(h) > 1920)
                {
                    return fail(format!("Foto {}: höchstens 1080p (z. B. 1080 × 1920), ist {w} × {h}", n + 1));
                }
            }
        }
        (Platform::Instagram, kind) => {
            if len > 2200 {
                return fail("Die Caption darf höchstens 2.200 Zeichen haben".into());
            }
            if text.matches('#').count() > 30 {
                return fail("Höchstens 30 Hashtags".into());
            }
            if text.matches('@').count() > 20 {
                return fail("Höchstens 20 Erwähnungen (@)".into());
            }
            if options["collaborators"].as_array().is_some_and(|c| c.len() > 3) {
                return fail("Höchstens 3 Collaborators".into());
            }
            if kind == "video" {
                if options["media_type"] == "FEED" {
                    return fail("Videos werden als Reel oder Story gepostet".into());
                }
                if let Some(ms) = video.and_then(|m| m.duration_ms)
                    && ms > 15 * 60 * 1000
                {
                    return fail("Reels dürfen höchstens 15 Minuten lang sein".into());
                }
                return Ok(());
            }
            check_instagram_gallery(items, options["media_type"] == "STORIES").or_else(fail)?;
        }
    }
    Ok(())
}

/// Instagram image post (1 image), image story (1 image) or carousel (2–20 images and/or videos).
/// Images: JPEG only, ≤ 8 MB; feed images 4:5 to 1.91:1 (carousels are cropped to the first item).
fn check_instagram_gallery(items: &[MediaItem], story: bool) -> Result<(), String> {
    match items.len() {
        0 => return Err("Füge mindestens ein Bild hinzu".into()),
        1 if !is_image(&items[0].media) => return Err("Ein einzelnes Video bitte als Reel oder Story posten (Post-Art Video)".into()),
        n if story && n > 1 => return Err("Eine Story enthält genau ein Bild".into()),
        n if n > 20 => return Err("Ein Karussell hat höchstens 20 Bilder oder Videos".into()),
        _ => {}
    }
    for (n, i) in items.iter().enumerate() {
        let m = &i.media;
        if !is_image(m) {
            if m.duration_ms.is_some_and(|d| d > 15 * 60 * 1000) {
                return Err(format!("Eintrag {}: Videos dürfen höchstens 15 Minuten lang sein", n + 1));
            }
            continue;
        }
        if media::essence(&m.content_type) != "image/jpeg" {
            return Err(format!("Bild {}: Instagram akzeptiert nur JPEG-Bilder", n + 1));
        }
        if m.size > 8 * 1024 * 1024 {
            return Err(format!("Bild {}: höchstens 8 MB (ist {} MB)", n + 1, mb(m.size)));
        }
        if let (Some(w), Some(h), false) = (m.width, m.height, story) {
            let ratio = f64::from(w) / f64::from(h);
            if !(0.8 - 1e-3..=1.91 + 1e-3).contains(&ratio) {
                return Err(format!("Bild {}: Seitenverhältnis muss zwischen 4:5 (Hochformat) und 1,91:1 (Querformat) liegen, ist {w} × {h}", n + 1));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_defaults() {
        let o = normalize_options(Platform::YouTube, &json!({ "privacy": "unlisted" })).unwrap();
        assert_eq!(o["privacy"], "unlisted");
        assert_eq!(o["category_id"], "22");
        assert_eq!(o["notify_subscribers"], true);
        assert_eq!(o["captions"], json!([]));
    }

    #[test]
    fn rejects_bad_values() {
        assert!(normalize_options(Platform::Instagram, &json!({ "media_type": "CAROUSEL" })).is_err());
        assert!(normalize_options(Platform::TikTok, &json!({ "disable_duet": "yes" })).is_err());
    }
}
