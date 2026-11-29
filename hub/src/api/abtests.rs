//! Title / thumbnail A/B tests on published YouTube videos (own rotation, see `engage::abtest`) and
//! setting a custom thumbnail on a YouTube video after publishing.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::audit;
use crate::auth::CurrentUser;
use crate::engage::abtest;
use crate::error::{AppError, AppResult};
use crate::platforms;
use crate::state::AppState;

const MAX_THUMBNAIL_BYTES: i64 = 50 * 1024 * 1024;

#[derive(Serialize)]
pub struct VariantOut {
    position: i32,
    title: Option<String>,
    thumbnail_media_id: Option<Uuid>,
    windows: i64,
    hours: f64,
    views: i64,
    views_per_hour: Option<f64>,
}

#[derive(Serialize)]
pub struct AbTest {
    id: Uuid,
    target_id: Uuid,
    post_id: Uuid,
    channel_id: Uuid,
    video_id: String,
    status: String,
    rotation_minutes: i32,
    duration_hours: i32,
    start_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    current_variant: Option<i32>,
    winner_variant: Option<i32>,
    clear_winner: Option<bool>,
    error: Option<String>,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    variants: Vec<VariantOut>,
}

#[derive(sqlx::FromRow)]
struct TestRow {
    id: Uuid,
    target_id: Uuid,
    post_id: Uuid,
    channel_id: Uuid,
    video_id: String,
    status: String,
    rotation_minutes: i32,
    duration_hours: i32,
    start_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    current_variant: Option<i32>,
    winner_variant: Option<i32>,
    clear_winner: Option<bool>,
    error: Option<String>,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

const TEST_SELECT: &str = "select a.id, a.target_id, t.post_id, a.channel_id, a.video_id, a.status, a.rotation_minutes, a.duration_hours,
        a.start_at, a.ends_at, a.current_variant, a.winner_variant, a.clear_winner, a.error, a.created_at, a.finished_at
 from ab_tests a join post_targets t on t.id = a.target_id";

async fn assemble(state: &AppState, r: TestRow) -> AppResult<AbTest> {
    let variants: Vec<(i32, Option<String>, Option<Uuid>)> =
        sqlx::query_as("select position, title, thumbnail_media_id from ab_test_variants where test_id = $1 order by position")
            .bind(r.id)
            .fetch_all(&state.db)
            .await?;
    let scores = abtest::scores(state, r.id).await?;
    let windows: Vec<(i32, i64)> =
        sqlx::query_as("select position, count(*) from ab_test_windows where test_id = $1 and ended_at is not null group by position")
            .bind(r.id)
            .fetch_all(&state.db)
            .await?;
    let variants = variants
        .into_iter()
        .map(|(position, title, thumbnail_media_id)| {
            let s = scores.iter().find(|s| s.position == position);
            VariantOut {
                position,
                title,
                thumbnail_media_id,
                windows: windows.iter().find(|w| w.0 == position).map_or(0, |w| w.1),
                hours: s.map_or(0.0, |s| s.hours),
                views: s.map_or(0, |s| s.views),
                views_per_hour: s.and_then(|s| s.per_hour()),
            }
        })
        .collect();
    Ok(AbTest {
        id: r.id,
        target_id: r.target_id,
        post_id: r.post_id,
        channel_id: r.channel_id,
        video_id: r.video_id,
        status: r.status,
        rotation_minutes: r.rotation_minutes,
        duration_hours: r.duration_hours,
        start_at: r.start_at,
        ends_at: r.ends_at,
        current_variant: r.current_variant,
        winner_variant: r.winner_variant,
        clear_winner: r.clear_winner,
        error: r.error,
        created_at: r.created_at,
        finished_at: r.finished_at,
        variants,
    })
}

async fn load(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<TestRow> {
    let r: TestRow =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{TEST_SELECT} where a.id = $1"))).bind(id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)?;
    if !user.grants.has_on("analytics.view", r.channel_id) && !user.grants.has_on("abtest.manage", r.channel_id) {
        return Err(AppError::NotFound);
    }
    Ok(r)
}

#[derive(Deserialize)]
pub struct ListQuery {
    target_id: Option<Uuid>,
    post_id: Option<Uuid>,
}

pub async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<AbTest>>> {
    user.grants.require_anywhere("analytics.view")?;
    let rows: Vec<TestRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{TEST_SELECT} where ($1::uuid is null or a.target_id = $1) and ($2::uuid is null or t.post_id = $2) order by a.created_at desc limit 200"
    )))
    .bind(q.target_id)
    .bind(q.post_id)
    .fetch_all(&state.db)
    .await?;
    let mut out = Vec::new();
    for r in rows.into_iter().filter(|r| user.grants.has_on("analytics.view", r.channel_id)) {
        out.push(assemble(&state, r).await?);
    }
    Ok(Json(out))
}

