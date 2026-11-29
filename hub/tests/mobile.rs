//! Integration tests for what the mobile PWA needs from the Hub: media streaming with range requests and
//! serving the app at `/m`.
//! Run with `DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout cargo test -p fanout-hub`.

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

const ADMIN_EMAIL: &str = "admin@fanout.test";
const ADMIN_PASSWORD: &str = "admin-passwort-123";

async fn setup_with(pool: PgPool, mobile_dir: Option<std::path::PathBuf>) -> Router {
    let mut cfg = Config::for_tests(String::new());
    cfg.bootstrap_admin = Some((ADMIN_EMAIL.into(), ADMIN_PASSWORD.into()));
    cfg.mobile_dir = mobile_dir;
    let state = AppState::new(pool, cfg, Arc::new(InMemory::new()));
    fanout_hub::auth::bootstrap_admin(&state).await.unwrap();
    fanout_hub::router(state)
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, bytes)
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
    let (status, _, bytes) = send(app, req).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn login(app: &Router, email: &str, password: &str) -> String {
    let (status, body) = call(app, Method::POST, "/api/auth/login", None, Some(json!({ "email": email, "password": password }))).await;
    assert_eq!(status, StatusCode::OK, "login failed: {body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn create_user(app: &Router, admin: &str, email: &str, role: &str) -> String {
    let (_, roles) = call(app, Method::GET, "/api/admin/roles", Some(admin), None).await;
    let role = roles.as_array().unwrap().iter().find(|r| r["key"] == role).unwrap()["id"].as_str().unwrap().to_owned();
    let (status, body) = call(
        app,
        Method::POST,
        "/api/admin/users",
        Some(admin),
        Some(json!({ "name": email, "email": email, "password": "sicheres-passwort-1", "role_ids": [role] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    login(app, email, "sicheres-passwort-1").await
}

async fn upload_video(app: &Router, token: &str, bytes: Vec<u8>) -> String {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/media?filename=clip.mp4")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "video/mp4")
        .body(Body::from(bytes))
        .unwrap();
    let (status, _, body) = send(app, req).await;
    assert_eq!(status, StatusCode::CREATED);
    let media: Value = serde_json::from_slice(&body).unwrap();
    media["id"].as_str().unwrap().to_owned()
}

fn get(path: &str, token: &str, range: Option<&str>) -> Request<Body> {
    let mut req = Request::builder().uri(path).header(header::AUTHORIZATION, format!("Bearer {token}"));
    if let Some(r) = range {
        req = req.header(header::RANGE, r);
    }
    req.body(Body::empty()).unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn media_stream_supports_ranges(pool: PgPool) {
    let app = setup_with(pool, None).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let id = upload_video(&app, &admin, bytes.clone()).await;
    let path = format!("/api/media/{id}/stream");

    // Whole file
    let (status, h, body) = send(&app, get(&path, &admin, None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, bytes);
    assert_eq!(h[header::ACCEPT_RANGES], "bytes");
    assert_eq!(h[header::CONTENT_TYPE], "video/mp4");
    assert_eq!(h[header::CONTENT_LENGTH], "1000");
    assert!(h[header::CACHE_CONTROL].to_str().unwrap().starts_with("private"));
    assert_eq!(h[header::CONTENT_SECURITY_POLICY], "sandbox; default-src 'none'");

    // Safari's probe
    let (status, h, body) = send(&app, get(&path, &admin, Some("bytes=0-1"))).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, &bytes[0..2]);
    assert_eq!(h[header::CONTENT_RANGE], "bytes 0-1/1000");
    assert_eq!(h[header::CONTENT_LENGTH], "2");

    // Open-ended and clamped ranges, suffix ranges
    let (status, h, body) = send(&app, get(&path, &admin, Some("bytes=990-"))).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, &bytes[990..]);
    assert_eq!(h[header::CONTENT_RANGE], "bytes 990-999/1000");
    let (_, h, body) = send(&app, get(&path, &admin, Some("bytes=500-5000"))).await;
    assert_eq!(body, &bytes[500..]);
    assert_eq!(h[header::CONTENT_RANGE], "bytes 500-999/1000");
    let (_, _, body) = send(&app, get(&path, &admin, Some("bytes=-100"))).await;
    assert_eq!(body, &bytes[900..]);

    // Unsatisfiable
    let (status, h, _) = send(&app, get(&path, &admin, Some("bytes=1000-"))).await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(h[header::CONTENT_RANGE], "bytes */1000");

    // Several ranges: the whole file
    let (status, _, body) = send(&app, get(&path, &admin, Some("bytes=0-1,5-9"))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), 1000);

    // Unknown media
    let (status, _, _) = send(&app, get(&format!("/api/media/{}/stream", uuid::Uuid::new_v4()), &admin, None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn media_stream_checks_permissions(pool: PgPool) {
    let app = setup_with(pool, None).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;
    let other_editor = create_user(&app, &admin, "zweite@fanout.test", "editor").await;

    // Without a session
    let req = Request::builder().uri(format!("/api/media/{}/stream", uuid::Uuid::new_v4())).body(Body::empty()).unwrap();
    assert_eq!(send(&app, req).await.0, StatusCode::UNAUTHORIZED);

    // Someone else's upload that no post uses: invisible, even with a range
    let id = upload_video(&app, &editor, vec![9u8; 64]).await;
    let path = format!("/api/media/{id}/stream");
    assert_eq!(send(&app, get(&path, &editor, Some("bytes=0-1"))).await.0, StatusCode::PARTIAL_CONTENT);
    assert_eq!(send(&app, get(&path, &admin, None)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send(&app, get(&path, &other_editor, Some("bytes=0-1"))).await.0, StatusCode::NOT_FOUND);

    // Once a post the others can view uses it, they can stream it
    let (status, post) =
        call(&app, Method::POST, "/api/posts", Some(&editor), Some(json!({ "title": "Clip", "description": "", "media_id": id, "targets": [] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    assert_eq!(send(&app, get(&path, &admin, Some("bytes=0-1"))).await.0, StatusCode::PARTIAL_CONTENT);
    assert_eq!(send(&app, get(&path, &other_editor, None)).await.0, StatusCode::OK);

    // Read-only roles can watch, too
    let viewer = create_user(&app, &admin, "viewer@fanout.test", "viewer").await;
    assert_eq!(send(&app, get(&path, &viewer, None)).await.0, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn mobile_app_is_served_at_m(pool: PgPool) {
    let dir = std::env::temp_dir().join(format!("fanout-mobile-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>mobil</title>").unwrap();
    std::fs::write(dir.join("assets/app-abc.js"), "console.log(1)").unwrap();
    std::fs::write(dir.join("sw.js"), "self.addEventListener('fetch', () => {})").unwrap();
    let app = setup_with(pool, Some(dir.clone())).await;
    let plain = |path: &str| Request::builder().uri(path).body(Body::empty()).unwrap();

    let (status, h, _) = send(&app, plain("/m")).await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(h[header::LOCATION], "/m/");

    let (status, h, body) = send(&app, plain("/m/")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(String::from_utf8(body).unwrap().contains("mobil"));
    assert_eq!(h[header::CACHE_CONTROL], "no-cache");

    // SPA fallback for client routes
    let (status, _, body) = send(&app, plain("/m/freigabe/123")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(String::from_utf8(body).unwrap().contains("mobil"));

    let (status, h, _) = send(&app, plain("/m/assets/app-abc.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(h[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));

    let (status, h, _) = send(&app, plain("/m/sw.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(h[header::CACHE_CONTROL], "no-cache");

    // The API is not shadowed
    let (status, _, _) = send(&app, plain("/health")).await;
    assert_eq!(status, StatusCode::OK);
    let _ = std::fs::remove_dir_all(dir);
}
