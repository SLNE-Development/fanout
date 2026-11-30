//! Post media (videos, cover images, subtitles): streamed upload, authenticated download, signed public URL.

use std::sync::LazyLock;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::storage::{self, clean_filename, content_type_for};

#[derive(Serialize, Clone, sqlx::FromRow)]
pub struct Media {
    pub id: Uuid,
    pub filename: String,
    pub content_type: String,
    pub size: i64,
    pub duration_ms: Option<i32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub created_at: DateTime<Utc>,
}

pub const MEDIA_COLUMNS: &str = "id, filename, content_type, size, duration_ms, width, height, created_at";

/// Optional global cap (bytes) for all stored post media that is not deleted yet, from the ENV variable
/// `MEDIA_QUOTA_BYTES` (unset, empty or not a positive number = no cap). It is read here, once, instead of in
/// `config.rs`, to keep the setting next to the only code that uses it.
static MEDIA_QUOTA_BYTES: LazyLock<Option<u64>> =
    LazyLock::new(|| std::env::var("MEDIA_QUOTA_BYTES").ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|v| *v > 0));

/// Video types accepted for upload (MIME essence).
const VIDEO_TYPES: [&str; 4] = ["video/mp4", "video/quicktime", "video/webm", "video/x-m4v"];
/// Image types accepted for upload (covers).
const IMAGE_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/webp", "image/gif"];
const SUBTITLE_TYPES: [&str; 2] = ["text/vtt", "application/x-subrip"];

/// The MIME essence of a Content-Type value: without parameters, trimmed, lowercase.
pub fn essence(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

#[derive(Deserialize)]
pub struct UploadQuery {
    filename: String,
    duration_ms: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
}

/// The type a file is stored (and later served) with, or None when it is not allowed. Subtitles are
/// recognized by extension only and always get their fixed type, whatever the client sent.
fn media_type(filename: &str, sent: Option<&str>) -> Option<String> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".vtt") {
        return Some("text/vtt".into());
    }
    if lower.ends_with(".srt") {
        return Some("application/x-subrip".into());
    }
    let ct = essence(&content_type_for(filename, sent));
    (VIDEO_TYPES.contains(&ct.as_str()) || IMAGE_TYPES.contains(&ct.as_str())).then_some(ct)
}

/// The stored type of an upload, or the German validation error naming what is allowed.
pub(crate) fn validated_type(filename: &str, sent: Option<&str>) -> AppResult<String> {
    media_type(filename, sent).ok_or_else(|| {
        AppError::Validation("Erlaubt sind Videos (MP4, MOV, WebM), Bilder (JPEG, PNG, WebP, GIF) und Untertitel (.vtt, .srt)".into())
    })
}

/// Takes the media quota lock for the rest of the transaction and returns how many bytes are still free
/// (`None` = no quota): the quota minus stored media minus what open upload sessions have reserved (except the
/// session `exclude`, which is being completed). `409` when nothing is left.
pub(crate) async fn quota_left(tx: &mut sqlx::PgConnection, exclude: Option<Uuid>) -> AppResult<Option<u64>> {
    let Some(quota) = *MEDIA_QUOTA_BYTES else { return Ok(None) };
    sqlx::query("select pg_advisory_xact_lock(hashtext('fanout.media_quota'))").execute(&mut *tx).await?;
    let (used,): (Option<i64>,) = sqlx::query_as("select sum(size)::bigint from media where deleted_at is null").fetch_one(&mut *tx).await?;
    let reserved = super::uploads::reserved_bytes(tx, "media", exclude).await?;
    let left = quota.saturating_sub(used.unwrap_or(0).max(0) as u64).saturating_sub(reserved);
    if left == 0 {
        return Err(AppError::Conflict("Der Speicher für Medien ist voll".into()));
    }
    Ok(Some(left))
}

/// Metadata the client sends with an upload (query parameters or the upload session).
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct MediaMeta {
    pub duration_ms: Option<i32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

pub(crate) struct NewMedia<'a> {
    pub id: Uuid,
    pub filename: &'a str,
    pub content_type: &'a str,
    pub size: u64,
    pub meta: MediaMeta,
    pub key: &'a str,
    pub owner: Uuid,
}

