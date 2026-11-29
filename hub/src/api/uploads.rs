//! Chunked, resumable uploads for post media and assets.
//!
//! A single request that carries a whole video fails behind proxies with a read timeout (Traefik v3: 60 s) or a
//! request size limit (Cloudflare: 100 MB). An upload session splits the file into parts of at most 16 MiB, each
//! its own short request, backed by one S3 multipart upload:
//!
//! `POST /api/uploads` → session · `PUT /api/uploads/{id}/parts/{n}` (any order, repeatable) ·
//! `GET /api/uploads/{id}` (which parts arrived, for resuming) · `POST /api/uploads/{id}/complete` → the media
//! or asset, exactly like the single-request endpoints · `DELETE /api/uploads/{id}` aborts.
//!
//! At most one part is held in memory per request. Sessions belong to their creator (others get `404`) and
//! expire 24 hours after creation (never extended); the media_cleanup job aborts expired ones. Open sessions reserve
//! their full size against the quota, and each user may hold at most 4 open sessions and 2 × MAX_UPLOAD_BYTES.

use std::collections::BTreeMap;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use futures::StreamExt;
use object_store::PutPayload;
use object_store::multipart::PartId;
use object_store::path::Path as StorePath;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json as DbJson;
use uuid::Uuid;

use super::assets::{self, AssetMeta, NewAsset};
use super::media::{self, MediaMeta, NewMedia};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::storage::clean_filename;

const MIB: u64 = 1024 * 1024;
/// S3 requires every part except the last to have at least 5 MiB.
pub const MIN_PART_SIZE: u64 = 5 * MIB;
/// Upper bound per part request: small enough to pass any proxy quickly, the most a request may buffer.
pub const MAX_PART_SIZE: u64 = 16 * MIB;
pub const DEFAULT_PART_SIZE: u64 = 8 * MIB;
/// S3's limit for the number of parts of one multipart upload.
const MAX_PARTS: u64 = 10_000;
/// A session expires this long after it was created (a hard limit, parts do not extend it).
const LIFETIME: &str = "24 hours";
/// Open sessions per user at the same time.
const MAX_OPEN_SESSIONS: i64 = 4;

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Media,
    Asset,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Media => "media",
            Kind::Asset => "asset",
        }
    }

    fn parse(s: &str) -> AppResult<Kind> {
        match s {
            "media" => Ok(Kind::Media),
            "asset" => Ok(Kind::Asset),
            other => Err(AppError::internal(format!("unknown upload kind {other}"))),
        }
    }

    fn permission(self) -> &'static str {
        match self {
            Kind::Media => "post.create",
            Kind::Asset => "asset.upload",
        }
    }
}

#[derive(Deserialize)]
pub struct CreateInput {
    kind: Kind,
    filename: String,
    content_type: Option<String>,
    /// Total size of the file in bytes.
    size: u64,
    /// Bytes per part (5–16 MiB, default 8 MiB); every part except the last has exactly this size.
    part_size: Option<u64>,
    duration_ms: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
    // assets only
    folder_id: Option<Uuid>,
    tags: Option<Vec<String>>,
    license_note: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct StoredPart {
    etag: String,
    size: i64,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    kind: String,
    target_id: Uuid,
    storage_key: String,
    multipart_id: String,
    filename: String,
    content_type: String,
    total_size: i64,
    part_size: i32,
    meta: DbJson<Value>,
    parts: DbJson<BTreeMap<String, StoredPart>>,
    received_bytes: i64,
    status: String,
    expires_at: DateTime<Utc>,
}

const ROW_COLUMNS: &str = "id, kind, target_id, storage_key, multipart_id, filename, content_type, total_size, part_size, meta, parts,
     received_bytes, status, expires_at";

#[derive(Serialize)]
pub struct PartInfo {
    number: u32,
    size: i64,
}

#[derive(Serialize)]
pub struct Session {
    id: Uuid,
    kind: Kind,
    filename: String,
    content_type: String,
    size: i64,
    part_size: i64,
    part_count: u32,
    /// Parts that arrived, ascending by number.
    parts: Vec<PartInfo>,
    received_bytes: i64,
    status: String,
    expires_at: DateTime<Utc>,
}

/// Number of parts of a file of `total` bytes.
fn part_count(total: u64, part_size: u64) -> u64 {
    total.div_ceil(part_size)
}

/// The exact size part `number` (1-based) must have.
fn expected_part_size(total: u64, part_size: u64, number: u64) -> u64 {
    let count = part_count(total, part_size);
    if number < count { part_size } else { total - (count - 1) * part_size }
}

impl Row {
    fn kind(&self) -> AppResult<Kind> {
        Kind::parse(&self.kind)
    }

