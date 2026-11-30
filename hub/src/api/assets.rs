//! The team's asset library: folders and files (music, images, clips, overlays, fonts).

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::media::{FILE_CSP, essence};
use super::{UserRef, trimmed};
use crate::audit;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::storage::{self, clean_filename, content_type_for};

#[derive(Serialize, sqlx::FromRow)]
pub struct Folder {
    id: Uuid,
    parent_id: Option<Uuid>,
    name: String,
    asset_count: i64,
}

#[derive(Serialize)]
pub struct Asset {
    id: Uuid,
    folder_id: Option<Uuid>,
    name: String,
    kind: String,
    content_type: String,
    size: i64,
    duration_ms: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
    tags: Vec<String>,
    license_note: String,
    uploaded_by: UserRef,
    created_at: DateTime<Utc>,
    used_in: Vec<Value>,
}

#[derive(sqlx::FromRow)]
struct AssetRow {
    id: Uuid,
    folder_id: Option<Uuid>,
    name: String,
    kind: String,
    content_type: String,
    size: i64,
    duration_ms: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
    tags: Vec<String>,
    license_note: String,
    uploader_id: Uuid,
    uploader_name: String,
    uploader_email: String,
    created_at: DateTime<Utc>,
}

impl From<AssetRow> for Asset {
    fn from(r: AssetRow) -> Self {
        Asset {
            id: r.id,
            folder_id: r.folder_id,
            name: r.name,
            kind: r.kind,
            content_type: r.content_type,
            size: r.size,
            duration_ms: r.duration_ms,
            width: r.width,
            height: r.height,
            tags: r.tags,
            license_note: r.license_note,
            uploaded_by: UserRef { id: r.uploader_id, name: r.uploader_name, email: r.uploader_email },
            created_at: r.created_at,
            used_in: vec![],
        }
    }
}

const ASSET_SELECT: &str = "select a.id, a.folder_id, a.name, a.kind, a.content_type, a.size, a.duration_ms, a.width, a.height,
        a.tags, a.license_note, u.id as uploader_id, u.name as uploader_name, u.email as uploader_email, a.created_at
     from assets a join users u on u.id = a.uploaded_by";

pub(crate) async fn load_asset(state: &AppState, id: Uuid) -> AppResult<Asset> {
    let row: AssetRow = sqlx::query_as(sqlx::AssertSqlSafe(format!("{ASSET_SELECT} where a.id = $1"))).bind(id).fetch_one(&state.db).await?;
    Ok(row.into())
}

/// Types a browser could execute (HTML, SVG, XML documents, scripts). Such files are still accepted – the library
/// may hold e.g. SVG overlays or HTML templates – but they are stored as `application/octet-stream` (kind `other`),
/// so they are never served with an active type; downloads are attachments with a sandbox CSP anyway.
const ACTIVE_TYPES: [&str; 11] = [
    "text/html",
    "image/svg+xml",
    "application/xhtml+xml",
    "application/xml",
    "text/xml",
    "text/javascript",
    "application/javascript",
    "application/x-javascript",
    "application/ecmascript",
    "text/ecmascript",
    "application/wasm",
];
const ACTIVE_EXTENSIONS: [&str; 10] = [".html", ".htm", ".shtml", ".svg", ".svgz", ".xhtml", ".xht", ".xml", ".js", ".mjs"];

/// The type an asset is stored and served with: the MIME essence, neutralized for active content.
pub(crate) fn stored_type(filename: &str, sent: Option<&str>) -> String {
    let ct = essence(&content_type_for(filename, sent));
    let lower = filename.to_ascii_lowercase();
    if ct.is_empty() || ACTIVE_TYPES.contains(&ct.as_str()) || ACTIVE_EXTENSIONS.iter().any(|e| lower.ends_with(e)) {
        "application/octet-stream".to_owned()
    } else {
        ct
    }
}

pub(crate) fn kind_of(content_type: &str, filename: &str) -> &'static str {
    let lower = filename.to_ascii_lowercase();
    if content_type.starts_with("audio/") {
        "audio"
    } else if content_type.starts_with("image/") {
        "image"
    } else if content_type.starts_with("video/") {
        "video"
    } else if content_type.starts_with("font/") || [".ttf", ".otf", ".woff", ".woff2"].iter().any(|e| lower.ends_with(e)) {
        "font"
    } else {
        "other"
    }
}

