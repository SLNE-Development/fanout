//! Chunked, resumable upload sessions (`/api/uploads`) against a real PostgreSQL and in-memory object storage.
//! Run with `DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout_up cargo test -p fanout-hub --test uploads`.
//! `seaweedfs_multipart` runs the same flow against the SeaweedFS of `deploy/compose.dev.yml` (ignored by default).

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use fanout_hub::config::{Config, S3Config};
use fanout_hub::state::AppState;
use http_body_util::BodyExt;
use object_store::ObjectStore;
use object_store::memory::InMemory;
use object_store::multipart::MultipartStore;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN_EMAIL: &str = "admin@fanout.test";
const ADMIN_PASSWORD: &str = "admin-passwort-123";
const MIB: usize = 1024 * 1024;
const PART: usize = 5 * MIB;

async fn setup_with<S: ObjectStore + MultipartStore>(pool: PgPool, store: Arc<S>) -> (Router, AppState) {
    let mut cfg = Config::for_tests(String::new());
    cfg.bootstrap_admin = Some((ADMIN_EMAIL.into(), ADMIN_PASSWORD.into()));
    let state = AppState::new(pool, cfg, store);
    fanout_hub::auth::bootstrap_admin(&state).await.unwrap();
    (fanout_hub::router(state.clone()), state)
}

async fn setup(pool: PgPool) -> (Router, AppState) {
    setup_with(pool, Arc::new(InMemory::new())).await
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Vec<u8>) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    (status, resp.into_body().collect().await.unwrap().to_bytes().to_vec())
}

async fn call(app: &Router, method: Method, path: &str, token: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(path).header(header::AUTHORIZATION, format!("Bearer {token}"));
    let req = match body {
        Some(b) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let (status, bytes) = send(app, req).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn put_part(app: &Router, token: &str, id: &str, n: usize, bytes: &[u8]) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::PUT)
        .uri(format!("/api/uploads/{id}/parts/{n}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(bytes.to_vec()))
        .unwrap();
    let (status, bytes) = send(app, req).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn login(app: &Router, email: &str, password: &str) -> String {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "email": email, "password": password }).to_string()))
        .unwrap();
    let (status, bytes) = send(app, req).await;
    assert_eq!(status, StatusCode::OK);
    serde_json::from_slice::<Value>(&bytes).unwrap()["token"].as_str().unwrap().to_owned()
}

async fn create_user(app: &Router, admin: &str, email: &str, role: &str) -> String {
    let (_, roles) = call(app, Method::GET, "/api/admin/roles", admin, None).await;
    let role = roles.as_array().unwrap().iter().find(|r| r["key"] == role).unwrap()["id"].clone();
    let body = json!({ "name": email, "email": email, "password": "sicheres-passwort-1", "role_ids": [role] });
    let (status, created) = call(app, Method::POST, "/api/admin/users", admin, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    login(app, email, "sicheres-passwort-1").await
}

/// Deterministic, non-repeating test data so a part in the wrong place would be noticed.
fn data(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i.wrapping_mul(31) ^ (i >> 9)) as u8).collect()
}

fn chunks(file: &[u8]) -> Vec<&[u8]> {
    file.chunks(PART).collect()
}

async fn create(app: &Router, token: &str, body: Value) -> (StatusCode, Value) {
    call(app, Method::POST, "/api/uploads", token, Some(body)).await
}

