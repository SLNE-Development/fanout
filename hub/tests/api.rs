//! End-to-end tests of the HTTP API against a real PostgreSQL 18 (one fresh database per test, see `sqlx::test`)
//! and in-memory object storage. Run with `DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout cargo test`.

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

async fn setup(pool: PgPool) -> (Router, AppState) {
    let mut cfg = Config::for_tests(String::new());
    cfg.bootstrap_admin = Some((ADMIN_EMAIL.into(), ADMIN_PASSWORD.into()));
    let state = AppState::new(pool, cfg, Arc::new(InMemory::new()));
    fanout_hub::auth::bootstrap_admin(&state).await.unwrap();
    (fanout_hub::router(state.clone()), state)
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
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

async fn upload(app: &Router, token: &str, path: &str, content_type: &str, bytes: Vec<u8>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(bytes))
        .unwrap();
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

async fn role_id(app: &Router, token: &str, key: &str) -> String {
    let (_, roles) = call(app, Method::GET, "/api/admin/roles", Some(token), None).await;
    roles.as_array().unwrap().iter().find(|r| r["key"] == key).unwrap()["id"].as_str().unwrap().to_owned()
}

async fn create_user(app: &Router, admin: &str, email: &str, role: &str) -> String {
    let role = role_id(app, admin, role).await;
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

#[sqlx::test(migrations = "./migrations")]
async fn login_me_logout(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let (status, _) = call(&app, Method::POST, "/api/auth/login", None, Some(json!({ "email": ADMIN_EMAIL, "password": "falsch-falsch-falsch" }))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let token = login(&app, "  ADMIN@fanout.test ", ADMIN_PASSWORD).await;
    let (status, me) = call(&app, Method::GET, "/api/me", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    let perms: Vec<&str> = me["permissions"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(perms.contains(&"user.manage") && perms.contains(&"post.publish"));

    let (status, _) = call(&app, Method::POST, "/api/auth/logout", Some(&token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::GET, "/api/me", Some(&token), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn login_lockout_after_five_failures(pool: PgPool) {
    let (app, _) = setup(pool).await;
    for _ in 0..5 {
        let (status, _) = call(&app, Method::POST, "/api/auth/login", None, Some(json!({ "email": ADMIN_EMAIL, "password": "nope" }))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, body) = call(&app, Method::POST, "/api/auth/login", None, Some(json!({ "email": ADMIN_EMAIL, "password": ADMIN_PASSWORD }))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "too_many_attempts");
}

#[sqlx::test(migrations = "./migrations")]
async fn permissions_are_enforced(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;

    let (status, body) = call(&app, Method::GET, "/api/admin/users", Some(&editor), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "forbidden");

    let (status, post) = call(&app, Method::POST, "/api/posts", Some(&editor), Some(json!({ "title": "Entwurf", "description": "", "targets": [] }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let id = post["id"].as_str().unwrap();
    let (status, _) = call(&app, Method::POST, &format!("/api/posts/{id}/approve"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{id}/submit"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "in_review");

    // Deactivated users are logged out and cannot log in again.
    let (_, users) = call(&app, Method::GET, "/api/admin/users", Some(&admin), None).await;
    let editor_id = users.as_array().unwrap().iter().find(|u| u["email"] == "editor@fanout.test").unwrap()["id"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::PATCH, &format!("/api/admin/users/{editor_id}"), Some(&admin), Some(json!({ "is_active": false }))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::GET, "/api/me", Some(&editor), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, Method::POST, "/api/auth/login", None, Some(json!({ "email": "editor@fanout.test", "password": "sicheres-passwort-1" }))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn channel_scoped_roles_via_groups(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let tiktok = insert_channel(&state, "tiktok").await;
    let youtube = insert_channel(&state, "youtube").await;
    let viewer = create_user(&app, &admin, "agentur@fanout.test", "viewer").await;

    let (_, me) = call(&app, Method::GET, "/api/me", Some(&viewer), None).await;
    let user_id = me["id"].as_str().unwrap().to_owned();
    let (status, group) = call(&app, Method::POST, "/api/admin/groups", Some(&admin), Some(json!({ "name": "Agentur Extern" }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let group_id = group["id"].as_str().unwrap();
    call(&app, Method::PUT, &format!("/api/admin/groups/{group_id}/members"), Some(&admin), Some(json!({ "user_ids": [user_id] }))).await;
    let publisher = role_id(&app, &admin, "publisher").await;
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/admin/assignments",
        Some(&admin),
        Some(json!({ "role_id": publisher, "group_id": group_id, "channel_id": tiktok })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (_, me) = call(&app, Method::GET, "/api/me", Some(&viewer), None).await;
    let global: Vec<&str> = me["permissions"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!global.contains(&"post.publish"));
    let on_tiktok: Vec<&str> = me["channel_permissions"][tiktok.to_string()].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(on_tiktok.contains(&"post.publish"));
    let on_youtube: Vec<&str> = me["channel_permissions"][youtube.to_string()].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!on_youtube.contains(&"post.publish"));

    // Posting to TikTok works, adding YouTube is refused.
    let (status, _) = call(&app, Method::POST, "/api/posts", Some(&viewer), Some(json!({ "title": "Nur TikTok", "description": "", "targets": [{ "channel_id": tiktok, "options": {} }] }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = call(&app, Method::POST, "/api/posts", Some(&viewer), Some(json!({ "title": "Beide", "description": "", "targets": [{ "channel_id": tiktok }, { "channel_id": youtube }] }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "./migrations")]
async fn channel_scoped_editor_keeps_own_channelless_draft(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let tiktok = insert_channel(&state, "tiktok").await;
    let youtube = insert_channel(&state, "youtube").await;
    let (status, user) = call(
        &app,
        Method::POST,
        "/api/admin/users",
        Some(&admin),
        Some(json!({ "name": "Nur TikTok", "email": "tiktok@fanout.test", "password": "sicheres-passwort-1", "role_ids": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{user}");
    let editor_role = role_id(&app, &admin, "editor").await;
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/admin/assignments",
        Some(&admin),
        Some(json!({ "role_id": editor_role, "user_id": user["id"], "channel_id": tiktok })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let editor = login(&app, "tiktok@fanout.test", "sicheres-passwort-1").await;
    let other = create_user(&app, &admin, "other@fanout.test", "editor").await;

    // "Neuer Post" in the Studio creates the draft before any channel is chosen.
    let (status, post) = call(&app, Method::POST, "/api/posts", Some(&editor), Some(json!({ "title": "Entwurf", "description": "", "targets": [] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    let id = post["id"].as_str().unwrap();
    let (status, _) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = call(&app, Method::GET, "/api/posts", Some(&editor), None).await;
    assert!(list.as_array().unwrap().iter().any(|p| p["id"] == id));
    let (status, _) = call(&app, Method::POST, &format!("/api/posts/{id}/comments"), Some(&editor), Some(json!({ "body": "Notiz" }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&editor), Some(json!({ "title": "Umbenannt" }))).await;
    assert_eq!(status, StatusCode::OK);
    // A channel she may not post to is still refused; her own channel works.
    let (status, _) = call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&editor), Some(json!({ "targets": [{ "channel_id": youtube, "options": {} }] }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&editor), Some(json!({ "targets": [{ "channel_id": tiktok, "options": {} }] }))).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Owner-type permissions only: deleting even her own channel-less draft still needs the global grant.
    let (status, own) = call(&app, Method::POST, "/api/posts", Some(&editor), Some(json!({ "title": "Zweiter", "description": "", "targets": [] }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let own_id = own["id"].as_str().unwrap();
    let (status, _) = call(&app, Method::POST, &format!("/api/posts/{own_id}/submit"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::DELETE, &format!("/api/posts/{own_id}"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Someone else's channel-less draft stays invisible to a channel-scoped user …
    let (status, foreign) = call(&app, Method::POST, "/api/posts", Some(&other), Some(json!({ "title": "Fremd", "description": "", "targets": [] }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let foreign_id = foreign["id"].as_str().unwrap();
    let (status, _) = call(&app, Method::GET, &format!("/api/posts/{foreign_id}"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // … and one who may see it (global viewer, editor/publisher only on TikTok) still cannot change it.
    let (status, reader) = call(
        &app,
        Method::POST,
        "/api/admin/users",
        Some(&admin),
        Some(json!({ "name": "Leser", "email": "leser@fanout.test", "password": "sicheres-passwort-1", "role_ids": [role_id(&app, &admin, "viewer").await] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{reader}");
    for role in ["editor", "publisher"] {
        let role = role_id(&app, &admin, role).await;
        let (status, _) = call(&app, Method::POST, "/api/admin/assignments", Some(&admin), Some(json!({ "role_id": role, "user_id": reader["id"], "channel_id": tiktok }))).await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let reader = login(&app, "leser@fanout.test", "sicheres-passwort-1").await;
    let (status, _) = call(&app, Method::GET, &format!("/api/posts/{foreign_id}"), Some(&reader), None).await;
    assert_eq!(status, StatusCode::OK);
    for (method, path, body) in [
        (Method::PATCH, format!("/api/posts/{foreign_id}"), Some(json!({ "title": "Gekapert" }))),
        (Method::POST, format!("/api/posts/{foreign_id}/submit"), None),
        (Method::POST, format!("/api/posts/{foreign_id}/approve"), None),
        (Method::DELETE, format!("/api/posts/{foreign_id}"), None),
    ] {
        let (status, body) = call(&app, method.clone(), &path, Some(&reader), body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {body}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn last_admin_assignment_cannot_be_removed(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (_, users) = call(&app, Method::GET, "/api/admin/users", Some(&admin), None).await;
    let assignment = users[0]["assignments"][0]["id"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::DELETE, &format!("/api/admin/assignments/{assignment}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&app, Method::PATCH, &format!("/api/admin/users/{}", users[0]["id"].as_str().unwrap()), Some(&admin), Some(json!({ "is_active": false }))).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "./migrations")]
async fn post_workflow_from_upload_to_schedule(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let youtube = insert_channel(&state, "youtube").await;
    let tiktok = insert_channel(&state, "tiktok").await;

    let (status, media) = upload(&app, &admin, "/api/media?filename=teaser.mp4&duration_ms=42000&width=1080&height=1920", "video/mp4", vec![7u8; 300_000]).await;
    assert_eq!(status, StatusCode::CREATED, "{media}");
    assert_eq!(media["size"], 300_000);
    let (status, _) = upload(&app, &admin, "/api/media?filename=evil.exe", "application/octet-stream", vec![1, 2, 3]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, post) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({
            "title": "Winter-Drop Teaser",
            "description": "Bald da. #winterdrop",
            "campaign": "Winter-Drop 2026",
            "media_id": media["id"],
            "cover": { "kind": "frame", "time_ms": 3200 },
            "targets": [
                { "channel_id": youtube, "options": { "privacy": "public", "tags": ["winter"] } },
                { "channel_id": tiktok, "options": { "privacy_level": "SELF_ONLY" } }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    let id = post["id"].as_str().unwrap().to_owned();
    let yt = post["targets"].as_array().unwrap().iter().find(|t| t["channel"]["platform"] == "youtube").unwrap();
    assert_eq!(yt["options"]["category_id"], "22");

    let (status, bad) = call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&admin), Some(json!({ "targets": [{ "channel_id": tiktok, "options": { "disable_duet": "ja" } }] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");

    let (status, _) = call(&app, Method::POST, &format!("/api/posts/{id}/submit"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    let at = (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339();
    let (status, scheduled) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), Some(json!({ "scheduled_at": at }))).await;
    assert_eq!(status, StatusCode::OK, "{scheduled}");
    assert_eq!(scheduled["status"], "scheduled");
    assert!(scheduled["approved_by"]["email"] == ADMIN_EMAIL);

    // YouTube uploads right away, TikTok waits for the release time.
    let jobs: Vec<(String, bool)> = sqlx::query_as(
        "select c.platform, j.run_at <= now() + interval '1 minute' from jobs j join post_targets t on t.id = j.target_id
         join channels c on c.id = t.channel_id where j.kind = 'publish' order by c.platform",
    )
    .fetch_all(&state.db)
    .await
    .unwrap();
    assert_eq!(jobs, vec![("tiktok".to_owned(), false), ("youtube".to_owned(), true)]);

    let (status, _) = call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&admin), Some(json!({ "title": "Neu" }))).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, back) = call(&app, Method::POST, &format!("/api/posts/{id}/unschedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(back["status"], "approved");
    let (queued,): (i64,) = sqlx::query_as("select count(*) from jobs where kind = 'publish'").fetch_one(&state.db).await.unwrap();
    assert_eq!(queued, 0);

    let (status, list) = call(&app, Method::GET, "/api/posts?campaign=Winter-Drop%202026", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (_, campaigns) = call(&app, Method::GET, "/api/posts/campaigns", Some(&admin), None).await;
    assert_eq!(campaigns, json!([{ "name": "Winter-Drop 2026", "count": 1 }]));
}

#[sqlx::test(migrations = "./migrations")]
async fn failed_publish_marks_target_and_post(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let tiktok = insert_channel(&state, "tiktok").await;
    let (_, post) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "Ohne Video", "description": "", "targets": [{ "channel_id": tiktok }] }))).await;
    let id = post["id"].as_str().unwrap();
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a post without video cannot be scheduled: {body}");

    // A publish job whose video vanished fails for good and marks target and post.
    let (status, media) = upload(&app, &admin, "/api/media?filename=a.mp4", "video/mp4", vec![1u8; 1000]).await;
    assert_eq!(status, StatusCode::CREATED);
    call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&admin), Some(json!({ "media_id": media["id"] }))).await;
    let (status, _) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query("update media set deleted_at = now()").execute(&state.db).await.unwrap();
    sqlx::query("update jobs set run_at = now() - interval '1 second' where kind = 'publish'").execute(&state.db).await.unwrap();
    while fanout_hub::scheduler::tick(&state).await.unwrap() {
        let (left,): (i64,) = sqlx::query_as("select count(*) from jobs where kind = 'publish' and status = 'queued' and run_at <= now()")
            .fetch_one(&state.db)
            .await
            .unwrap();
        if left == 0 {
            break;
        }
    }
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&admin), None).await;
    assert_eq!(post["targets"][0]["status"], "failed");
    assert_eq!(post["status"], "failed");
    assert!(post["targets"][0]["error"].as_str().unwrap().contains("gelöscht"));
}

#[sqlx::test(migrations = "./migrations")]
async fn asset_library(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (status, folder) = call(&app, Method::POST, "/api/assets/folders", Some(&admin), Some(json!({ "name": "Musik" }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let folder_id = folder["id"].as_str().unwrap().to_owned();
    let (status, dup) = call(&app, Method::POST, "/api/assets/folders", Some(&admin), Some(json!({ "name": "Musik" }))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{dup}");
    let (status, child) = call(&app, Method::POST, "/api/assets/folders", Some(&admin), Some(json!({ "name": "Lizenziert", "parent_id": folder_id }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = call(&app, Method::PATCH, &format!("/api/assets/folders/{folder_id}"), Some(&admin), Some(json!({ "parent_id": child["id"] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "no cycles");

    let (status, asset) = upload(&app, &admin, &format!("/api/assets?filename=loop.wav&folder_id={folder_id}&duration_ms=134000"), "audio/wav", vec![0u8; 2048]).await;
    assert_eq!(status, StatusCode::CREATED, "{asset}");
    assert_eq!(asset["kind"], "audio");
    let id = asset["id"].as_str().unwrap();
    let (status, updated) = call(&app, Method::PATCH, &format!("/api/assets/{id}"), Some(&admin), Some(json!({ "tags": ["Winter", "winter", " loop "], "license_note": "Musik-Abo" }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["tags"], json!(["loop", "winter"]));
    let (_, found) = call(&app, Method::GET, "/api/assets?q=winter&kind=audio", Some(&admin), None).await;
    assert_eq!(found.as_array().unwrap().len(), 1);

    let (status, _) = call(&app, Method::DELETE, &format!("/api/assets/folders/{folder_id}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "folder is not empty");

    // The test quota is 10 MB.
    let (status, full) = upload(&app, &admin, "/api/assets?filename=big.mov", "video/quicktime", vec![0u8; 11 * 1024 * 1024]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{full}");
    let (_, usage) = call(&app, Method::GET, "/api/assets/usage", Some(&admin), None).await;
    assert_eq!(usage["bytes"], 2048);

    let req = Request::builder().uri(format!("/api/assets/{id}/content")).header(header::AUTHORIZATION, format!("Bearer {admin}")).body(Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.into_body().collect().await.unwrap().to_bytes().len(), 2048);
}

#[sqlx::test(migrations = "./migrations")]
async fn signed_media_urls(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (_, media) = upload(&app, &admin, "/api/media?filename=a.mp4", "video/mp4", vec![5u8; 64]).await;
    let id = media["id"].as_str().unwrap();
    let exp = chrono::Utc::now().timestamp() + 600;
    let sig = state.crypto.sign_media(id, exp);
    let get = |uri: String| {
        let app = app.clone();
        async move { app.oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap().status() }
    };
    assert_eq!(get(format!("/public/media/{id}?exp={exp}&sig={sig}")).await, StatusCode::OK);
    assert_eq!(get(format!("/public/media/{id}?exp={}&sig={sig}", exp + 1)).await, StatusCode::NOT_FOUND);
    let old = chrono::Utc::now().timestamp() - 10;
    assert_eq!(get(format!("/public/media/{id}?exp={old}&sig={}", state.crypto.sign_media(id, old))).await, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn analytics_from_snapshots(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let tiktok = insert_channel(&state, "tiktok").await;
    let (_, post) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "BTS", "description": "", "targets": [{ "channel_id": tiktok }] }))).await;
    let target = post["targets"][0]["id"].as_str().unwrap();
    sqlx::query("update post_targets set status = 'published', remote_id = '123', published_at = now() - interval '3 days' where id = $1::uuid")
        .bind(target)
        .execute(&state.db)
        .await
        .unwrap();
    for (days_ago, views) in [(2, 1000_i64), (1, 3000), (0, 4500)] {
        sqlx::query("insert into metric_snapshots (target_id, at, views, likes, comments, shares) values ($1::uuid, now() - make_interval(days => $2), $3, 10, 1, 2)")
            .bind(target)
            .bind(days_ago)
            .bind(views)
            .execute(&state.db)
            .await
            .unwrap();
    }
    let (status, o) = call(&app, Method::GET, "/api/analytics/overview", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{o}");
    assert_eq!(o["totals"]["views"], 4500);
    assert_eq!(o["by_platform"][0]["platform"], "tiktok");
    let daily_sum: i64 = o["daily"].as_array().unwrap().iter().map(|d| d["tiktok"].as_i64().unwrap()).sum();
    assert_eq!(daily_sum, 4500);
    assert_eq!(o["top_posts"][0]["title"], "BTS");

    let (status, detail) = call(&app, Method::GET, &format!("/api/analytics/posts/{}", post["id"].as_str().unwrap()), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["targets"][0]["series"].as_array().unwrap().len(), 3);
    assert_eq!(detail["targets"][0]["latest"]["views"], 4500);
}

// ---------- security: privilege escalation, CSRF, last admin ----------

async fn sec_me_id(app: &Router, token: &str) -> String {
    let (_, me) = call(app, Method::GET, "/api/me", Some(token), None).await;
    me["id"].as_str().unwrap().to_owned()
}

async fn sec_create_role(app: &Router, admin: &str, key: &str, permissions: &[&str]) -> String {
    let (status, role) =
        call(app, Method::POST, "/api/admin/roles", Some(admin), Some(json!({ "key": key, "name": key, "permissions": permissions }))).await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    role["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrations = "./migrations")]
async fn sec_privilege_escalation_is_refused(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let admin_id = sec_me_id(&app, &admin).await;
    let admin_role = role_id(&app, &admin, "admin").await;
    sec_create_role(&app, &admin, "usermgr", &["admin.access", "user.manage"]).await;
    let manager = create_user(&app, &admin, "manager@fanout.test", "usermgr").await;
    let manager_id = sec_me_id(&app, &manager).await;

    // assigning the admin role to oneself
    let (status, body) = call(&app, Method::POST, "/api/admin/assignments", Some(&manager), Some(json!({ "role_id": admin_role, "user_id": manager_id }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    // a role with permissions the manager lacks
    let editor_role = role_id(&app, &admin, "editor").await;
    let (status, _) = call(&app, Method::POST, "/api/admin/assignments", Some(&manager), Some(json!({ "role_id": editor_role, "user_id": manager_id }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // creating an admin user
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/admin/users",
        Some(&manager),
        Some(json!({ "name": "Evil", "email": "evil@fanout.test", "password": "sicheres-passwort-1", "role_ids": [admin_role] })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // resetting the admin's password / deactivating the admin
    let (status, _) =
        call(&app, Method::PATCH, &format!("/api/admin/users/{admin_id}"), Some(&manager), Some(json!({ "password": "uebernommen-123456" }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, Method::PATCH, &format!("/api/admin/users/{admin_id}"), Some(&manager), Some(json!({ "is_active": false }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;

    // ...but managing a less privileged user still works
    let (status, plain) = call(
        &app,
        Method::POST,
        "/api/admin/users",
        Some(&manager),
        Some(json!({ "name": "Plain", "email": "plain@fanout.test", "password": "sicheres-passwort-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{plain}");
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/api/admin/users/{}", plain["id"].as_str().unwrap()),
        Some(&manager),
        Some(json!({ "password": "neues-passwort-123" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // role.manage cannot widen roles beyond what the caller holds, nor edit its own role
    let rolemgr_role = sec_create_role(&app, &admin, "rolemgr", &["admin.access", "role.manage"]).await;
    let rolemgr = create_user(&app, &admin, "roles@fanout.test", "rolemgr").await;
    let (status, _) = call(
        &app,
        Method::PATCH,
        &format!("/api/admin/roles/{rolemgr_role}"),
        Some(&rolemgr),
        Some(json!({ "permissions": ["admin.access", "role.manage", "user.manage"] })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) =
        call(&app, Method::PATCH, &format!("/api/admin/roles/{rolemgr_role}"), Some(&rolemgr), Some(json!({ "name": "Umbenannt" }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/admin/roles",
        Some(&rolemgr),
        Some(json!({ "key": "sneaky", "name": "Sneaky", "permissions": ["user.manage"] })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/admin/roles",
        Some(&rolemgr),
        Some(json!({ "key": "harmless", "name": "Harmless", "permissions": ["admin.access"] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

async fn sec_cookie_call(app: &Router, method: Method, path: &str, token: &str, headers: &[(&str, &str)], body: Option<Value>) -> StatusCode {
    let mut req = Request::builder().method(method).uri(path).header(header::COOKIE, format!("fanout_session={token}"));
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let req = match body {
        Some(b) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    app.clone().oneshot(req).await.unwrap().status()
}

#[sqlx::test(migrations = "./migrations")]
async fn sec_cookie_writes_need_matching_origin(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let token = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let group = |name: &str| Some(json!({ "name": name }));

    assert_eq!(sec_cookie_call(&app, Method::GET, "/api/me", &token, &[], None).await, StatusCode::OK);
    assert_eq!(sec_cookie_call(&app, Method::POST, "/api/admin/groups", &token, &[], group("A")).await, StatusCode::FORBIDDEN);
    assert_eq!(
        sec_cookie_call(&app, Method::POST, "/api/admin/groups", &token, &[("origin", "https://evil.example")], group("B")).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        sec_cookie_call(&app, Method::POST, "/api/admin/groups", &token, &[("sec-fetch-site", "cross-site")], group("C")).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        sec_cookie_call(&app, Method::POST, "/api/admin/groups", &token, &[("origin", "http://localhost:8080")], group("D")).await,
        StatusCode::CREATED
    );
    assert_eq!(
        sec_cookie_call(&app, Method::POST, "/api/admin/groups", &token, &[("sec-fetch-site", "same-origin")], group("E")).await,
        StatusCode::CREATED
    );
    // bearer requests need no Origin
    let (status, _) = call(&app, Method::POST, "/api/admin/groups", Some(&token), group("F")).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[sqlx::test(migrations = "./migrations")]
async fn sec_last_admin_via_group_cannot_be_removed(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let admin_id = sec_me_id(&app, &admin).await;
    let admin_role = role_id(&app, &admin, "admin").await;
    let (_, group) = call(&app, Method::POST, "/api/admin/groups", Some(&admin), Some(json!({ "name": "Admins" }))).await;
    let group_id = group["id"].as_str().unwrap().to_owned();
    let (status, group_assignment) =
        call(&app, Method::POST, "/api/admin/assignments", Some(&admin), Some(json!({ "role_id": admin_role, "group_id": group_id }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) =
        call(&app, Method::PUT, &format!("/api/admin/groups/{group_id}/members"), Some(&admin), Some(json!({ "user_ids": [admin_id] }))).await;
    assert_eq!(status, StatusCode::OK);

    // the direct assignment may go – the admin stays admin via the group
    let (_, users) = call(&app, Method::GET, "/api/admin/users", Some(&admin), None).await;
    let direct = users[0]["assignments"][0]["id"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::DELETE, &format!("/api/admin/assignments/{direct}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // every way of removing the group-based admin rights is refused
    let (status, body) =
        call(&app, Method::PUT, &format!("/api/admin/groups/{group_id}/members"), Some(&admin), Some(json!({ "user_ids": [] }))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, _) =
        call(&app, Method::PUT, &format!("/api/admin/users/{admin_id}/groups"), Some(&admin), Some(json!({ "group_ids": [] }))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(&app, Method::DELETE, &format!("/api/admin/groups/{group_id}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) =
        call(&app, Method::DELETE, &format!("/api/admin/assignments/{}", group_assignment["id"].as_str().unwrap()), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, me) = call(&app, Method::GET, "/api/me", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(me["permissions"].as_array().unwrap().iter().any(|p| p == "user.manage"));
}

// ---------- post/media hardening (security review) ----------

async fn media_raw_get(app: &Router, token: &str, id: &str) -> axum::response::Response {
    let req = Request::builder().uri(format!("/api/media/{id}/content")).header(header::AUTHORIZATION, format!("Bearer {token}")).body(Body::empty()).unwrap();
    app.clone().oneshot(req).await.unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn hard_unschedule_needs_scheduled_post(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let tiktok = insert_channel(&state, "tiktok").await;
    let (_, post) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "Entwurf", "description": "", "targets": [{ "channel_id": tiktok }] }))).await;
    let id = post["id"].as_str().unwrap();
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{id}/unschedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&admin), None).await;
    assert_eq!(post["status"], "draft");
}

#[sqlx::test(migrations = "./migrations")]
async fn hard_media_types_and_download_headers(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>".to_vec();
    let (status, body) = upload(&app, &admin, "/api/media?filename=cover.png", "image/svg+xml; charset=utf-8", svg.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = upload(&app, &admin, "/api/media?filename=page.html", "text/html", b"<script>alert(1)</script>".to_vec()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Subtitles get their type from the extension, whatever was sent, and are served as a sandboxed download.
    let (status, vtt) = upload(&app, &admin, "/api/media?filename=de.vtt", "text/html", b"WEBVTT\n\n00:00.000 --> 00:01.000\nHallo\n".to_vec()).await;
    assert_eq!(status, StatusCode::CREATED, "{vtt}");
    assert_eq!(vtt["content_type"], "text/vtt");
    let resp = media_raw_get(&app, &admin, vtt["id"].as_str().unwrap()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let h = resp.headers();
    assert_eq!(h[header::CONTENT_TYPE], "text/vtt");
    assert!(h[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment"));
    assert_eq!(h[header::CONTENT_SECURITY_POLICY], "sandbox; default-src 'none'");

    let (status, video) = upload(&app, &admin, "/api/media?filename=a.mp4", "video/mp4; codecs=avc1", vec![1u8; 64]).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(video["content_type"], "video/mp4");
    let resp = media_raw_get(&app, &admin, video["id"].as_str().unwrap()).await;
    assert!(resp.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("inline"));
    assert_eq!(resp.headers()[header::CONTENT_SECURITY_POLICY], "sandbox; default-src 'none'");
}

#[sqlx::test(migrations = "./migrations")]
async fn hard_media_references_are_checked(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;
    let youtube = insert_channel(&state, "youtube").await;

    let (_, theirs) = upload(&app, &editor, "/api/media?filename=geheim.mp4", "video/mp4", vec![3u8; 128]).await;
    let theirs = theirs["id"].as_str().unwrap().to_owned();
    // Someone else's upload can be neither downloaded nor attached to a post …
    assert_eq!(media_raw_get(&app, &admin, &theirs).await.status(), StatusCode::NOT_FOUND);
    let (status, body) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "Fremd", "description": "", "media_id": theirs, "targets": [] }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // … until it is part of a post the caller can see.
    let (status, post) = call(&app, Method::POST, "/api/posts", Some(&editor), Some(json!({ "title": "Eigen", "description": "", "media_id": theirs, "targets": [] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    assert_eq!(media_raw_get(&app, &admin, &theirs).await.status(), StatusCode::OK);

    // Cover and captions must have the right file type.
    let (_, video) = upload(&app, &admin, "/api/media?filename=a.mp4", "video/mp4", vec![1u8; 64]).await;
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({ "title": "Cover", "description": "", "media_id": video["id"], "cover": { "kind": "image", "media_id": video["id"] }, "targets": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a video is no cover: {body}");
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({ "title": "Captions", "description": "", "targets": [{ "channel_id": youtube, "options": { "captions": [{ "media_id": video["id"], "language": "de", "name": "Deutsch" }] } }] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a video is no subtitle: {body}");
    let (_, png) = upload(&app, &admin, "/api/media?filename=cover.png", "image/png", vec![9u8; 256]).await;
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({ "title": "Cover", "description": "", "media_id": video["id"], "cover": { "kind": "image", "media_id": png["id"] }, "targets": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[sqlx::test(migrations = "./migrations")]
async fn hard_analytics_dates_are_bounded(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (status, body) = call(&app, Method::GET, "/api/analytics/overview?to=3000-01-01", Some(&admin), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = call(&app, Method::GET, "/api/analytics/export?from=1900-01-01&to=1900-01-02", Some(&admin), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "./migrations")]
async fn hard_double_retry_queues_one_job(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let tiktok = insert_channel(&state, "tiktok").await;
    let (_, media) = upload(&app, &admin, "/api/media?filename=a.mp4", "video/mp4", vec![1u8; 64]).await;
    let (_, post) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "Retry", "description": "", "media_id": media["id"], "targets": [{ "channel_id": tiktok }] }))).await;
    let id = post["id"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query("delete from jobs where kind = 'publish'").execute(&state.db).await.unwrap();
    sqlx::query("update post_targets set status = 'failed', error = 'kaputt'").execute(&state.db).await.unwrap();
    sqlx::query("update posts set status = 'failed'").execute(&state.db).await.unwrap();
    let target = post["targets"][0]["id"].as_str().unwrap();

    let path = format!("/api/posts/{id}/targets/{target}/retry");
    let ((a, _), (b, _)) = futures::future::join(
        call(&app, Method::POST, &path, Some(&admin), None),
        call(&app, Method::POST, &path, Some(&admin), None),
    )
    .await;
    let mut statuses = vec![a, b];
    statuses.sort();
    assert_eq!(statuses, vec![StatusCode::OK, StatusCode::CONFLICT]);
    let (jobs,): (i64,) = sqlx::query_as("select count(*) from jobs where kind = 'publish'").fetch_one(&state.db).await.unwrap();
    assert_eq!(jobs, 1);
}

// ---------- follow-up review: deletions, job retries and campaign counts respect scope ----------

#[sqlx::test(migrations = "./migrations")]
async fn review_scope_checks(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;

    // A user manager may not strip the admin of their role.
    let (status, role) = call(
        &app,
        Method::POST,
        "/api/admin/roles",
        Some(&admin),
        Some(json!({ "key": "user-manager", "name": "User-Manager", "permissions": ["admin.access", "user.manage", "post.view"] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    let manager = create_user(&app, &admin, "um@fanout.test", "user-manager").await;
    let (_, users) = call(&app, Method::GET, "/api/admin/users", Some(&admin), None).await;
    let admin_assignment = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["email"] == ADMIN_EMAIL)
        .unwrap()["assignments"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _) = call(&app, Method::DELETE, &format!("/api/admin/assignments/{admin_assignment}"), Some(&manager), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Campaign counts only include visible posts.
    let tiktok = insert_channel(&state, "tiktok").await;
    let youtube = insert_channel(&state, "youtube").await;
    call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "A", "description": "", "campaign": "Geheim", "targets": [{ "channel_id": youtube }] }))).await;
    let scoped = create_user(&app, &admin, "scoped@fanout.test", "analyst").await;
    let (_, me) = call(&app, Method::GET, "/api/me", Some(&scoped), None).await;
    sqlx::query("delete from role_assignments where user_id = $1::uuid").bind(me["id"].as_str().unwrap()).execute(&state.db).await.unwrap();
    sqlx::query("insert into role_assignments (role_id, user_id, channel_id) select id, $1::uuid, $2 from roles where key = 'viewer'")
        .bind(me["id"].as_str().unwrap())
        .bind(tiktok)
        .execute(&state.db)
        .await
        .unwrap();
    let (status, campaigns) = call(&app, Method::GET, "/api/posts/campaigns", Some(&scoped), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(campaigns, json!([]));

    // Retrying a failed publish job needs post.publish on its channel, audit.view alone is not enough.
    let (_, post) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "B", "description": "", "targets": [{ "channel_id": tiktok }] }))).await;
    let target = post["targets"][0]["id"].as_str().unwrap();
    let (job,): (Uuid,) = sqlx::query_as("insert into jobs (kind, status, post_id, target_id) values ('publish', 'failed', $1::uuid, $2::uuid) returning id")
        .bind(post["id"].as_str().unwrap())
        .bind(target)
        .fetch_one(&state.db)
        .await
        .unwrap();
    call(
        &app,
        Method::POST,
        "/api/admin/roles",
        Some(&admin),
        Some(json!({ "key": "auditor", "name": "Auditor", "permissions": ["admin.access", "audit.view"] })),
    )
    .await;
    let auditor = create_user(&app, &admin, "audit@fanout.test", "auditor").await;
    let (status, _) = call(&app, Method::POST, &format!("/api/admin/jobs/{job}/retry"), Some(&auditor), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, Method::POST, &format!("/api/admin/jobs/{job}/retry"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
}

// ---------- platform apps: OAuth credentials entered in the admin UI (write-only, encrypted) ----------

#[sqlx::test(migrations = "./migrations")]
async fn platform_app_credentials_are_write_only(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let client_id = "1234-yt-client.apps.googleusercontent.com";
    let secret = "GOCSPX-super-geheim-987";

    // not configured: GET says so, OAuth start is a conflict pointing at the admin UI
    let (status, list) = call(&app, Method::GET, "/api/admin/platforms", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    let yt = list.as_array().unwrap().iter().find(|p| p["platform"] == "youtube").unwrap().clone();
    assert_eq!(yt["configured"], false);
    assert!(yt["updated_at"].is_null() && yt["updated_by"].is_null());
    let (status, body) = call(&app, Method::POST, "/api/admin/oauth/youtube/start", Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("Admin-Bereich unter Kanäle"), "{body}");

    // validation: both required, non-empty, at most 512 characters; unknown platform is 404
    let (status, _) = call(&app, Method::PUT, "/api/admin/platforms/youtube", Some(&admin), Some(json!({ "client_id": "  ", "client_secret": secret }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) =
        call(&app, Method::PUT, "/api/admin/platforms/youtube", Some(&admin), Some(json!({ "client_id": client_id, "client_secret": "x".repeat(513) }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&app, Method::PUT, "/api/admin/platforms/youtube", Some(&admin), Some(json!({ "client_id": client_id }))).await;
    assert!(status.is_client_error());
    let (status, _) = call(&app, Method::PUT, "/api/admin/platforms/myspace", Some(&admin), Some(json!({ "client_id": "a", "client_secret": "b" }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // non-admins and admins without channel.manage cannot write
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;
    sec_create_role(&app, &admin, "viewer_admin", &["admin.access", "channel.view"]).await;
    let viewer = create_user(&app, &admin, "viewer@fanout.test", "viewer_admin").await;
    for token in [&editor, &viewer] {
        let (status, _) =
            call(&app, Method::PUT, "/api/admin/platforms/youtube", Some(token), Some(json!({ "client_id": client_id, "client_secret": secret }))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = call(&app, Method::DELETE, "/api/admin/platforms/youtube", Some(token), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    // saving (trimmed)
    let (status, _) = call(
        &app,
        Method::PUT,
        "/api/admin/platforms/youtube",
        Some(&admin),
        Some(json!({ "client_id": format!("  {client_id} "), "client_secret": format!("{secret}\n") })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // stored encrypted, decryptable with the Hub key
    let (id_enc, secret_enc): (Vec<u8>, Vec<u8>) =
        sqlx::query_as("select client_id_enc, client_secret_enc from platform_apps where platform = 'youtube'").fetch_one(&state.db).await.unwrap();
    assert!(!String::from_utf8_lossy(&secret_enc).contains(secret));
    assert_eq!(state.crypto.decrypt(&id_enc).unwrap(), client_id);
    assert_eq!(state.crypto.decrypt(&secret_enc).unwrap(), secret);

    // GET never contains the values, but who and when
    for token in [&admin, &viewer] {
        let (status, list) = call(&app, Method::GET, "/api/admin/platforms", Some(token), None).await;
        assert_eq!(status, StatusCode::OK);
        let text = list.to_string();
        assert!(!text.contains(secret) && !text.contains(client_id), "{text}");
        let yt = list.as_array().unwrap().iter().find(|p| p["platform"] == "youtube").unwrap().clone();
        assert_eq!(yt["configured"], true);
        assert!(yt["updated_at"].is_string());
        assert_eq!(yt["updated_by"]["email"], ADMIN_EMAIL);
        assert!(yt["redirect_uri"].as_str().unwrap().ends_with("/oauth/youtube/callback"));
        let tt = list.as_array().unwrap().iter().find(|p| p["platform"] == "tiktok").unwrap().clone();
        assert_eq!(tt["configured"], false);
    }

    // audit-logged without the values
    let (_, audit) = call(&app, Method::GET, "/api/admin/audit", Some(&admin), None).await;
    let text = audit.to_string();
    assert!(text.contains("platform_app.save"), "{text}");
    assert!(!text.contains(secret) && !text.contains(client_id), "{text}");

    // OAuth start now works and uses the stored client id
    let (status, body) = call(&app, Method::POST, "/api/admin/oauth/youtube/start", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let url = body["url"].as_str().unwrap();
    assert!(url.contains(&format!("client_id={client_id}")), "{url}");
    assert!(!url.contains(secret));

    // deleting keeps channels, but connecting new ones fails again
    let channel = insert_channel(&state, "youtube").await;
    let (status, _) = call(&app, Method::DELETE, "/api/admin/platforms/youtube", Some(&admin), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::DELETE, "/api/admin/platforms/youtube", Some(&admin), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, channels) = call(&app, Method::GET, "/api/admin/channels", Some(&admin), None).await;
    assert!(channels.as_array().unwrap().iter().any(|c| c["id"] == channel.to_string()));
    let (status, _) = call(&app, Method::POST, "/api/admin/oauth/youtube/start", Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, list) = call(&app, Method::GET, "/api/admin/platforms", Some(&admin), None).await;
    assert_eq!(list.as_array().unwrap().iter().find(|p| p["platform"] == "youtube").unwrap()["configured"], false);
    let (_, audit) = call(&app, Method::GET, "/api/admin/audit", Some(&admin), None).await;
    assert!(audit.to_string().contains("platform_app.delete"));
}

#[sqlx::test(migrations = "./migrations")]
async fn instagram_app_needs_login_configuration(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let app_id = "987654321012345";
    let secret = "ig-app-secret-abc";
    let config_id = "1122334455667788";

    // Instagram needs the configuration id, other platforms reject one
    let (status, _) =
        call(&app, Method::PUT, "/api/admin/platforms/instagram", Some(&admin), Some(json!({ "client_id": app_id, "client_secret": secret }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        Method::PUT,
        "/api/admin/platforms/instagram",
        Some(&admin),
        Some(json!({ "client_id": app_id, "client_secret": secret, "config_id": "  " })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        Method::PUT,
        "/api/admin/platforms/youtube",
        Some(&admin),
        Some(json!({ "client_id": "a", "client_secret": "b", "config_id": config_id })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // an empty config_id is ignored for other platforms
    let (status, _) =
        call(&app, Method::PUT, "/api/admin/platforms/youtube", Some(&admin), Some(json!({ "client_id": "a", "client_secret": "b", "config_id": "" })))
            .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _) = call(
        &app,
        Method::PUT,
        "/api/admin/platforms/instagram",
        Some(&admin),
        Some(json!({ "client_id": app_id, "client_secret": secret, "config_id": format!(" {config_id} ") })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // stored encrypted
    let (config_enc,): (Option<Vec<u8>>,) =
        sqlx::query_as("select config_id_enc from platform_apps where platform = 'instagram'").fetch_one(&state.db).await.unwrap();
    let config_enc = config_enc.unwrap();
    assert!(!String::from_utf8_lossy(&config_enc).contains(config_id));
    assert_eq!(state.crypto.decrypt(&config_enc).unwrap(), config_id);

    // GET exposes only that a configuration id exists
    let (_, list) = call(&app, Method::GET, "/api/admin/platforms", Some(&admin), None).await;
    let text = list.to_string();
    assert!(!text.contains(config_id) && !text.contains(secret) && !text.contains(app_id), "{text}");
    let ig = list.as_array().unwrap().iter().find(|p| p["platform"] == "instagram").unwrap().clone();
    assert_eq!(ig["configured"], true);
    assert_eq!(ig["has_config_id"], true);
    assert!(ig["redirect_uri"].as_str().unwrap().ends_with("/oauth/instagram/callback"));
    let yt = list.as_array().unwrap().iter().find(|p| p["platform"] == "youtube").unwrap().clone();
    assert_eq!(yt["has_config_id"], false);

    // OAuth start: Facebook Login for Business dialog with the login configuration
    let (status, body) = call(&app, Method::POST, "/api/admin/oauth/instagram/start", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let url = url::Url::parse(body["url"].as_str().unwrap()).unwrap();
    assert_eq!(url.host_str(), Some("www.facebook.com"));
    assert_eq!(url.path(), "/dialog/oauth");
    let q: std::collections::HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(q["client_id"], app_id);
    assert_eq!(q["config_id"], config_id);
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["override_default_response_type"], "true");
    assert!(q["redirect_uri"].ends_with("/oauth/instagram/callback"));
    let (stored,): (String,) = sqlx::query_as("select state from oauth_states where platform = 'instagram'").fetch_one(&state.db).await.unwrap();
    assert_eq!(q["state"], stored);
    assert!(!url.as_str().contains(secret));

    // a row without configuration id (saved before the migration) cannot start a connection
    sqlx::query("update platform_apps set config_id_enc = null where platform = 'instagram'").execute(&state.db).await.unwrap();
    let (status, body) = call(&app, Method::POST, "/api/admin/oauth/instagram/start", Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("Konfigurations-ID"), "{body}");
}

#[sqlx::test(migrations = "./migrations")]
async fn instagram_system_user_tokens_are_never_refreshed(pool: PgPool) {
    let (_, state) = setup(pool).await;
    let channel = insert_channel(&state, "instagram").await;
    // no expiry (SUAT "never"): usable as is, no platform app needed
    sqlx::query("update channels set token_expires_at = null where id = $1").bind(channel).execute(&state.db).await.unwrap();
    let auth = fanout_hub::platforms::channel_auth(&state, channel).await.unwrap();
    assert_eq!(auth.access_token, "access-token");
    // about to expire: still no refresh attempt
    sqlx::query("update channels set token_expires_at = now() + interval '1 minute' where id = $1").bind(channel).execute(&state.db).await.unwrap();
    assert!(fanout_hub::platforms::channel_auth(&state, channel).await.is_ok());
    // expired: reconnect
    sqlx::query("update channels set token_expires_at = now() - interval '1 minute' where id = $1").bind(channel).execute(&state.db).await.unwrap();
    let err = fanout_hub::platforms::channel_auth(&state, channel).await.unwrap_err();
    assert!(err.message.contains("neu verbinden") && !err.retryable, "{}", err.message);
}

#[sqlx::test(migrations = "./migrations")]
async fn platform_app_credentials_need_global_admin(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/admin/roles",
        Some(&admin),
        Some(json!({ "key": "channel-admin", "name": "Kanal-Admin", "permissions": ["admin.access", "channel.view", "channel.manage"] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let channel_admin = create_user(&app, &admin, "ch@fanout.test", "channel-admin").await;
    let body = json!({ "client_id": "attacker-app", "client_secret": "attacker-secret" });
    let (status, _) = call(&app, Method::PUT, "/api/admin/platforms/youtube", Some(&channel_admin), Some(body.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, Method::PUT, "/api/admin/platforms/youtube", Some(&admin), Some(body)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::DELETE, "/api/admin/platforms/youtube", Some(&channel_admin), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "./migrations")]
async fn legal_pages_are_public(pool: PgPool) {
    let mut cfg = Config::for_tests(String::new());
    cfg.legal.operator = Some("SLNE <Test>".into());
    cfg.legal.contact_email = Some("legal@fanout.test".into());
    let state = AppState::new(pool, cfg, Arc::new(InMemory::new()));
    let app = fanout_hub::router(state);
    for (path, needle) in [("/terms", "Terms of Service"), ("/privacy", "Datenschutzerklärung")] {
        let resp = app.clone().oneshot(Request::builder().uri(path).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{path}");
        assert!(resp.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("default-src 'none'"));
        let html = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(html.contains(needle), "{path}");
        assert!(html.contains("SLNE &lt;Test&gt;") && html.contains("mailto:legal@fanout.test"), "{path}");
    }
}
