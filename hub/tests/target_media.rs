//! Per-target media (one video per platform format) and the media cleanup's view of what is still in use,
//! against a real PostgreSQL 18 (fresh database per test) and in-memory storage.
//! Run with `DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout cargo test`.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use fanout_hub::config::Config;
use fanout_hub::state::AppState;
use http_body_util::BodyExt;
use object_store::memory::InMemory;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN_EMAIL: &str = "admin@fanout.test";
const ADMIN_PASSWORD: &str = "admin-passwort-123";

async fn setup(pool: PgPool) -> (Router, AppState, String) {
    let mut cfg = Config::for_tests(String::new());
    cfg.bootstrap_admin = Some((ADMIN_EMAIL.into(), ADMIN_PASSWORD.into()));
    let state = AppState::new(pool, cfg, Arc::new(InMemory::new()));
    fanout_hub::auth::bootstrap_admin(&state).await.unwrap();
    let app = fanout_hub::router(state.clone());
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    (app, state, admin)
}

async fn call(app: &Router, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let req = match body {
        Some(b) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn login(app: &Router, email: &str, password: &str) -> String {
    let (status, body) = call(app, Method::POST, "/api/auth/login", None, Some(json!({ "email": email, "password": password }))).await;
    assert_eq!(status, StatusCode::OK, "login failed: {body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn create_user(app: &Router, admin: &str, email: &str, role: &str) -> String {
    let (_, roles) = call(app, Method::GET, "/api/admin/roles", Some(admin), None).await;
    let role = roles.as_array().unwrap().iter().find(|r| r["key"] == role).unwrap()["id"].clone();
    let body = json!({ "name": email, "email": email, "password": "sicheres-passwort-1", "role_ids": [role] });
    let (status, body) = call(app, Method::POST, "/api/admin/users", Some(admin), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    login(app, email, "sicheres-passwort-1").await
}

/// Uploads a file and returns its media id.
async fn upload(app: &Router, token: &str, filename: &str, content_type: &str) -> String {
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/media?filename={filename}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(vec![7u8; 512]))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice::<Value>(&bytes).unwrap()["id"].as_str().unwrap().to_owned()
}

async fn download_status(app: &Router, token: &str, id: &str) -> StatusCode {
    let req = Request::builder()
        .uri(format!("/api/media/{id}/content"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(req).await.unwrap().status()
}

async fn insert_channel(state: &AppState, platform: &str) -> Uuid {
    let token = state.crypto.encrypt("access-token").unwrap();
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into channels (platform, external_id, display_name, access_token, token_expires_at)
         values ($1, $2, $3, $4, now() + interval '30 days') returning id",
    )
    .bind(platform)
    .bind(format!("ext-{}", Uuid::new_v4()))
    .bind(format!("@{platform}-test"))
    .bind(token)
    .fetch_one(&state.db)
    .await
    .unwrap();
    id
}

fn target<'a>(post: &'a Value, platform: &str) -> &'a Value {
    post["targets"].as_array().unwrap().iter().find(|t| t["channel"]["platform"] == platform).unwrap()
}

async fn patch(app: &Router, token: &str, id: &str, body: Value) -> (StatusCode, Value) {
    call(app, Method::PATCH, &format!("/api/posts/{id}"), Some(token), Some(body)).await
}

#[sqlx::test(migrations = "./migrations")]
async fn targets_carry_their_own_video(pool: PgPool) {
    let (app, state, admin) = setup(pool).await;
    let youtube = insert_channel(&state, "youtube").await;
    let tiktok = insert_channel(&state, "tiktok").await;
    let wide = upload(&app, &admin, "wide.mp4", "video/mp4").await;
    let tall = upload(&app, &admin, "tall.mp4", "video/mp4").await;

    let (status, post) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({
            "title": "Zwei Formate", "description": "", "media_id": wide,
            "targets": [{ "channel_id": youtube }, { "channel_id": tiktok, "media_id": tall }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    let id = post["id"].as_str().unwrap().to_owned();
    // Every target reports the file it publishes; only TikTok has its own.
    assert_eq!(target(&post, "youtube")["media_id"], Value::Null);
    assert_eq!(target(&post, "youtube")["media"]["id"], wide.as_str());
    assert_eq!(target(&post, "tiktok")["media_id"], tall.as_str());
    assert_eq!(target(&post, "tiktok")["media"]["id"], tall.as_str());

    // Replacing the targets without media_id keeps their own files; null clears one.
    let (_, post) = patch(&app, &admin, &id, json!({ "targets": [{ "channel_id": youtube }, { "channel_id": tiktok, "options": { "disable_duet": true } }] })).await;
    assert_eq!(target(&post, "tiktok")["media_id"], tall.as_str());
    let (_, post) = patch(&app, &admin, &id, json!({ "targets": [{ "channel_id": youtube }, { "channel_id": tiktok, "media_id": null }] })).await;
    assert_eq!(target(&post, "tiktok")["media_id"], Value::Null);
    assert_eq!(target(&post, "tiktok")["media"]["id"], wide.as_str());

    // A changed video of an approved post needs a new approval – also when only a target's video changes.
    let (_, post) = call(&app, Method::POST, &format!("/api/posts/{id}/approve"), Some(&admin), None).await;
    assert_eq!(post["status"], "approved");
    let (status, post) =
        patch(&app, &admin, &id, json!({ "targets": [{ "channel_id": youtube }, { "channel_id": tiktok, "media_id": tall }] })).await;
    assert_eq!(status, StatusCode::OK, "{post}");
    assert_eq!(post["status"], "draft");
    assert_eq!(post["approved_by"], Value::Null);
    assert_eq!(target(&post, "tiktok")["media_id"], tall.as_str());

    // A different post video makes the per-target renders stale: they are cleared …
    let other = upload(&app, &admin, "neu.mp4", "video/mp4").await;
    let (_, post) = patch(&app, &admin, &id, json!({ "media_id": other })).await;
    assert_eq!(target(&post, "tiktok")["media_id"], Value::Null);
    assert_eq!(target(&post, "tiktok")["media"]["id"], other.as_str());
    // … unless the same request sets them again; the same post video changes nothing.
    let (_, post) = patch(&app, &admin, &id, json!({ "media_id": wide, "targets": [{ "channel_id": youtube }, { "channel_id": tiktok, "media_id": tall }] })).await;
    assert_eq!(target(&post, "tiktok")["media_id"], tall.as_str());
    let (_, post) = patch(&app, &admin, &id, json!({ "media_id": wide })).await;
    assert_eq!(target(&post, "tiktok")["media_id"], tall.as_str());

    // A target's own video is checked like the post's video.
    let image = upload(&app, &admin, "bild.png", "image/png").await;
    let (status, body) = patch(&app, &admin, &id, json!({ "targets": [{ "channel_id": tiktok, "media_id": image }] })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "an image is no video: {body}");
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;
    let theirs = upload(&app, &editor, "fremd.mp4", "video/mp4").await;
    let (status, body) = patch(&app, &admin, &id, json!({ "targets": [{ "channel_id": tiktok, "media_id": theirs }] })).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "someone else's upload: {body}");
    let (status, body) = patch(&app, &admin, &id, json!({ "targets": [{ "channel_id": tiktok, "media_id": Uuid::new_v4() }] })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // Once the editor uses it as a target's own video, people who can view that channel may download it.
    assert_eq!(download_status(&app, &admin, &theirs).await, StatusCode::NOT_FOUND);
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&editor),
        Some(json!({ "title": "Eigen", "description": "", "targets": [{ "channel_id": tiktok, "media_id": theirs }] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(download_status(&app, &admin, &theirs).await, StatusCode::OK);

    // post.duplicate keeps the per-target files.
    let (status, copy) =
        call(&app, Method::POST, "/api/commands/post.duplicate", Some(&admin), Some(json!({ "input": { "id": id }, "reason": "Test" }))).await;
    assert_eq!(status, StatusCode::OK, "{copy}");
    assert_eq!(target(&copy["result"], "tiktok")["media_id"], tall.as_str(), "{copy}");
    // post.update takes targets[].media_id as well.
    let input = json!({ "input": { "id": id, "targets": [{ "channel_id": tiktok, "media_id": null }] }, "reason": "Test" });
    let (status, updated) = call(&app, Method::POST, "/api/commands/post.update", Some(&admin), Some(input)).await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(target(&updated["result"], "tiktok")["media_id"], Value::Null);
}

#[sqlx::test(migrations = "./migrations")]
async fn publishing_uses_the_targets_video(pool: PgPool) {
    let (app, state, admin) = setup(pool).await;
    let tiktok = insert_channel(&state, "tiktok").await;
    let instagram = insert_channel(&state, "instagram").await;
    let tall = upload(&app, &admin, "tall.mp4", "video/mp4").await;
    let reel = upload(&app, &admin, "reel.mp4", "video/mp4").await;

    // No post video at all: schedulable as long as every target has its own.
    let (_, post) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({ "title": "Nur eigene", "description": "", "targets": [{ "channel_id": tiktok, "media_id": tall }, { "channel_id": instagram }] })),
    )
    .await;
    let id = post["id"].as_str().unwrap().to_owned();
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "Instagram has no video: {body}");
    patch(&app, &admin, &id, json!({ "targets": [{ "channel_id": tiktok }, { "channel_id": instagram, "media_id": reel }] })).await;
    let at = (chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), Some(json!({ "scheduled_at": at }))).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // The publish job reads the target's file: with it gone, the TikTok target fails although nothing else changed.
    sqlx::query("update media set deleted_at = now() where id = $1::uuid").bind(&tall).execute(&state.db).await.unwrap();
    sqlx::query(
        "update jobs set run_at = now() - interval '1 hour'
         where kind = 'publish' and target_id = (select id from post_targets where channel_id = $1)",
    )
    .bind(tiktok)
    .execute(&state.db)
    .await
    .unwrap();
    assert!(fanout_hub::scheduler::tick(&state).await.unwrap());
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&admin), None).await;
    let tt = target(&post, "tiktok");
    assert_eq!(tt["status"], "failed", "{tt}");
    assert!(tt["error"].as_str().unwrap().contains("gelöscht"), "{tt}");
    assert_eq!(target(&post, "instagram")["status"], "scheduled");
}