async fn full_media_flow(app: &Router, admin: &str) {
    let file = data(2 * PART + 12_345);
    let (status, session) = create(
        app,
        admin,
        json!({ "kind": "media", "filename": "C:\\Renders\\clip.mp4", "content_type": "video/mp4", "size": file.len(),
                "part_size": PART, "duration_ms": 42000, "width": 1080, "height": 1920 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{session}");
    assert_eq!(session["part_count"], 3);
    assert_eq!(session["filename"], "clip.mp4");
    let id = session["id"].as_str().unwrap().to_owned();
    let parts = chunks(&file);

    // Out of order; part 2 first with wrong bytes, then replaced.
    let (status, state) = put_part(app, admin, &id, 3, parts[2]).await;
    assert_eq!(status, StatusCode::OK, "{state}");
    assert_eq!(state["received_bytes"], 12_345);
    let wrong = vec![0u8; PART];
    assert_eq!(put_part(app, admin, &id, 2, &wrong).await.0, StatusCode::OK);
    let (status, state) = put_part(app, admin, &id, 2, parts[1]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state["received_bytes"].as_u64().unwrap(), (PART + 12_345) as u64);

    // Completing too early names the missing part; GET shows what arrived (resume).
    let (status, body) = call(app, Method::POST, &format!("/api/uploads/{id}/complete"), admin, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains('1'));
    let (status, state) = call(app, Method::GET, &format!("/api/uploads/{id}"), admin, None).await;
    assert_eq!(status, StatusCode::OK);
    let present: Vec<u64> = state["parts"].as_array().unwrap().iter().map(|p| p["number"].as_u64().unwrap()).collect();
    assert_eq!(present, vec![2, 3]);

    assert_eq!(put_part(app, admin, &id, 1, parts[0]).await.0, StatusCode::OK);
    let (status, media) = call(app, Method::POST, &format!("/api/uploads/{id}/complete"), admin, None).await;
    assert_eq!(status, StatusCode::CREATED, "{media}");
    assert_eq!(media["size"].as_u64().unwrap(), file.len() as u64);
    assert_eq!(media["content_type"], "video/mp4");
    assert_eq!(media["duration_ms"], 42000);
    assert_eq!(media["width"], 1080);
    let media_id = media["id"].as_str().unwrap().to_owned();

    // A retried complete returns the same media; parts are refused now.
    let (status, again) = call(app, Method::POST, &format!("/api/uploads/{id}/complete"), admin, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["id"], media_id.as_str());
    assert_eq!(put_part(app, admin, &id, 1, parts[0]).await.0, StatusCode::CONFLICT);

    let req = Request::builder()
        .uri(format!("/api/media/{media_id}/content"))
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .body(Body::empty())
        .unwrap();
    let (status, content) = send(app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert!(content == file, "downloaded content differs from the upload");
}

#[sqlx::test(migrations = "./migrations")]
async fn media_upload_in_parts(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    full_media_flow(&app, &admin).await;
}

#[sqlx::test(migrations = "./migrations")]
async fn part_and_session_validation(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;

    // Type, size limit (MAX_UPLOAD_BYTES = 50 MiB in tests), part size bounds.
    let (status, _) = create(&app, &admin, json!({ "kind": "media", "filename": "a.exe", "size": 10 })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = create(&app, &admin, json!({ "kind": "media", "filename": "a.mp4", "size": 51 * MIB })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().unwrap().contains("zu groß"), "{body}");
    let (status, _) = create(&app, &admin, json!({ "kind": "media", "filename": "a.mp4", "size": 10, "part_size": MIB })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = create(&app, &admin, json!({ "kind": "media", "filename": "a.mp4", "size": 0 })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, session) =
        create(&app, &admin, json!({ "kind": "media", "filename": "a.mp4", "size": PART + 10, "part_size": PART })).await;
    assert_eq!(status, StatusCode::CREATED);
    let id = session["id"].as_str().unwrap().to_owned();
    // Wrong sizes: a short non-last part, an oversized last part, a part number out of range.
    assert_eq!(put_part(&app, &admin, &id, 1, &[1u8; 100]).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put_part(&app, &admin, &id, 2, &[1u8; 11]).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put_part(&app, &admin, &id, 3, &[1u8; 10]).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put_part(&app, &admin, &id, 0, &[1u8; 10]).await.0, StatusCode::BAD_REQUEST);
    let (status, state) = put_part(&app, &admin, &id, 2, &[1u8; 10]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state["received_bytes"], 10);
}

#[sqlx::test(migrations = "./migrations")]
async fn sessions_belong_to_their_owner_and_can_be_aborted(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;

    let (_, session) = create(&app, &admin, json!({ "kind": "media", "filename": "a.mp4", "size": 100 })).await;
    let id = session["id"].as_str().unwrap().to_owned();
    assert_eq!(call(&app, Method::GET, &format!("/api/uploads/{id}"), &editor, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(put_part(&app, &editor, &id, 1, &[1u8; 100]).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, Method::POST, &format!("/api/uploads/{id}/complete"), &editor, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, Method::DELETE, &format!("/api/uploads/{id}"), &editor, None).await.0, StatusCode::NOT_FOUND);

    assert_eq!(put_part(&app, &admin, &id, 1, &[1u8; 100]).await.0, StatusCode::OK);
    assert_eq!(call(&app, Method::DELETE, &format!("/api/uploads/{id}"), &admin, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, Method::GET, &format!("/api/uploads/{id}"), &admin, None).await.0, StatusCode::NOT_FOUND);
    let (count,): (i64,) = sqlx::query_as("select count(*) from media").fetch_one(&state.db).await.unwrap();
    assert_eq!(count, 0);

    // Expired sessions are gone for the client and aborted by the cleanup.
    let (_, session) = create(&app, &admin, json!({ "kind": "media", "filename": "b.mp4", "size": 100 })).await;
    let id = session["id"].as_str().unwrap().to_owned();
    sqlx::query("update upload_sessions set expires_at = now() - interval '1 minute'").execute(&state.db).await.unwrap();
    assert_eq!(put_part(&app, &admin, &id, 1, &[1u8; 100]).await.0, StatusCode::NOT_FOUND);
    fanout_hub::api::uploads::cleanup(&state).await.unwrap();
    let (count,): (i64,) = sqlx::query_as("select count(*) from upload_sessions").fetch_one(&state.db).await.unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn asset_upload_with_metadata_and_quota(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (_, folder) = call(&app, Method::POST, "/api/assets/folders", &admin, Some(json!({ "name": "Musik" }))).await;

    // Quota in tests: 10 MiB of assets.
    let (status, body) = create(&app, &admin, json!({ "kind": "asset", "filename": "big.mov", "size": 11 * MIB })).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    // An unknown folder is a validation error, not 404 (clients read 404 as "no upload sessions").
    let (status, _) = create(&app, &admin, json!({ "kind": "asset", "filename": "a.wav", "size": 10, "folder_id": uuid::Uuid::new_v4() })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let file = data(PART + 777);
    let (status, session) = create(
        &app,
        &admin,
        json!({ "kind": "asset", "filename": "loop.wav", "content_type": "audio/wav", "size": file.len(), "part_size": PART,
                "folder_id": folder["id"], "duration_ms": 134000, "tags": ["Winter", " musik ", "winter"],
                "license_note": "CC-BY 4.0" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{session}");
    let id = session["id"].as_str().unwrap().to_owned();
    let parts = chunks(&file);
    assert_eq!(put_part(&app, &admin, &id, 2, parts[1]).await.0, StatusCode::OK);
    assert_eq!(put_part(&app, &admin, &id, 1, parts[0]).await.0, StatusCode::OK);

    // The open session reserves its size: a single-request upload cannot take the space meanwhile.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/assets?filename=filler.bin")
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .body(Body::from(vec![0u8; 5 * MIB]))
        .unwrap();
    assert_eq!(send(&app, req).await.0, StatusCode::CONFLICT);
    let (status, asset) = call(&app, Method::POST, &format!("/api/uploads/{id}/complete"), &admin, None).await;
    assert_eq!(status, StatusCode::CREATED, "{asset}");
    assert_eq!(asset["kind"], "audio");
    assert_eq!(asset["folder_id"], folder["id"]);
    assert_eq!(asset["tags"], json!(["musik", "winter"]));
    assert_eq!(asset["license_note"], "CC-BY 4.0");
    assert_eq!(asset["duration_ms"], 134000);
    let req = Request::builder()
        .uri(format!("/api/assets/{}/content", asset["id"].as_str().unwrap()))
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .body(Body::empty())
        .unwrap();
    let (status, content) = send(&app, req).await;
    assert_eq!(status, StatusCode::OK);
    assert!(content == file);
}

#[sqlx::test(migrations = "./migrations")]
async fn agent_tokens_may_use_sessions(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (status, created) = call(&app, Method::POST, "/api/me/tokens", &admin, Some(json!({ "name": "agent", "kind": "agent" }))).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let agent = created["token"].as_str().unwrap().to_owned();

    let (status, session) = create(&app, &agent, json!({ "kind": "media", "filename": "a.png", "size": 3 })).await;
    assert_eq!(status, StatusCode::CREATED, "{session}");
    let id = session["id"].as_str().unwrap().to_owned();
    assert_eq!(put_part(&app, &agent, &id, 1, b"abc").await.0, StatusCode::OK);
    let (status, media) = call(&app, Method::POST, &format!("/api/uploads/{id}/complete"), &agent, None).await;
    assert_eq!(status, StatusCode::CREATED, "{media}");
    assert_eq!(media["content_type"], "image/png");
    let (_, other) = create(&app, &agent, json!({ "kind": "media", "filename": "b.mp4", "size": 3 })).await;
    let other = other["id"].as_str().unwrap().to_owned();
    assert_eq!(call(&app, Method::DELETE, &format!("/api/uploads/{other}"), &agent, None).await.0, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "./migrations")]
async fn parallel_sessions_reserve_the_quota(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;

    // Asset quota in tests: 10 MiB. Three users race for 4 MiB each: only two fit.
    let tokens = [admin.clone(), editor.clone(), admin.clone()];
    let results = futures::future::join_all(
        tokens.iter().map(|t| create(&app, t, json!({ "kind": "asset", "filename": "a.wav", "size": 4 * MIB }))),
    )
    .await;
    let created: Vec<&Value> = results.iter().filter(|(s, _)| *s == StatusCode::CREATED).map(|(_, b)| b).collect();
    assert_eq!(created.len(), 2, "{results:?}");
    assert!(results.iter().any(|(s, _)| *s == StatusCode::CONFLICT));
    // Sequentially as well: 2 MiB are left, 3 MiB do not fit, 2 MiB do.
    assert_eq!(create(&app, &editor, json!({ "kind": "asset", "filename": "b.wav", "size": 3 * MIB })).await.0, StatusCode::CONFLICT);
    let (status, small) = create(&app, &editor, json!({ "kind": "asset", "filename": "b.wav", "size": 2 * MIB })).await;
    assert_eq!(status, StatusCode::CREATED);

    // Aborting gives the reservation back; an expired session does not hold it either.
    let first = created[0]["id"].as_str().unwrap().to_owned();
    let owner = if results[0].0 == StatusCode::CREATED { &admin } else { &editor };
    assert_eq!(call(&app, Method::DELETE, &format!("/api/uploads/{first}"), owner, None).await.0, StatusCode::NO_CONTENT);
    sqlx::query("update upload_sessions set expires_at = now() - interval '1 second' where id = $1")
        .bind(uuid::Uuid::parse_str(small["id"].as_str().unwrap()).unwrap())
        .execute(&state.db)
        .await
        .unwrap();
    let (status, body) = create(&app, &editor, json!({ "kind": "asset", "filename": "c.wav", "size": 6 * MIB })).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[sqlx::test(migrations = "./migrations")]
async fn open_sessions_per_user_are_capped(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;

    // Bytes: at most 2 × MAX_UPLOAD_BYTES (50 MiB in tests) open per user.
    let big = json!({ "kind": "media", "filename": "a.mp4", "size": 45 * MIB });
    let (_, one) = create(&app, &admin, big.clone()).await;
    assert_eq!(create(&app, &admin, big.clone()).await.0, StatusCode::CREATED);
    let (status, body) = create(&app, &admin, big.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(create(&app, &editor, big.clone()).await.0, StatusCode::CREATED, "the cap is per user");
    let one = one["id"].as_str().unwrap().to_owned();
    assert_eq!(call(&app, Method::DELETE, &format!("/api/uploads/{one}"), &admin, None).await.0, StatusCode::NO_CONTENT);

    // Count: at most 4 open sessions per user.
    for _ in 0..3 {
        assert_eq!(create(&app, &admin, json!({ "kind": "media", "filename": "s.mp4", "size": 10 })).await.0, StatusCode::CREATED);
    }
    let (status, body) = create(&app, &admin, json!({ "kind": "media", "filename": "s.mp4", "size": 10 })).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // Parts do not extend the lifetime: it stays 24 h from creation.
    let (_, s) = create(&app, &editor, json!({ "kind": "media", "filename": "t.mp4", "size": 10 })).await;
    let id = uuid::Uuid::parse_str(s["id"].as_str().unwrap()).unwrap();
    sqlx::query("update upload_sessions set created_at = now() - interval '23 hours', expires_at = now() + interval '1 hour' where id = $1")
        .bind(id)
        .execute(&state.db)
        .await
        .unwrap();
    assert_eq!(put_part(&app, &editor, &id.to_string(), 1, &[1u8; 10]).await.0, StatusCode::OK);
    let (left,): (f64,) = sqlx::query_as("select extract(epoch from expires_at - now())::float8 from upload_sessions where id = $1")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert!(left < 3601.0, "expires_at was extended: {left}");
}

/// The same flow against the SeaweedFS of `deploy/compose.dev.yml` (S3 multipart for real). Needs the container
/// on 127.0.0.1:8333 with bucket `fanout`: `cargo test -p fanout-hub --test uploads -- --ignored`.
#[sqlx::test(migrations = "./migrations")]
#[ignore = "needs SeaweedFS from deploy/compose.dev.yml"]
async fn seaweedfs_multipart(pool: PgPool) {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_owned());
    let store = fanout_hub::storage::s3(&S3Config {
        endpoint: env("FANOUT_TEST_S3_ENDPOINT", "http://127.0.0.1:8333"),
        bucket: env("FANOUT_TEST_S3_BUCKET", "fanout"),
        access_key: env("FANOUT_TEST_S3_ACCESS_KEY", "fanout-dev"),
        secret_key: env("FANOUT_TEST_S3_SECRET_KEY", "fanout-dev-secret"),
        region: "us-east-1".into(),
    })
    .unwrap();
    let (app, _) = setup_with(pool, store).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    full_media_flow(&app, &admin).await;
}