    fn count(&self) -> u64 {
        part_count(self.total_size as u64, self.part_size as u64)
    }

    fn session(&self) -> AppResult<Session> {
        let mut parts: Vec<PartInfo> =
            self.parts.0.iter().filter_map(|(n, p)| n.parse::<u32>().ok().map(|number| PartInfo { number, size: p.size })).collect();
        parts.sort_by_key(|p| p.number);
        Ok(Session {
            id: self.id,
            kind: self.kind()?,
            filename: self.filename.clone(),
            content_type: self.content_type.clone(),
            size: self.total_size,
            part_size: self.part_size as i64,
            part_count: self.count() as u32,
            parts,
            received_bytes: self.received_bytes,
            status: self.status.clone(),
            expires_at: self.expires_at,
        })
    }

    fn path(&self) -> StorePath {
        StorePath::from(self.storage_key.as_str())
    }
}

/// The caller's session (`404` for everybody else and once it expired).
async fn load(conn: &mut sqlx::PgConnection, user: &CurrentUser, id: Uuid, lock: bool) -> AppResult<Row> {
    let sql = format!(
        "select {ROW_COLUMNS} from upload_sessions where id = $1 and owner_id = $2 and expires_at > now(){}",
        if lock { " for update" } else { "" }
    );
    let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id).bind(user.id).fetch_optional(&mut *conn).await?;
    row.ok_or(AppError::NotFound)
}

fn too_big(max: u64) -> AppError {
    AppError::Validation(format!("Datei ist zu groß (maximal {} MB)", max / MIB))
}

pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(input): Json<CreateInput>) -> AppResult<(StatusCode, Json<Session>)> {
    user.grants.require_anywhere(input.kind.permission())?;
    let filename = clean_filename(&input.filename)?;
    if input.size == 0 {
        return Err(AppError::Validation("Die Datei ist leer".into()));
    }
    let max = state.cfg.max_upload_bytes;
    if input.size > max {
        return Err(too_big(max));
    }
    let part_size = input.part_size.unwrap_or(DEFAULT_PART_SIZE);
    if !(MIN_PART_SIZE..=MAX_PART_SIZE).contains(&part_size) {
        return Err(AppError::Validation(format!(
            "Die Teilgröße muss zwischen {} und {} MB liegen",
            MIN_PART_SIZE / MIB,
            MAX_PART_SIZE / MIB
        )));
    }
    if part_count(input.size, part_size) > MAX_PARTS {
        return Err(AppError::Validation("Zu viele Teile – bitte eine größere Teilgröße wählen".into()));
    }
    let sent = input.content_type.as_deref();
    let (content_type, meta, key_prefix) = match input.kind {
        Kind::Media => {
            let ct = media::validated_type(&filename, sent)?;
            let meta = MediaMeta { duration_ms: input.duration_ms, width: input.width, height: input.height };
            (ct, serde_json::to_value(meta).map_err(AppError::internal)?, "media")
        }
        Kind::Asset => {
            if let Some(folder) = input.folder_id {
                // Not 404: clients read a 404 here as "this Hub has no upload sessions".
                assets::load_folder(&state, folder).await.map_err(|e| match e {
                    AppError::NotFound => AppError::Validation("Den Ordner gibt es nicht".into()),
                    other => other,
                })?;
            }
            let license_note = input.license_note.unwrap_or_default();
            assets::check_license_note(&license_note)?;
            let meta = AssetMeta {
                folder_id: input.folder_id,
                duration_ms: input.duration_ms,
                width: input.width,
                height: input.height,
                tags: assets::normalize_tags(input.tags.unwrap_or_default()),
                license_note,
            };
            (assets::stored_type(&filename, sent), serde_json::to_value(meta).map_err(AppError::internal)?, "assets")
        }
    };

    // Reserve: under the user's lock the per-user caps are checked, under the quota lock the quota minus what
    // other open sessions already reserved, and the session row (= the reservation) is inserted in the same
    // transaction. Parallel sessions therefore cannot together exceed the quota or fill the disk.
    // Expired sessions keep their reservation until their parts are really gone from storage; abort them now so
    // the counts below never release space that is still occupied.
    abort_expired(&state).await?;
    let mut tx = state.db.begin().await?;
    sqlx::query("select pg_advisory_xact_lock(hashtext('fanout.upload_sessions'), hashtext($1::text))")
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    let (open, open_bytes): (i64, Option<i64>) = sqlx::query_as(
        "select count(*), sum(total_size)::bigint from upload_sessions where owner_id = $1 and status = 'open'",
    )
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;
    if open >= MAX_OPEN_SESSIONS {
        return Err(AppError::Conflict(format!(
            "Zu viele offene Uploads (höchstens {MAX_OPEN_SESSIONS}) – laufende abschließen oder abbrechen"
        )));
    }
    if open_bytes.unwrap_or(0).max(0) as u64 + input.size > max.saturating_mul(2) {
        return Err(AppError::Conflict("Zu viele offene Uploads auf einmal – laufende abschließen oder abbrechen".into()));
    }
    let left = match input.kind {
        Kind::Media => media::quota_left(&mut tx, None).await?,
        Kind::Asset => assets::quota_left(&state, &mut tx, None).await?,
    };
    if left.is_some_and(|left| input.size > left) {
        return Err(not_enough_space(input.kind));
    }

    let target_id = Uuid::now_v7();
    let key = format!("{key_prefix}/{target_id}");
    let multipart_id = state.multipart.create_multipart(&StorePath::from(key.as_str())).await?;
    let inserted: Result<Row, sqlx::Error> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "insert into upload_sessions (owner_id, kind, target_id, storage_key, multipart_id, filename, content_type, total_size,
                                      part_size, meta, expires_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, now() + interval '{LIFETIME}')
         returning {ROW_COLUMNS}"
    )))
    .bind(user.id)
    .bind(input.kind.as_str())
    .bind(target_id)
    .bind(&key)
    .bind(&multipart_id)
    .bind(&filename)
    .bind(&content_type)
    .bind(input.size as i64)
    .bind(part_size as i32)
    .bind(DbJson(meta))
    .fetch_one(&mut *tx)
    .await;
    let row = match inserted {
        Ok(row) => row,
        Err(e) => {
            let _ = state.multipart.abort_multipart(&StorePath::from(key.as_str()), &multipart_id).await;
            return Err(e.into());
        }
    };
    if let Err(e) = tx.commit().await {
        abort_multipart(&state, &row).await;
        return Err(e.into());
    }
    Ok((StatusCode::CREATED, Json(row.session()?)))
}

/// Bytes reserved by open upload sessions of `kind` (except `exclude`), expired ones included until they are
/// aborted. Counted against the quota.
pub(crate) async fn reserved_bytes(conn: &mut sqlx::PgConnection, kind: &str, exclude: Option<Uuid>) -> AppResult<u64> {
    let (bytes,): (Option<i64>,) = sqlx::query_as(
        "select sum(total_size)::bigint from upload_sessions
         where kind = $1 and status = 'open' and ($2::uuid is null or id <> $2)",
    )
    .bind(kind)
    .bind(exclude)
    .fetch_one(&mut *conn)
    .await?;
    Ok(bytes.unwrap_or(0).max(0) as u64)
}

fn not_enough_space(kind: Kind) -> AppError {
    AppError::Conflict(match kind {
        Kind::Media => "Nicht genug Speicher für Medien frei".into(),
        Kind::Asset => "Nicht genug Speicher für Assets frei".into(),
    })
}