// ---------- folders ----------

pub(crate) async fn load_folder(state: &AppState, id: Uuid) -> AppResult<Folder> {
    Ok(sqlx::query_as(
        "select f.id, f.parent_id, f.name, (select count(*) from assets a where a.folder_id = f.id) as asset_count
         from asset_folders f where f.id = $1",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await?)
}

pub async fn list_folders(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Folder>>> {
    user.grants.require_anywhere("asset.view")?;
    let rows = sqlx::query_as(
        "select f.id, f.parent_id, f.name, (select count(*) from assets a where a.folder_id = f.id) as asset_count
         from asset_folders f order by f.name",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct FolderInput {
    name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    parent_id: Option<Option<Uuid>>,
}

fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

fn folder_conflict(e: sqlx::Error) -> AppError {
    match AppError::from(e) {
        AppError::Conflict(m) if m.starts_with("Existiert") => AppError::Conflict("Hier gibt es schon einen Ordner mit diesem Namen".into()),
        other => other,
    }
}

pub async fn create_folder(State(state): State<AppState>, user: CurrentUser, Json(input): Json<FolderInput>) -> AppResult<(StatusCode, Json<Folder>)> {
    user.grants.require_anywhere("asset.upload")?;
    let name = trimmed(input.name.as_deref().unwrap_or(""), "Name", 80)?;
    let parent = input.parent_id.flatten();
    let (id,): (Uuid,) = sqlx::query_as("insert into asset_folders (name, parent_id) values ($1, $2) returning id")
        .bind(name)
        .bind(parent)
        .fetch_one(&state.db)
        .await
        .map_err(folder_conflict)?;
    Ok((StatusCode::CREATED, Json(load_folder(&state, id).await?)))
}

pub async fn update_folder(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<FolderInput>) -> AppResult<Json<Folder>> {
    user.grants.require_anywhere("asset.manage")?;
    load_folder(&state, id).await?;
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 80)).transpose()?;
    if let Some(Some(parent)) = input.parent_id {
        // A folder must not be moved into itself or one of its own subfolders.
        let (cycle,): (bool,) = sqlx::query_as(
            "with recursive up as (select id, parent_id from asset_folders where id = $2
                                   union all select f.id, f.parent_id from asset_folders f join up on f.id = up.parent_id)
             select exists (select 1 from up where id = $1)",
        )
        .bind(id)
        .bind(parent)
        .fetch_one(&state.db)
        .await?;
        if cycle {
            return Err(AppError::Validation("Ein Ordner kann nicht in sich selbst verschoben werden".into()));
        }
    }
    sqlx::query("update asset_folders set name = coalesce($2, name), parent_id = case when $3 then $4 else parent_id end where id = $1")
        .bind(id)
        .bind(name)
        .bind(input.parent_id.is_some())
        .bind(input.parent_id.flatten())
        .execute(&state.db)
        .await
        .map_err(folder_conflict)?;
    Ok(Json(load_folder(&state, id).await?))
}

pub async fn delete_folder(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.grants.require_anywhere("asset.manage")?;
    let (used,): (bool,) = sqlx::query_as(
        "select exists (select 1 from assets where folder_id = $1) or exists (select 1 from asset_folders where parent_id = $1)",
    )
    .bind(id)
    .fetch_one(&state.db)
    .await?;
    if used {
        return Err(AppError::Conflict("Der Ordner ist nicht leer".into()));
    }
    let r = sqlx::query("delete from asset_folders where id = $1").bind(id).execute(&state.db).await?;
    if r.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------- assets ----------

#[derive(Deserialize)]
pub struct ListQuery {
    folder_id: Option<String>,
    kind: Option<String>,
    q: Option<String>,
}

pub async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<Asset>>> {
    user.grants.require_anywhere("asset.view")?;
    let (root, folder) = match q.folder_id.as_deref() {
        None | Some("") => (false, None),
        Some("root") => (true, None),
        Some(id) => (false, Some(Uuid::parse_str(id).map_err(|_| AppError::Validation("Ungültige Ordner-ID".into()))?)),
    };
    let rows: Vec<AssetRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{ASSET_SELECT}
         where ($1 = false or a.folder_id is null)
           and ($2::uuid is null or a.folder_id = $2)
           and ($3::text is null or a.kind = $3)
           and ($4::text is null or a.name ilike '%' || $4 || '%' or $4 = any(a.tags))
         order by a.created_at desc limit 1000"
    )))
    .bind(root)
    .bind(folder)
    .bind(q.kind.filter(|k| !k.is_empty()))
    .bind(q.q.filter(|s| !s.trim().is_empty()).map(|s| s.trim().replace(['%', '_'], "")))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows.into_iter().map(Asset::from).collect()))
}