pub(crate) async fn insert_media(conn: &mut sqlx::PgConnection, m: &NewMedia<'_>) -> AppResult<()> {
    sqlx::query(
        "insert into media (id, filename, content_type, size, duration_ms, width, height, storage_key, uploaded_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(m.id)
    .bind(m.filename)
    .bind(m.content_type)
    .bind(m.size as i64)
    .bind(m.meta.duration_ms.filter(|d| *d >= 0))
    .bind(m.meta.width.filter(|w| *w > 0))
    .bind(m.meta.height.filter(|h| *h > 0))
    .bind(m.key)
    .bind(m.owner)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// After the file is in storage: sets the real size and, for images, the dimensions read from the file itself
/// (the header is enough; they decide aspect-ratio checks). Returns the media row.
pub(crate) async fn finish_media(
    state: &AppState,
    conn: &mut sqlx::PgConnection,
    id: Uuid,
    key: &str,
    content_type: &str,
    size: u64,
) -> AppResult<Media> {
    let probed = if IMAGE_TYPES.contains(&content_type) { probe_image(state, key, size).await } else { None };
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "update media set size = $2, width = coalesce($3, width), height = coalesce($4, height) where id = $1 returning {MEDIA_COLUMNS}"
    )))
    .bind(id)
    .bind(size as i64)
    .bind(probed.map(|(w, _)| w))
    .bind(probed.map(|(_, h)| h))
    .fetch_one(&mut *conn)
    .await?)
}

/// Single-request upload: the whole file as the request body. Behind a proxy with a read timeout (Traefik:
/// 60 s) or a size limit, large files need the chunked upload sessions (`api::uploads`) instead.
pub async fn upload(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(query): Query<UploadQuery>,
    headers: HeaderMap,
    body: Body,
) -> AppResult<(StatusCode, Json<Media>)> {
    user.grants.require_anywhere("post.create")?;
    let filename = clean_filename(&query.filename)?;
    let sent = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    let content_type = validated_type(&filename, sent)?;
    let id = Uuid::now_v7();
    let key = format!("media/{id}");

    // The row is inserted first with the most the upload may take, so concurrent uploads cannot together
    // overshoot the quota (check and reservation happen under one advisory lock); the real size follows.
    let max = state.cfg.max_upload_bytes;
    let mut tx = state.db.begin().await?;
    let limit = quota_left(&mut tx, None).await?.map_or(max, |left| left.min(max));
    let meta = MediaMeta { duration_ms: query.duration_ms, width: query.width, height: query.height };
    let new = NewMedia { id, filename: &filename, content_type: &content_type, size: limit, meta, key: &key, owner: user.id };
    insert_media(&mut tx, &new).await?;
    tx.commit().await?;

    let size = match storage::put_stream(state.store.as_ref(), &key, body, limit).await {
        Ok(size) => size,
        Err(e) => {
            sqlx::query("delete from media where id = $1").bind(id).execute(&state.db).await?;
            return Err(match e {
                AppError::Validation(m) if m.starts_with("Datei ist zu groß") && limit < max => {
                    AppError::Conflict("Nicht genug Speicher für Medien frei".into())
                }
                other => other,
            });
        }
    };
    let mut conn = state.db.acquire().await?;
    let media = finish_media(&state, &mut conn, id, &key, &content_type, size).await?;
    Ok((StatusCode::CREATED, Json(media)))
}

/// Width and height of a stored image, read from its first bytes (JPEG may need more than PNG/WebP/GIF).
async fn probe_image(state: &AppState, key: &str, size: u64) -> Option<(i32, i32)> {
    for len in [64 * 1024, 1024 * 1024] {
        let end = size.min(len);
        let bytes = storage::get_range(state.store.as_ref(), key, 0, end).await.ok()?;
        if let Ok(dim) = imagesize::blob_size(&bytes) {
            return Some((i32::try_from(dim.width).ok()?, i32::try_from(dim.height).ok()?));
        }
        if end == size {
            break;
        }
    }
    None
}

/// Applied to every file the Hub serves: even if a browser renders it, scripts cannot run and nothing loads.
pub const FILE_CSP: &str = "sandbox; default-src 'none'";