pub async fn get(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Session>> {
    let mut conn = state.db.acquire().await?;
    Ok(Json(load(&mut conn, &user, id, false).await?.session()?))
}

/// Stores part `number` (1-based). The body must have exactly the part's size: `part_size` bytes, the last part
/// the rest. Sending a part again replaces it.
pub async fn put_part(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, number)): Path<(Uuid, u64)>,
    body: Body,
) -> AppResult<Json<Session>> {
    let row = {
        let mut conn = state.db.acquire().await?;
        load(&mut conn, &user, id, false).await?
    };
    if row.status != "open" {
        return Err(AppError::Conflict("Der Upload ist bereits abgeschlossen".into()));
    }
    let count = row.count();
    if number == 0 || number > count {
        return Err(AppError::Validation(format!("Teil {number} gibt es nicht (1 bis {count})")));
    }
    let expected = expected_part_size(row.total_size as u64, row.part_size as u64, number);
    let bytes = read_part(body, expected).await?;
    if bytes.len() as u64 != expected {
        return Err(AppError::Validation(format!("Teil {number} muss genau {expected} Bytes haben, angekommen sind {}", bytes.len())));
    }
    let part = state.multipart.put_part(&row.path(), &row.multipart_id, (number - 1) as usize, PutPayload::from(bytes)).await?;
    let updated: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "update upload_sessions s
         set parts = s.parts || jsonb_build_object($2::text, jsonb_build_object('etag', $3::text, 'size', $4::bigint)),
             received_bytes = (select coalesce(sum((p.value ->> 'size')::bigint), 0)
                               from jsonb_each(s.parts || jsonb_build_object($2::text, jsonb_build_object('size', $4::bigint))) p)
         where id = $1 and status = 'open' and expires_at > now()
           and (select coalesce(sum((p.value ->> 'size')::bigint), 0)
                from jsonb_each(s.parts || jsonb_build_object($2::text, jsonb_build_object('size', $4::bigint))) p) <= s.total_size
         returning {ROW_COLUMNS}"
    )))
    .bind(id)
    .bind(number.to_string())
    .bind(&part.content_id)
    .bind(expected as i64)
    .fetch_optional(&state.db)
    .await?;
    let updated = updated.ok_or_else(|| AppError::Conflict("Der Upload ist abgeschlossen oder abgelaufen".into()))?;
    Ok(Json(updated.session()?))
}

/// Reads one part body into memory, refusing more than `expected` (≤ [`MAX_PART_SIZE`]) bytes.
async fn read_part(body: Body, expected: u64) -> AppResult<bytes::Bytes> {
    let mut stream = body.into_data_stream();
    let mut buf = bytes::BytesMut::with_capacity(expected as usize);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| AppError::Validation(format!("Upload abgebrochen: {e}")))?;
        if (buf.len() + chunk.len()) as u64 > expected {
            return Err(AppError::Validation(format!(
                "Der Teil ist zu groß (erwartet {expected} Bytes, höchstens {} MB pro Teil)",
                MAX_PART_SIZE / MIB
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf.freeze())
}

/// Joins the parts into the file and creates the media/asset (`201`, the same body as `POST /api/media` /
/// `POST /api/assets`). Calling it again after success returns the same object (`200`), so a client whose
/// connection dropped during completion can simply retry.
pub async fn complete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<(StatusCode, Json<Value>)> {
    let mut tx = state.db.begin().await?;
    let row = load(&mut tx, &user, id, true).await?;
    let kind = row.kind()?;
    if row.status == "completed" {
        tx.rollback().await?;
        return Ok((StatusCode::OK, Json(result(&state, kind, row.target_id).await?)));
    }
    user.grants.require_anywhere(kind.permission())?;
    let count = row.count();
    let missing: Vec<String> = (1..=count).filter(|n| !row.parts.0.contains_key(&n.to_string())).map(|n| n.to_string()).collect();
    if !missing.is_empty() {
        let mut list = missing.iter().take(10).cloned().collect::<Vec<_>>().join(", ");
        if missing.len() > 10 {
            list.push_str(", …");
        }
        return Err(AppError::Validation(format!("Es fehlen noch Teile: {list}")));
    }
    let size = row.total_size as u64;
    if row.received_bytes != row.total_size {
        return Err(AppError::Validation("Die Teile ergeben nicht die angekündigte Größe".into()));
    }

    // Quota check and the new row under the quota lock, then the multipart completion: if it fails, the
    // transaction rolls back and the session stays open.
    let left = match kind {
        Kind::Media => media::quota_left(&mut tx, Some(id)).await?,
        Kind::Asset => assets::quota_left(&state, &mut tx, Some(id)).await?,
    };
    if left.is_some_and(|left| size > left) {
        return Err(not_enough_space(kind));
    }
    match kind {
        Kind::Media => {
            let meta: MediaMeta = serde_json::from_value(row.meta.0.clone()).map_err(AppError::internal)?;
            let new = NewMedia {
                id: row.target_id,
                filename: &row.filename,
                content_type: &row.content_type,
                size,
                meta,
                key: &row.storage_key,
                owner: user.id,
            };
            media::insert_media(&mut tx, &new).await?;
        }
        Kind::Asset => {
            let meta: AssetMeta = serde_json::from_value(row.meta.0.clone()).map_err(AppError::internal)?;
            let new = NewAsset {
                id: row.target_id,
                filename: &row.filename,
                content_type: &row.content_type,
                size,
                meta: &meta,
                key: &row.storage_key,
                owner: user.id,
            };
            assets::insert_asset(&mut tx, &new).await?;
        }
    }
    let parts: Vec<PartId> = (1..=count).map(|n| PartId { content_id: row.parts.0[&n.to_string()].etag.clone() }).collect();
    state.multipart.complete_multipart(&row.path(), &row.multipart_id, parts).await?;
    let value = match kind {
        Kind::Media => {
            let m = media::finish_media(&state, &mut tx, row.target_id, &row.storage_key, &row.content_type, size).await?;
            serde_json::to_value(m).map_err(AppError::internal)?
        }
        Kind::Asset => Value::Null,
    };
    // Completed sessions stay a day so a retried `complete` still finds its result.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "update upload_sessions set status = 'completed', expires_at = now() + interval '{LIFETIME}' where id = $1"
    )))
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let value = if value.is_null() { result(&state, kind, row.target_id).await? } else { value };
    Ok((StatusCode::CREATED, Json(value)))
}