#[derive(Serialize)]
pub struct Usage {
    bytes: i64,
    quota_bytes: Option<u64>,
}

async fn used_bytes(state: &AppState) -> AppResult<i64> {
    let (bytes,): (Option<i64>,) = sqlx::query_as("select sum(size)::bigint from assets").fetch_one(&state.db).await?;
    Ok(bytes.unwrap_or(0))
}

pub async fn usage(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Usage>> {
    user.grants.require_anywhere("asset.view")?;
    Ok(Json(Usage { bytes: used_bytes(&state).await?, quota_bytes: state.cfg.asset_quota_bytes }))
}

#[derive(Deserialize)]
pub struct UploadQuery {
    filename: String,
    folder_id: Option<Uuid>,
    duration_ms: Option<i32>,
    width: Option<i32>,
    height: Option<i32>,
}

/// Takes the asset quota lock for the rest of the transaction and returns how many bytes are still free
/// (`None` = no quota): the quota minus stored assets minus what open upload sessions have reserved (except the
/// session `exclude`, which is being completed). `409` when nothing is left.
pub(crate) async fn quota_left(state: &AppState, tx: &mut sqlx::PgConnection, exclude: Option<Uuid>) -> AppResult<Option<u64>> {
    let Some(quota) = state.cfg.asset_quota_bytes else { return Ok(None) };
    sqlx::query("select pg_advisory_xact_lock(hashtext('fanout.asset_quota'))").execute(&mut *tx).await?;
    let (used,): (Option<i64>,) = sqlx::query_as("select sum(size)::bigint from assets").fetch_one(&mut *tx).await?;
    let reserved = super::uploads::reserved_bytes(tx, "asset", exclude).await?;
    let left = quota.saturating_sub(used.unwrap_or(0).max(0) as u64).saturating_sub(reserved);
    if left == 0 {
        return Err(AppError::Conflict("Der Speicher für Assets ist voll".into()));
    }
    Ok(Some(left))
}

/// Lowercase, trimmed, deduplicated tags (at most 40 characters each).
pub(crate) fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut tags: Vec<String> = tags.into_iter().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty() && t.len() <= 40).collect();
    tags.sort();
    tags.dedup();
    tags
}

pub(crate) fn check_license_note(note: &str) -> AppResult<()> {
    if note.chars().count() > 500 {
        return Err(AppError::Validation("Die Lizenz-Notiz ist zu lang".into()));
    }
    Ok(())
}

/// Metadata the client sends with an asset upload (query parameters or the upload session).
#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct AssetMeta {
    pub folder_id: Option<Uuid>,
    pub duration_ms: Option<i32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub license_note: String,
}

pub(crate) struct NewAsset<'a> {
    pub id: Uuid,
    pub filename: &'a str,
    pub content_type: &'a str,
    pub size: u64,
    pub meta: &'a AssetMeta,
    pub key: &'a str,
    pub owner: Uuid,
}