fn file_response(body: Body, content_type: &str, size: i64, filename: &str) -> Response {
    let ct = essence(content_type);
    // Only allowlisted videos and images may be shown inline; everything else (subtitles, legacy rows with
    // other types) is a download.
    let inline = VIDEO_TYPES.contains(&ct.as_str()) || IMAGE_TYPES.contains(&ct.as_str());
    let served = if inline || SUBTITLE_TYPES.contains(&ct.as_str()) { ct } else { "application/octet-stream".to_owned() };
    let mut response = body.into_response();
    let h = response.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&served) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    let ascii: String = filename.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).collect();
    let disposition = if inline { "inline" } else { "attachment" };
    if let Ok(v) = HeaderValue::from_str(&format!("{disposition}; filename=\"{ascii}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(FILE_CSP));
    response
}

async fn stored(state: &AppState, id: Uuid) -> AppResult<(String, String, i64, String, Option<Uuid>)> {
    let row: Option<(String, String, i64, String, Option<Uuid>)> = sqlx::query_as(
        "select storage_key, content_type, size, filename, uploaded_by from media where id = $1 and deleted_at is null",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    row.ok_or(AppError::NotFound)
}

/// Whether a post the user can view refers to this media file (as video, gallery item, cover image or caption),
/// or a target they can view publishes it as its own file.
pub async fn viewable_via_post(state: &AppState, user: &CurrentUser, media_id: Uuid) -> AppResult<bool> {
    let posts: Vec<(Uuid, Vec<Uuid>)> = sqlx::query_as(
        "select p.id, coalesce(array_agg(t.channel_id) filter (where t.channel_id is not null), '{}')
         from posts p left join post_targets t on t.post_id = p.id
         where p.media_id = $1
            or exists (select 1 from post_media_items i where i.post_id = p.id and i.media_id = $1)
            or p.cover ->> 'media_id' = $1::text
            or exists (select 1 from post_targets c
                       where c.post_id = p.id
                         and c.options -> 'captions' @> jsonb_build_array(jsonb_build_object('media_id', $1::text)))
         group by p.id",
    )
    .bind(media_id)
    .fetch_all(&state.db)
    .await?;
    // Same rule as for reading posts: global post.view sees every post, scoped post.view those on its channels.
    if posts.iter().any(|(_, channels)| user.grants.has("post.view") || channels.iter().any(|c| user.grants.has_on("post.view", *c))) {
        return Ok(true);
    }
    // A target's own file is visible like the target itself: to whoever may view that channel's posts.
    let target_channels: Vec<(Uuid,)> =
        sqlx::query_as("select channel_id from post_targets where media_id = $1").bind(media_id).fetch_all(&state.db).await?;
    Ok(target_channels.iter().any(|(c,)| user.grants.has_on("post.view", *c)))
}

pub async fn content(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Response> {
    user.grants.require_anywhere("post.view")?;
    let (key, content_type, size, filename, owner) = stored(&state, id).await?;
    if owner != Some(user.id) && !viewable_via_post(&state, &user, id).await? {
        return Err(AppError::NotFound);
    }
    let body = storage::get_body(state.store.as_ref(), &key).await?;
    Ok(file_response(body, &content_type, size, &filename))
}

/// One byte range `start..end` (end exclusive) of a file of `size` bytes, parsed from a `Range` header.
/// `None` = serve the whole file (no header, another unit, several ranges, or garbage – RFC 9110 lets a server
/// ignore those); `Err(())` = unsatisfiable (416).
fn parse_range(header: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else { return Ok(None) };
    if spec.contains(',') {
        return Ok(None);
    }
    let Some((first, last)) = spec.trim().split_once('-') else { return Ok(None) };
    let (first, last) = (first.trim(), last.trim());
    let range = if first.is_empty() {
        // suffix: the last N bytes
        let Ok(n) = last.parse::<u64>() else { return Ok(None) };
        if n == 0 || size == 0 {
            return Err(());
        }
        (size.saturating_sub(n), size)
    } else {
        let Ok(start) = first.parse::<u64>() else { return Ok(None) };
        let end = if last.is_empty() {
            size
        } else {
            let Ok(l) = last.parse::<u64>() else { return Ok(None) };
            if l < start {
                return Ok(None);
            }
            l.saturating_add(1).min(size)
        };
        if start >= size {
            return Err(());
        }
        (start, end)
    };
    Ok(Some(range))
}

/// Streams a post media file for players (`<video>`/`<img>`): like `/content`, plus HTTP range requests, which
/// Safari/iOS needs to play video at all and every browser uses for seeking.
pub async fn stream(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, headers: HeaderMap) -> AppResult<Response> {
    user.grants.require_anywhere("post.view")?;
    let (key, content_type, size, filename, owner) = stored(&state, id).await?;
    if owner != Some(user.id) && !viewable_via_post(&state, &user, id).await? {
        return Err(AppError::NotFound);
    }
    let total = size.max(0) as u64;
    let range = parse_range(headers.get(header::RANGE).and_then(|v| v.to_str().ok()), total);
    let mut response = match range {
        Err(()) => {
            let mut r = (StatusCode::RANGE_NOT_SATISFIABLE, Body::empty()).into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{total}")) {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            r
        }
        Ok(None) => file_response(storage::get_body(state.store.as_ref(), &key).await?, &content_type, size, &filename),
        Ok(Some((start, end))) => {
            let body = storage::get_range_body(state.store.as_ref(), &key, start, end).await?;
            let mut r = file_response(body, &content_type, (end - start) as i64, &filename);
            *r.status_mut() = StatusCode::PARTIAL_CONTENT;
            if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{}/{total}", end - 1)) {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            r
        }
    };
    let h = response.headers_mut();
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    // Per user (cookie/bearer), never in shared caches.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
    Ok(response)
}

#[derive(Deserialize)]
pub struct SignedQuery {
    exp: i64,
    sig: String,
}

/// Download for platforms that pull files themselves (Instagram). Only valid with a fresh signature.
pub async fn public(State(state): State<AppState>, Path(id): Path<Uuid>, Query(q): Query<SignedQuery>) -> AppResult<Response> {
    if q.exp < Utc::now().timestamp() || !state.crypto.verify_media(&id.to_string(), q.exp, &q.sig) {
        return Err(AppError::NotFound);
    }
    let (key, content_type, size, filename, _) = stored(&state, id).await?;
    let body = storage::get_body(state.store.as_ref(), &key).await?;
    Ok(file_response(body, &content_type, size, &filename))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range(None, 100), Ok(None));
        assert_eq!(parse_range(Some("bytes=0-1"), 100), Ok(Some((0, 2))));
        assert_eq!(parse_range(Some("bytes=10-"), 100), Ok(Some((10, 100))));
        assert_eq!(parse_range(Some("bytes=90-500"), 100), Ok(Some((90, 100))));
        assert_eq!(parse_range(Some("bytes=-30"), 100), Ok(Some((70, 100))));
        assert_eq!(parse_range(Some("bytes=-300"), 100), Ok(Some((0, 100))));
        assert_eq!(parse_range(Some("bytes=100-"), 100), Err(()));
        assert_eq!(parse_range(Some("bytes=-0"), 100), Err(()));
        assert_eq!(parse_range(Some("bytes=0-1,5-6"), 100), Ok(None));
        assert_eq!(parse_range(Some("items=0-1"), 100), Ok(None));
        assert_eq!(parse_range(Some("bytes=5-2"), 100), Ok(None));
        assert_eq!(parse_range(Some("bytes=abc"), 100), Ok(None));
    }

    #[test]
    fn upload_types() {
        assert_eq!(media_type("a.mp4", Some("video/MP4; codecs=avc1")).as_deref(), Some("video/mp4"));
        assert_eq!(media_type("a.svg", Some("image/svg+xml; charset=utf-8")), None);
        assert_eq!(media_type("a.html", Some("text/html")), None);
        assert_eq!(media_type("subs.VTT", Some("text/html")).as_deref(), Some("text/vtt"));
        assert_eq!(media_type("subs.srt", None).as_deref(), Some("application/x-subrip"));
        assert_eq!(media_type("a.png", None).as_deref(), Some("image/png"));
    }
}