pub async fn get(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<AbTest>> {
    let r = load(&state, &user, id).await?;
    Ok(Json(assemble(&state, r).await?))
}

#[derive(Deserialize)]
pub struct VariantInput {
    title: Option<String>,
    thumbnail_media_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct CreateInput {
    target_id: Uuid,
    variants: Vec<VariantInput>,
    #[serde(default = "default_rotation")]
    rotation_minutes: i32,
    #[serde(default = "default_duration")]
    duration_hours: i32,
    start_at: Option<DateTime<Utc>>,
}

fn default_rotation() -> i32 {
    180
}

fn default_duration() -> i32 {
    7 * 24
}

/// A thumbnail must be the caller's own upload (or used by a post they can see), JPEG/PNG, ≤ 50 MB.
async fn check_thumbnail(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<()> {
    let row: Option<(String, i64, Option<Uuid>)> =
        sqlx::query_as("select content_type, size, uploaded_by from media where id = $1 and deleted_at is null").bind(id).fetch_optional(&state.db).await?;
    let (ct, size, owner) = row.ok_or_else(|| AppError::Validation("Thumbnail nicht gefunden".into()))?;
    if owner != Some(user.id) && !super::media::viewable_via_post(state, user, id).await? {
        return Err(AppError::Forbidden);
    }
    if !["image/jpeg", "image/png"].contains(&super::media::essence(&ct).as_str()) {
        return Err(AppError::Validation("Thumbnails müssen JPEG- oder PNG-Bilder sein".into()));
    }
    if size > MAX_THUMBNAIL_BYTES {
        return Err(AppError::Validation("Thumbnails dürfen höchstens 50 MB groß sein".into()));
    }
    Ok(())
}

/// A published YouTube video target: `(channel_id, video_id)`.
async fn youtube_video(state: &AppState, target_id: Uuid) -> AppResult<(Uuid, String, String, String)> {
    let row: Option<(Uuid, String, Option<String>, String, String)> = sqlx::query_as(
        "select t.channel_id, c.platform, t.remote_id, t.status, p.kind
         from post_targets t join channels c on c.id = t.channel_id join posts p on p.id = t.post_id where t.id = $1",
    )
    .bind(target_id)
    .fetch_optional(&state.db)
    .await?;
    let (channel, platform, remote, status, kind) = row.ok_or(AppError::NotFound)?;
    if platform != "youtube" || kind != "video" {
        return Err(AppError::Conflict("Nur für YouTube-Videos möglich".into()));
    }
    let video = remote.ok_or_else(|| AppError::Conflict("Das Video ist noch nicht bei YouTube".into()))?;
    Ok((channel, video, status, kind))
}

pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(input): Json<CreateInput>) -> AppResult<(StatusCode, Json<AbTest>)> {
    let (channel, video_id, status, _) = youtube_video(&state, input.target_id).await?;
    user.grants.require_on("abtest.manage", channel)?;
    if status != "published" {
        return Err(AppError::Conflict("Tests laufen nur auf veröffentlichten Videos".into()));
    }
    let n = input.variants.len();
    if !(2..=3).contains(&n) {
        return Err(AppError::Validation("Ein Test hat 2 oder 3 Varianten".into()));
    }
    let titles = input.variants.iter().filter(|v| v.title.as_deref().is_some_and(|t| !t.trim().is_empty())).count();
    let thumbs = input.variants.iter().filter(|v| v.thumbnail_media_id.is_some()).count();
    if (titles != 0 && titles != n) || (thumbs != 0 && thumbs != n) {
        return Err(AppError::Validation("Jede Variante braucht denselben Inhalt: alle einen Titel und/oder alle ein Thumbnail".into()));
    }
    if titles == 0 && thumbs == 0 {
        return Err(AppError::Validation("Gib je Variante einen Titel oder ein Thumbnail an".into()));
    }
    for v in &input.variants {
        if let Some(t) = &v.title {
            let t = t.trim();
            if t.chars().count() > 100 {
                return Err(AppError::Validation("Ein Titel darf höchstens 100 Zeichen haben".into()));
            }
            if t.contains('<') || t.contains('>') {
                return Err(AppError::Validation("Titel dürfen kein < oder > enthalten".into()));
            }
        }
        if let Some(m) = v.thumbnail_media_id {
            check_thumbnail(&state, &user, m).await?;
        }
    }
    if !(60..=10080).contains(&input.rotation_minutes) {
        return Err(AppError::Validation("Der Wechsel-Abstand muss zwischen 1 Stunde und 7 Tagen liegen".into()));
    }
    if !(2..=720).contains(&input.duration_hours) {
        return Err(AppError::Validation("Ein Test dauert 2 Stunden bis 30 Tage".into()));
    }
    if i64::from(input.duration_hours) * 60 < i64::from(input.rotation_minutes) * 2 * n as i64 {
        return Err(AppError::Validation("Die Laufzeit muss jeder Variante mindestens zwei Zeitfenster geben".into()));
    }
    let now = Utc::now();
    let start = input.start_at.filter(|s| *s > now).unwrap_or(now);
    if start > now + Duration::days(60) {
        return Err(AppError::Validation("Höchstens 60 Tage im Voraus planen".into()));
    }
    let ends = start + Duration::hours(input.duration_hours.into());
    // All planned/running tests together must fit the daily A/B budget at their rotation.
    let active: Vec<(i32,)> = sqlx::query_as("select rotation_minutes from ab_tests where status in ('planned', 'running')").fetch_all(&state.db).await?;
    let planned: i64 = active.iter().map(|(r,)| abtest::daily_units(*r)).sum::<i64>() + abtest::daily_units(input.rotation_minutes);
    if planned > abtest::UNITS_PER_DAY {
        return Err(AppError::Conflict(format!(
            "Zu viele Tests gleichzeitig: zusammen bräuchten sie rund {planned} YouTube-Einheiten am Tag (erlaubt sind {}) – seltener wechseln oder einen Test beenden",
            abtest::UNITS_PER_DAY
        )));
    }

    let mut tx = state.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into ab_tests (target_id, channel_id, video_id, rotation_minutes, duration_hours, start_at, ends_at, created_by)
         values ($1, $2, $3, $4, $5, $6, $7, $8) returning id",
    )
    .bind(input.target_id)
    .bind(channel)
    .bind(&video_id)
    .bind(input.rotation_minutes)
    .bind(input.duration_hours)
    .bind(start)
    .bind(ends)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("Für dieses Video läuft schon ein Test".into()),
        other => other,
    })?;
    for (i, v) in input.variants.iter().enumerate() {
        sqlx::query("insert into ab_test_variants (test_id, position, title, thumbnail_media_id) values ($1, $2, $3, $4)")
            .bind(id)
            .bind(i as i32)
            .bind(v.title.as_deref().map(str::trim).filter(|t| !t.is_empty()))
            .bind(v.thumbnail_media_id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("insert into jobs (kind, ref_id, run_at) values ('ab_test', $1, $2)").bind(id).bind(start).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "abtest.create", Some(id.to_string()), json!({ "target_id": input.target_id, "variants": n })).await;
    let r = load(&state, &user, id).await?;
    Ok((StatusCode::CREATED, Json(assemble(&state, r).await?)))
}