async fn result(state: &AppState, kind: Kind, id: Uuid) -> AppResult<Value> {
    match kind {
        Kind::Media => {
            let m: media::Media =
                sqlx::query_as(sqlx::AssertSqlSafe(format!("select {} from media where id = $1", media::MEDIA_COLUMNS)))
                    .bind(id)
                    .fetch_one(&state.db)
                    .await?;
            serde_json::to_value(m).map_err(AppError::internal)
        }
        Kind::Asset => serde_json::to_value(assets::load_asset(state, id).await?).map_err(AppError::internal),
    }
}

/// Aborts the upload: the parts are discarded (`204`). A completed session is just forgotten.
pub async fn abort(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    let row = load(&mut tx, &user, id, true).await?;
    if row.status == "open" {
        abort_multipart(&state, &row).await;
    }
    sqlx::query("delete from upload_sessions where id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn abort_multipart(state: &AppState, row: &Row) {
    if let Err(e) = state.multipart.abort_multipart(&row.path(), &row.multipart_id).await
        && !matches!(e, object_store::Error::NotFound { .. })
    {
        tracing::warn!(session = %row.id, error = %e, "aborting multipart upload failed");
    }
}

/// Aborts expired open sessions (their stored parts are deleted) and marks them so they stop reserving space.
async fn abort_expired(state: &AppState) -> AppResult<()> {
    let rows: Vec<Row> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("select {ROW_COLUMNS} from upload_sessions where status = 'open' and expires_at <= now()")))
            .fetch_all(&state.db)
            .await?;
    for row in rows {
        abort_multipart(state, &row).await;
        sqlx::query("delete from upload_sessions where id = $1 and status = 'open'").bind(row.id).execute(&state.db).await?;
    }
    Ok(())
}

/// Part of the daily media_cleanup job: aborts expired open sessions and forgets expired completed ones.
pub async fn cleanup(state: &AppState) -> AppResult<()> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("select {ROW_COLUMNS} from upload_sessions where expires_at <= now()")))
        .fetch_all(&state.db)
        .await?;
    for row in rows {
        if row.status == "open" {
            abort_multipart(state, &row).await;
        }
        sqlx::query("delete from upload_sessions where id = $1").bind(row.id).execute(&state.db).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_sizes() {
        let p = 8 * MIB;
        assert_eq!(part_count(1, p), 1);
        assert_eq!(part_count(p, p), 1);
        assert_eq!(part_count(p + 1, p), 2);
        assert_eq!(expected_part_size(p + 1, p, 1), p);
        assert_eq!(expected_part_size(p + 1, p, 2), 1);
        assert_eq!(expected_part_size(100, p, 1), 100);
        assert_eq!(expected_part_size(3 * p, p, 3), p);
    }
}