pub(crate) async fn insert_asset(conn: &mut sqlx::PgConnection, a: &NewAsset<'_>) -> AppResult<()> {
    sqlx::query(
        "insert into assets (id, folder_id, name, kind, content_type, size, duration_ms, width, height, tags, license_note,
                             storage_key, uploaded_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
    )
    .bind(a.id)
    .bind(a.meta.folder_id)
    .bind(a.filename)
    .bind(kind_of(a.content_type, a.filename))
    .bind(a.content_type)
    .bind(a.size as i64)
    .bind(a.meta.duration_ms.filter(|d| *d >= 0))
    .bind(a.meta.width.filter(|w| *w > 0))
    .bind(a.meta.height.filter(|h| *h > 0))
    .bind(&a.meta.tags)
    .bind(&a.meta.license_note)
    .bind(a.key)
    .bind(a.owner)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Single-request upload: the whole file as the request body. Behind a proxy with a read timeout or a size
/// limit, large files need the chunked upload sessions (`api::uploads`) instead.
pub async fn upload(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(q): Query<UploadQuery>,
    headers: HeaderMap,
    body: Body,
) -> AppResult<(StatusCode, Json<Asset>)> {
    user.grants.require_anywhere("asset.upload")?;
    let filename = clean_filename(&q.filename)?;
    if let Some(folder) = q.folder_id {
        load_folder(&state, folder).await?;
    }
    let content_type = stored_type(&filename, headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()));
    let id = Uuid::now_v7();
    let key = format!("assets/{id}");

    // Reserve first, upload second: under one advisory lock the remaining quota is checked and a row with the
    // most this upload may take is inserted, so concurrent uploads cannot together exceed the quota. The row
    // gets its real size after the upload and is removed again if the upload fails.
    let max = state.cfg.max_upload_bytes;
    let mut tx = state.db.begin().await?;
    let limit = quota_left(&state, &mut tx, None).await?.map_or(max, |left| left.min(max));
    let meta = AssetMeta { folder_id: q.folder_id, duration_ms: q.duration_ms, width: q.width, height: q.height, ..Default::default() };
    let new = NewAsset { id, filename: &filename, content_type: &content_type, size: limit, meta: &meta, key: &key, owner: user.id };
    insert_asset(&mut tx, &new).await?;
    tx.commit().await?;

    let size = match storage::put_stream(state.store.as_ref(), &key, body, limit).await {
        Ok(size) => size,
        Err(e) => {
            sqlx::query("delete from assets where id = $1").bind(id).execute(&state.db).await?;
            return Err(match e {
                AppError::Validation(m) if m.starts_with("Datei ist zu groß") && state.cfg.asset_quota_bytes.is_some() && limit < max => {
                    AppError::Conflict("Nicht genug Speicher für Assets frei".into())
                }
                other => other,
            });
        }
    };
    sqlx::query("update assets set size = $2 where id = $1").bind(id).bind(size as i64).execute(&state.db).await?;
    Ok((StatusCode::CREATED, Json(load_asset(&state, id).await?)))
}

async fn require_owner_or_manage(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<(String, String)> {
    let row: Option<(Uuid, String, String)> = sqlx::query_as("select uploaded_by, storage_key, name from assets where id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    let (owner, key, name) = row.ok_or(AppError::NotFound)?;
    if owner != user.id && !user.grants.has_anywhere("asset.manage") {
        return Err(AppError::Forbidden);
    }
    Ok((key, name))
}

#[derive(Deserialize)]
pub struct UpdateInput {
    name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    folder_id: Option<Option<Uuid>>,
    tags: Option<Vec<String>>,
    license_note: Option<String>,
}

pub async fn update(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(input): Json<UpdateInput>) -> AppResult<Json<Asset>> {
    require_owner_or_manage(&state, &user, id).await?;
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 200)).transpose()?;
    let tags = input.tags.map(normalize_tags);
    if let Some(note) = &input.license_note {
        check_license_note(note)?;
    }
    sqlx::query(
        "update assets set name = coalesce($2, name), folder_id = case when $3 then $4 else folder_id end,
                tags = coalesce($5, tags), license_note = coalesce($6, license_note)
         where id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(input.folder_id.is_some())
    .bind(input.folder_id.flatten())
    .bind(tags)
    .bind(input.license_note)
    .execute(&state.db)
    .await?;
    Ok(Json(load_asset(&state, id).await?))
}

pub async fn delete(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let (key, name) = require_owner_or_manage(&state, &user, id).await?;
    sqlx::query("delete from assets where id = $1").bind(id).execute(&state.db).await?;
    storage::delete(state.store.as_ref(), &key).await?;
    audit::record(&state.db, Some(user.id), "asset.delete", Some(name), json!({ "asset_id": id })).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn content(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Response> {
    user.grants.require_anywhere("asset.view")?;
    let row: Option<(String, String, i64, String)> = sqlx::query_as("select storage_key, content_type, size, name from assets where id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    let (key, content_type, size, name) = row.ok_or(AppError::NotFound)?;
    let mut response = storage::get_body(state.store.as_ref(), &key).await?.into_response();
    let h = response.headers_mut();
    // Rows from before the type neutralization may still carry an active type.
    let served = if ACTIVE_TYPES.contains(&essence(&content_type).as_str()) { "application/octet-stream".to_owned() } else { content_type };
    if let Ok(v) = HeaderValue::from_str(&served) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(FILE_CSP));
    let ascii: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).collect();
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{ascii}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(response)
}