/// Stops a planned or running test; a running one goes back to the first variant.
pub async fn cancel(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<AbTest>> {
    let r = load(&state, &user, id).await?;
    user.grants.require_on("abtest.manage", r.channel_id)?;
    if r.status != "planned" && r.status != "running" {
        return Err(AppError::Conflict("Der Test ist schon beendet".into()));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query("delete from jobs where kind = 'ab_test' and ref_id = $1 and status = 'queued'").bind(id).execute(&mut *tx).await?;
    let (running,): (i64,) =
        sqlx::query_as("select count(*) from jobs where kind = 'ab_test' and ref_id = $1 and status = 'running'").bind(id).fetch_one(&mut *tx).await?;
    if running > 0 {
        return Err(AppError::Conflict("Der Test wechselt gerade die Variante – bitte gleich noch einmal versuchen".into()));
    }
    sqlx::query("update ab_tests set status = 'cancelled', finished_at = now() where id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("delete from ab_test_windows where test_id = $1 and ended_at is null").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    if r.status == "running" && r.current_variant != Some(0) {
        let auth = platforms::channel_auth(&state, r.channel_id).await?;
        let variants = abtest::variants(&state, id).await?;
        if let Some(first) = variants.first() {
            abtest::apply(&state, &auth, &r.video_id, first).await?;
            sqlx::query("update ab_tests set current_variant = 0 where id = $1").bind(id).execute(&state.db).await?;
        }
    }
    audit::record(&state.db, Some(user.id), "abtest.cancel", Some(id.to_string()), json!({})).await;
    let r = load(&state, &user, id).await?;
    Ok(Json(assemble(&state, r).await?))
}

#[derive(Deserialize)]
pub struct ThumbnailInput {
    media_id: Uuid,
}

/// Sets a custom thumbnail on a YouTube video that is already uploaded (scheduled or published).
pub async fn set_thumbnail(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((post_id, target_id)): Path<(Uuid, Uuid)>,
    Json(input): Json<ThumbnailInput>,
) -> AppResult<StatusCode> {
    let (owner,): (Uuid,) =
        sqlx::query_as("select post_id from post_targets where id = $1").bind(target_id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)?;
    if owner != post_id {
        return Err(AppError::NotFound);
    }
    let (channel, video_id, _, _) = youtube_video(&state, target_id).await?;
    user.grants.require_on("post.publish", channel)?;
    check_thumbnail(&state, &user, input.media_id).await?;
    let (key,): (String,) = sqlx::query_as("select storage_key from media where id = $1").bind(input.media_id).fetch_one(&state.db).await?;
    let active: (bool,) = sqlx::query_as("select exists (select 1 from ab_tests where target_id = $1 and status = 'running')")
        .bind(target_id)
        .fetch_one(&state.db)
        .await?;
    if active.0 {
        return Err(AppError::Conflict("Während eines Tests wechselt der Test das Thumbnail – erst den Test beenden".into()));
    }
    let auth = platforms::channel_auth(&state, channel).await?;
    platforms::youtube::set_thumbnail(&state, &auth, &video_id, &key).await?;
    audit::record(&state.db, Some(user.id), "target.thumbnail", Some(video_id), json!({ "media_id": input.media_id })).await;
    Ok(StatusCode::NO_CONTENT)
}
