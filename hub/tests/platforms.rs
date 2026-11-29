//! Platform features (galleries, photo posts, community reminders, first comments, comment inbox, A/B tests,
//! trends, compare/retention) against mocked platform APIs (wiremock) and a real PostgreSQL 18 (fresh
//! database per test). Run with `DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout cargo test`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use fanout_hub::config::Config;
use fanout_hub::platforms::Endpoints;
use fanout_hub::state::AppState;
use http_body_util::BodyExt;
use object_store::memory::InMemory;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;
use wiremock::matchers::{body_string_contains, method, path, query_param};
use wiremock::{Mock, MockServer, Respond, ResponseTemplate};

const ADMIN_EMAIL: &str = "admin@fanout.test";
const ADMIN_PASSWORD: &str = "admin-passwort-123";

async fn setup(pool: PgPool, server: &MockServer) -> (Router, AppState, String) {
    let _ = tracing_subscriber::fmt().with_env_filter("fanout_hub=error").try_init();
    let mut cfg = Config::for_tests(String::new());
    cfg.bootstrap_admin = Some((ADMIN_EMAIL.into(), ADMIN_PASSWORD.into()));
    cfg.endpoints = Endpoints::mock(&server.uri());
    let state = AppState::new(pool, cfg, Arc::new(InMemory::new()));
    fanout_hub::auth::bootstrap_admin(&state).await.unwrap();
    let app = fanout_hub::router(state.clone());
    let (_, body) = call(&app, Method::POST, "/api/auth/login", None, Some(json!({ "email": ADMIN_EMAIL, "password": ADMIN_PASSWORD }))).await;
    let token = body["token"].as_str().unwrap().to_owned();
    (app, state, token)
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

async fn upload(app: &Router, token: &str, filename: &str, content_type: &str, bytes: Vec<u8>) -> Value {
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/media?filename={filename}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(bytes))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

/// A minimal baseline JPEG header (SOI + SOF0) with the given size, padded – enough for dimension probing.
fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
    b.extend(height.to_be_bytes());
    b.extend(width.to_be_bytes());
    b.extend([0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9]);
    b.resize(4096, 0);
    b
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    b.extend(width.to_be_bytes());
    b.extend(height.to_be_bytes());
    b.extend([8, 6, 0, 0, 0]);
    b.resize(2048, 0);
    b
}

async fn insert_channel(state: &AppState, platform: &str, scopes: &[&str]) -> (Uuid, String) {
    let token = state.crypto.encrypt("access-token").unwrap();
    let external = format!("ext-{}", Uuid::new_v4().simple());
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into channels (platform, external_id, display_name, access_token, token_expires_at, scopes)
         values ($1, $2, $3, $4, now() + interval '30 days', $5) returning id",
    )
    .bind(platform)
    .bind(&external)
    .bind(format!("@{platform}-test"))
    .bind(token)
    .bind(scopes.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    .fetch_one(&state.db)
    .await
    .unwrap();
    (id, external)
}

/// Makes the queued jobs of these kinds due and runs everything that is due, until nothing is left.
async fn run_jobs(state: &AppState, kinds: &[&str]) {
    for _ in 0..20 {
        sqlx::query("update jobs set run_at = now() where status = 'queued' and kind = any($1)")
            .bind(kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>())
            .execute(&state.db)
            .await
            .unwrap();
        let mut ran = false;
        while fanout_hub::scheduler::tick(state).await.unwrap() {
            ran = true;
        }
        if !ran {
            return;
        }
    }
}

/// One step: the queued jobs of these kinds run once (a job that plans a later run is not repeated).
async fn step(state: &AppState, kinds: &[&str]) {
    sqlx::query("update jobs set run_at = now() where status = 'queued' and kind = any($1)")
        .bind(kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>())
        .execute(&state.db)
        .await
        .unwrap();
    while fanout_hub::scheduler::tick(state).await.unwrap() {}
}

async fn target(state: &AppState, id: &str) -> (String, Option<String>, Option<String>, Value) {
    sqlx::query_as("select status, remote_id, error, progress from post_targets where id = $1::uuid").bind(id).fetch_one(&state.db).await.unwrap()
}

/// Answers with the given bodies in turn (the last one repeats).
struct Sequence(Vec<Value>, AtomicUsize);

impl Respond for Sequence {
    fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
        let i = self.1.fetch_add(1, Ordering::SeqCst).min(self.0.len() - 1);
        ResponseTemplate::new(200).set_body_json(&self.0[i])
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn instagram_carousel_with_first_comment(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (ig, ext) = insert_channel(&state, "instagram", &["instagram_basic", "instagram_content_publish", "instagram_manage_comments"]).await;
    let a = upload(&app, &admin, "a.jpg", "image/jpeg", jpeg(1080, 1080)).await;
    let b = upload(&app, &admin, "b.jpg", "image/jpeg", jpeg(1080, 1350)).await;
    assert_eq!(a["width"], 1080, "dimensions are probed from the file: {a}");
    assert_eq!(b["height"], 1350);

    Mock::given(method("GET"))
        .and(path(format!("/v27.0/{ext}/content_publishing_limit")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "quota_usage": 1, "config": { "quota_total": 100 } }] })))
        .mount(&server)
        .await;
    for (media, child) in [(&a, "child-a"), (&b, "child-b")] {
        Mock::given(method("POST"))
            .and(path(format!("/v27.0/{ext}/media")))
            .and(body_string_contains("is_carousel_item=true"))
            .and(body_string_contains(media["id"].as_str().unwrap()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": child })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/v27.0/{child}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status_code": "FINISHED" })))
            .mount(&server)
            .await;
    }
    Mock::given(method("POST"))
        .and(path(format!("/v27.0/{ext}/media")))
        .and(body_string_contains("media_type=CAROUSEL"))
        .and(body_string_contains("children=child-a%2Cchild-b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "parent" })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v27.0/parent"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status_code": "FINISHED" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/v27.0/{ext}/media_publish")))
        .and(body_string_contains("creation_id=parent"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "ig-media-1" })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v27.0/ig-media-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "permalink": "https://www.instagram.com/p/abc/" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v27.0/ig-media-1/comments"))
        .and(body_string_contains("message=Link+in+Bio"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "comment-1" })))
        .expect(1)
        .mount(&server)
        .await;

    let (status, post) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({
            "title": "Winter-Karussell", "description": "Neu im Shop #winter", "kind": "gallery",
            "media_items": [{ "media_id": a["id"], "alt_text": "Mütze" }, { "media_id": b["id"] }],
            "targets": [{ "channel_id": ig, "options": { "media_type": "FEED", "first_comment": "Link in Bio" } }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    assert_eq!(post["kind"], "gallery");
    assert_eq!(post["media_items"].as_array().unwrap().len(), 2);
    assert_eq!(post["media_items"][0]["alt_text"], "Mütze");
    let id = post["id"].as_str().unwrap();
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    run_jobs(&state, &["publish", "first_comment"]).await;
    let (status, remote, error, progress) = target(&state, post["targets"][0]["id"].as_str().unwrap()).await;
    assert_eq!((status.as_str(), remote.as_deref(), error), ("published", Some("ig-media-1"), None));
    assert_eq!(progress["first_comment"]["status"], "done");
    assert_eq!(progress["first_comment"]["comment_id"], "comment-1");
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&admin), None).await;
    assert_eq!(post["status"], "published");
    assert_eq!(post["targets"][0]["first_comment"]["status"], "done");
}

#[sqlx::test(migrations = "./migrations")]
async fn gallery_validation_per_platform(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (ig, _) = insert_channel(&state, "instagram", &[]).await;
    let (tt, _) = insert_channel(&state, "tiktok", &[]).await;
    let (yt, _) = insert_channel(&state, "youtube", &[]).await;
    let png_img = upload(&app, &admin, "a.png", "image/png", png(1080, 1080)).await;
    let tall = upload(&app, &admin, "tall.jpg", "image/jpeg", jpeg(1080, 1920)).await;
    let huge = upload(&app, &admin, "huge.jpg", "image/jpeg", jpeg(3000, 2000)).await;

    let schedule = |items: Vec<&Value>, channel: Uuid, options: Value| {
        let app = app.clone();
        let admin = admin.clone();
        let items: Vec<Value> = items.into_iter().map(|m| json!({ "media_id": m["id"] })).collect();
        async move {
            let (status, post) = call(
                &app,
                Method::POST,
                "/api/posts",
                Some(&admin),
                Some(json!({ "title": "Galerie", "description": "", "kind": "gallery", "media_items": items, "targets": [{ "channel_id": channel, "options": options }] })),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "{post}");
            call(&app, Method::POST, &format!("/api/posts/{}/schedule", post["id"].as_str().unwrap()), Some(&admin), None).await
        }
    };

    let (status, body) = schedule(vec![&png_img], ig, json!({ "media_type": "FEED" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().unwrap().contains("nur JPEG"), "{body}");
    let (status, body) = schedule(vec![&tall], ig, json!({ "media_type": "FEED" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().unwrap().contains("Seitenverhältnis"), "{body}");
    // The same 9:16 image is fine as a story.
    let (status, body) = schedule(vec![&tall], ig, json!({ "media_type": "STORIES" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = schedule(vec![&png_img], tt, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().unwrap().contains("JPEG- und WebP"), "{body}");
    let (status, body) = schedule(vec![&huge], tt, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().unwrap().contains("1080p"), "{body}");
    let (status, body) = schedule(vec![&tall], yt, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // TikTok has no comment API: a first comment is refused right away.
    let (status, body) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({ "title": "x", "description": "", "targets": [{ "channel_id": tt, "options": { "first_comment": "Hallo" } }] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().unwrap().contains("TikTok"), "{body}");
}

#[sqlx::test(migrations = "./migrations")]
async fn tiktok_photo_post(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (tt, _) = insert_channel(&state, "tiktok", &[]).await;
    let a = upload(&app, &admin, "a.jpg", "image/jpeg", jpeg(1080, 1920)).await;
    let b = upload(&app, &admin, "b.jpg", "image/jpeg", jpeg(1080, 1350)).await;

    Mock::given(method("POST"))
        .and(path("/v2/post/publish/content/init/"))
        .and(body_string_contains("\"media_type\":\"PHOTO\""))
        .and(body_string_contains("\"source\":\"PULL_FROM_URL\""))
        .and(body_string_contains("\"photo_cover_index\":1"))
        .and(body_string_contains("/public/media/"))
        .and(body_string_contains("\"title\":\"Fotostrecke\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "publish_id": "pub-1" }, "error": { "code": "ok" } })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v2/post/publish/status/fetch/"))
        .respond_with(Sequence(
            vec![
                json!({ "data": { "status": "PROCESSING_DOWNLOAD" }, "error": { "code": "ok" } }),
                json!({ "data": { "status": "PUBLISH_COMPLETE", "publicaly_available_post_id": [7311] }, "error": { "code": "ok" } }),
            ],
            AtomicUsize::new(0),
        ))
        .mount(&server)
        .await;

    let (status, post) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({
            "title": "Fotostrecke", "description": "Backstage", "kind": "gallery",
            "media_items": [{ "media_id": a["id"] }, { "media_id": b["id"] }],
            "targets": [{ "channel_id": tt, "options": { "privacy_level": "SELF_ONLY", "photo_cover_index": 1 } }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    let id = post["id"].as_str().unwrap();
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    run_jobs(&state, &["publish"]).await;
    let (status, remote, error, _) = target(&state, post["targets"][0]["id"].as_str().unwrap()).await;
    assert_eq!((status.as_str(), remote.as_deref(), error), ("published", Some("7311"), None));
    let (url,): (Option<String>,) = sqlx::query_as("select remote_url from post_targets where post_id = $1::uuid").bind(id).fetch_one(&state.db).await.unwrap();
    assert_eq!(url.as_deref(), Some("https://www.tiktok.com/@tiktok-test/photo/7311"));
}

#[sqlx::test(migrations = "./migrations")]
async fn youtube_community_post_becomes_a_reminder(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (yt, ext) = insert_channel(&state, "youtube", &[]).await;
    let img = upload(&app, &admin, "a.jpg", "image/jpeg", jpeg(1080, 1080)).await;

    // Images and a poll together are refused.
    let (_, bad) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({ "title": "Umfrage", "description": "Was kommt als Nächstes?", "kind": "youtube_community",
                     "media_items": [{ "media_id": img["id"] }],
                     "targets": [{ "channel_id": yt, "options": { "poll_options": ["Vlog", "Tutorial"] } }] })),
    )
    .await;
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{}/schedule", bad["id"].as_str().unwrap()), Some(&admin), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (_, post) = call(
        &app,
        Method::POST,
        "/api/posts",
        Some(&admin),
        Some(json!({ "title": "Umfrage", "description": "Was kommt als Nächstes?", "kind": "youtube_community",
                     "targets": [{ "channel_id": yt, "options": { "poll_options": ["Vlog", "Tutorial", "Livestream"] } }] })),
    )
    .await;
    let id = post["id"].as_str().unwrap();
    let (status, body) = call(&app, Method::POST, &format!("/api/posts/{id}/schedule"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    run_jobs(&state, &["publish"]).await;

    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&admin), None).await;
    assert_eq!(post["targets"][0]["status"], "manual");
    assert_eq!(post["status"], "publishing");
    let (status, tasks) = call(&app, Method::GET, "/api/manual-tasks", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    let task = &tasks[0];
    assert_eq!(task["title"], "Jetzt in YouTube Studio posten");
    assert_eq!(task["deep_link"], format!("https://www.youtube.com/channel/{ext}/posts"));
    assert_eq!(task["payload"]["poll_options"], json!(["Vlog", "Tutorial", "Livestream"]));
    assert_eq!(task["payload"]["text"], "Was kommt als Nächstes?");
    // Nothing was sent to YouTube.
    assert!(server.received_requests().await.unwrap().is_empty());

    let task_id = task["id"].as_str().unwrap();
    let (status, done) = call(
        &app,
        Method::POST,
        &format!("/api/manual-tasks/{task_id}/done"),
        Some(&admin),
        Some(json!({ "remote_url": "https://www.youtube.com/post/Ugkx123" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["status"], "done");
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&admin), None).await;
    assert_eq!(post["status"], "published");
    assert_eq!(post["targets"][0]["remote_url"], "https://www.youtube.com/post/Ugkx123");
    let (status, _) = call(&app, Method::POST, &format!("/api/manual-tasks/{task_id}/done"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

/// A published post target inserted directly (what a finished publish leaves behind).
async fn published_target(state: &AppState, admin_id: Uuid, channel: Uuid, remote_id: &str) -> (Uuid, Uuid) {
    let (post,): (Uuid,) = sqlx::query_as("insert into posts (title, status, created_by) values ('Video', 'published', $1) returning id")
        .bind(admin_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    let (target,): (Uuid,) = sqlx::query_as(
        "insert into post_targets (post_id, channel_id, status, remote_id, remote_url, published_at)
         values ($1, $2, 'published', $3, 'https://example.test/v', now() - interval '3 days') returning id",
    )
    .bind(post)
    .bind(channel)
    .bind(remote_id)
    .fetch_one(&state.db)
    .await
    .unwrap();
    (post, target)
}

async fn admin_id(state: &AppState) -> Uuid {
    sqlx::query_as::<_, (Uuid,)>("select id from users where email = $1").bind(ADMIN_EMAIL).fetch_one(&state.db).await.unwrap().0
}

#[sqlx::test(migrations = "./migrations")]
async fn comment_inbox(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (yt, ext) = insert_channel(&state, "youtube", &[]).await;
    let (ig, _) = insert_channel(&state, "instagram", &["instagram_basic"]).await;
    let me = admin_id(&state).await;
    let (post, _) = published_target(&state, me, yt, "vid-1").await;
    published_target(&state, me, ig, "ig-1").await;

    let thread = |id: &str, author: &str, author_channel: &str, text: &str| {
        json!({ "id": id, "snippet": { "videoId": "vid-1", "totalReplyCount": 0, "topLevelComment": { "snippet": {
            "authorDisplayName": author, "authorChannelId": { "value": author_channel }, "textDisplay": text,
            "likeCount": 2, "publishedAt": "2026-11-27T10:00:00Z" } } } })
    };
    Mock::given(method("GET"))
        .and(path("/youtube/v3/commentThreads"))
        .and(query_param("allThreadsRelatedToChannelId", ext.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            thread("t1", "Fan", "UCfan", "Wann kommt Teil 2?"),
            thread("t2", "Kanal", ext.as_str(), "Danke fürs Zuschauen!"),
            thread("t3", "Troll", "UCtroll", "Spam spam"),
        ] })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/youtube/v3/comments"))
        .and(body_string_contains("\"parentId\":\"t1\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "reply-1" })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/youtube/v3/comments/setModerationStatus"))
        .and(query_param("id", "t3"))
        .and(query_param("moderationStatus", "rejected"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    fanout_hub::engage::comment_sync_job(&state, Some(yt)).await.ok().unwrap();
    let (status, list) = call(&app, Method::GET, "/api/comments", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2, "the channel's own comment is not in the inbox");
    let fan = list.iter().find(|c| c["remote_id"] == "t1").unwrap();
    assert_eq!(fan["post_id"], post.to_string());
    assert_eq!(fan["url"], "https://www.youtube.com/watch?v=vid-1&lc=t1");
    let troll = list.iter().find(|c| c["remote_id"] == "t3").unwrap();

    // Sentiment labels from the local AI, then filter by them.
    let (status, r) = call(
        &app,
        Method::POST,
        "/api/comments/sentiment",
        Some(&admin),
        Some(json!({ "labels": [{ "id": fan["id"], "sentiment": "question" }, { "id": troll["id"], "sentiment": "negative" }] })),
    )
    .await;
    assert_eq!((status, r["updated"].as_i64()), (StatusCode::OK, Some(2)));
    let (_, questions) = call(&app, Method::GET, "/api/comments?sentiment=question", Some(&admin), None).await;
    assert_eq!(questions.as_array().unwrap().len(), 1);
    let (status, _) = call(&app, Method::POST, "/api/comments/sentiment", Some(&admin), Some(json!({ "labels": [{ "id": fan["id"], "sentiment": "wütend" }] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let fan_id = fan["id"].as_str().unwrap();
    let (status, replied) = call(&app, Method::POST, &format!("/api/comments/{fan_id}/reply"), Some(&admin), Some(json!({ "text": "Nächste Woche!" }))).await;
    assert_eq!(status, StatusCode::OK, "{replied}");
    assert_eq!(replied["answered"], true);
    let (_, open) = call(&app, Method::GET, "/api/comments?unanswered=true", Some(&admin), None).await;
    assert_eq!(open.as_array().unwrap().len(), 1);

    let troll_id = troll["id"].as_str().unwrap();
    let (status, hidden) = call(&app, Method::POST, &format!("/api/comments/{troll_id}/hide"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{hidden}");
    assert_eq!(hidden["hidden"], true);
    let (status, _) = call(&app, Method::DELETE, &format!("/api/comments/{troll_id}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "YouTube only hides other people's comments");
    let (status, done) = call(&app, Method::POST, &format!("/api/comments/{troll_id}/done"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(done["done_at"].is_string());
    let (_, open) = call(&app, Method::GET, "/api/comments", Some(&admin), None).await;
    assert_eq!(open.as_array().unwrap().len(), 0);
    let (_, all) = call(&app, Method::GET, "/api/comments?status=all", Some(&admin), None).await;
    assert_eq!(all.as_array().unwrap().len(), 2);

    // Instagram without the comments permission: no sync calls, and a clear message on reply.
    fanout_hub::engage::comment_sync_job(&state, Some(ig)).await.ok().unwrap();
    assert!(!server.received_requests().await.unwrap().iter().any(|r| r.url.path().contains("ig-1")));
    sqlx::query("insert into comments (channel_id, remote_id, remote_media_id, published_at) values ($1, 'igc', 'ig-1', now())")
        .bind(ig)
        .execute(&state.db)
        .await
        .unwrap();
    let (_, all) = call(&app, Method::GET, &format!("/api/comments?channel_id={ig}"), Some(&admin), None).await;
    let igc = all[0]["id"].as_str().unwrap();
    let (status, body) = call(&app, Method::POST, &format!("/api/comments/{igc}/reply"), Some(&admin), Some(json!({ "text": "Danke" }))).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(body["error"]["message"].as_str().unwrap().contains("instagram_manage_comments"), "{body}");

    // A viewer may read the inbox but not moderate it.
    let viewer_role: (Uuid,) = sqlx::query_as("select id from roles where key = 'viewer'").fetch_one(&state.db).await.unwrap();
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/admin/users",
        Some(&admin),
        Some(json!({ "name": "V", "email": "v@fanout.test", "password": "sicheres-passwort-1", "role_ids": [viewer_role.0] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, login) = call(&app, Method::POST, "/api/auth/login", None, Some(json!({ "email": "v@fanout.test", "password": "sicheres-passwort-1" }))).await;
    let viewer = login["token"].as_str().unwrap();
    let (status, _) = call(&app, Method::GET, "/api/comments?status=all", Some(viewer), None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, Method::POST, &format!("/api/comments/{fan_id}/done"), Some(viewer), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "./migrations")]
async fn youtube_first_comment(pool: PgPool) {
    let server = MockServer::start().await;
    let (_, state, _) = setup(pool, &server).await;
    let (yt, ext) = insert_channel(&state, "youtube", &[]).await;
    let me = admin_id(&state).await;
    let (_, target) = published_target(&state, me, yt, "vid-9").await;
    sqlx::query("update post_targets set options = '{\"first_comment\": \"Kapitel in der Beschreibung\"}' where id = $1").bind(target).execute(&state.db).await.unwrap();
    Mock::given(method("POST"))
        .and(path("/youtube/v3/commentThreads"))
        .and(body_string_contains("\"videoId\":\"vid-9\""))
        .and(body_string_contains(format!("\"channelId\":\"{ext}\"")))
        .and(body_string_contains("Kapitel in der Beschreibung"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "thread-9" })))
        .expect(1)
        .mount(&server)
        .await;
    let options: (Value,) = sqlx::query_as("select options from post_targets where id = $1").bind(target).fetch_one(&state.db).await.unwrap();
    fanout_hub::engage::queue_first_comment(&state, target, &options.0).await.unwrap();
    run_jobs(&state, &["first_comment"]).await;
    let (_, _, _, progress) = target_state(&state, target).await;
    assert_eq!(progress["first_comment"], json!({ "status": "done", "comment_id": "thread-9", "at": progress["first_comment"]["at"] }));
}

async fn target_state(state: &AppState, id: Uuid) -> (String, Option<String>, Option<String>, Value) {
    target(state, &id.to_string()).await
}

#[sqlx::test(migrations = "./migrations")]
async fn title_ab_test_rotates_and_picks_winner(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (yt, _) = insert_channel(&state, "youtube", &[]).await;
    let me = admin_id(&state).await;
    let (_, target) = published_target(&state, me, yt, "vid-ab").await;

    let stats = |views: i64| json!({ "items": [{ "id": "vid-ab", "statistics": { "viewCount": views.to_string() } }] });
    Mock::given(method("GET"))
        .and(path("/youtube/v3/videos"))
        .and(query_param("part", "statistics"))
        .respond_with(Sequence(vec![stats(100), stats(150), stats(350)], AtomicUsize::new(0)))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/youtube/v3/videos"))
        .and(query_param("part", "snippet"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [{ "id": "vid-ab", "snippet": {
            "title": "Alt", "description": "Beschreibung", "categoryId": "22", "tags": ["a"], "channelId": "UC1", "thumbnails": {} } }] })))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/youtube/v3/videos"))
        .and(body_string_contains("\"description\":\"Beschreibung\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "vid-ab" })))
        .mount(&server)
        .await;

    let (status, body) = call(
        &app,
        Method::POST,
        "/api/ab-tests",
        Some(&admin),
        Some(json!({ "target_id": target, "variants": [{ "title": "Titel A" }, { "thumbnail_media_id": Uuid::new_v4() }] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "mixed variants: {body}");
    let (status, test) = call(
        &app,
        Method::POST,
        "/api/ab-tests",
        Some(&admin),
        Some(json!({ "target_id": target, "variants": [{ "title": "Titel A" }, { "title": "Titel B" }], "rotation_minutes": 60, "duration_hours": 4 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{test}");
    let id = test["id"].as_str().unwrap();
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/ab-tests",
        Some(&admin),
        Some(json!({ "target_id": target, "variants": [{ "title": "X" }, { "title": "Y" }], "rotation_minutes": 60, "duration_hours": 4 })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "one test per video");

    // Start: variant A goes live, 100 views.
    step(&state, &["ab_test"]).await;
    let back = "update ab_test_windows set started_at = now() - interval '1 hour' where test_id = $1::uuid and ended_at is null";
    sqlx::query(back).bind(id).execute(&state.db).await.unwrap();
    // Rotation: A got 50 views in its hour, B goes live.
    step(&state, &["ab_test"]).await;
    let (_, t) = call(&app, Method::GET, &format!("/api/ab-tests/{id}"), Some(&admin), None).await;
    assert_eq!((t["status"].as_str(), t["current_variant"].as_i64()), (Some("running"), Some(1)), "{t}");
    // End: B got 200 views in its hour → B wins clearly and stays.
    sqlx::query(back).bind(id).execute(&state.db).await.unwrap();
    sqlx::query("update ab_tests set ends_at = now() where id = $1::uuid").bind(id).execute(&state.db).await.unwrap();
    step(&state, &["ab_test"]).await;
    let (_, t) = call(&app, Method::GET, &format!("/api/ab-tests/{id}"), Some(&admin), None).await;
    assert_eq!(t["status"], "finished", "{t}");
    assert_eq!(t["winner_variant"], 1);
    assert_eq!(t["clear_winner"], true);
    assert_eq!(t["variants"][0]["views"], 50);
    assert_eq!(t["variants"][1]["views"], 200);
    let puts: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "PUT")
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .collect();
    assert_eq!(puts.len(), 2);
    assert!(puts[0].contains("Titel A") && puts[1].contains("Titel B"));
    assert!(!puts[0].contains("thumbnails"), "read-only snippet fields are not sent back");
}

#[sqlx::test(migrations = "./migrations")]
async fn trend_radar_and_ideas(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    insert_channel(&state, "youtube", &[]).await;
    let video = |id: &str, title: &str, tags: Vec<&str>, views: i64| {
        json!({ "id": id, "snippet": { "title": title, "channelTitle": "Kanal", "tags": tags,
                 "publishedAt": (chrono::Utc::now() - chrono::Duration::hours(10)).to_rfc3339() },
                "statistics": { "viewCount": views.to_string() } })
    };
    Mock::given(method("GET"))
        .and(path("/youtube/v3/videos"))
        .and(query_param("chart", "mostPopular"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            video("v1", "Winter Haul #winter", vec!["haul"], 10_000),
            video("v2", "Skifahren #winter", vec!["ski"], 5_000),
            video("v3", "Kochen", vec!["essen"], 1_000),
        ] })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/youtube/v3/search"))
        .and(query_param("q", "wintersport"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [{ "id": { "videoId": "s1" } }] })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/youtube/v3/videos"))
        .and(query_param("id", "s1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [video("s1", "Snowboard #wintersport", vec!["snowboard"], 800)] })))
        .mount(&server)
        .await;

    let (status, w) = call(&app, Method::POST, "/api/trends/watchlists", Some(&admin), Some(json!({ "name": "Winter", "keywords": ["wintersport", " Wintersport "] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{w}");
    assert_eq!(w["keywords"], json!(["wintersport"]));
    assert_eq!(w["region_code"], "DE");
    let (status, _) = call(&app, Method::POST, "/api/trends/watchlists", Some(&admin), Some(json!({ "name": "x", "region_code": "Deutschland" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    fanout_hub::engage::trends::sync(&state).await.unwrap();
    let (status, trends) = call(&app, Method::GET, "/api/trends", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{trends}");
    let rising: Vec<&str> = trends["rising"].as_array().unwrap().iter().filter(|r| r["scope"] == "chart:DE:0").map(|r| r["term"].as_str().unwrap()).collect();
    assert!(rising.contains(&"#winter"), "{trends}");
    assert!(!rising.contains(&"essen"), "a term of a single video without history is not rising yet");
    let wid = w["id"].as_str().unwrap();
    let (_, mine) = call(&app, Method::GET, &format!("/api/trends?watchlist_id={wid}"), Some(&admin), None).await;
    assert_eq!(mine["top_videos"][0]["video_id"], "s1");
    assert_eq!(mine["scopes"][0]["keyword"], "wintersport");
    // A second run the same day only reads the charts again (one search per watchlist and day, see `expect(1)`).
    fanout_hub::engage::trends::sync(&state).await.unwrap();
    let (runs,): (i64,) = sqlx::query_as("select count(distinct run_at) from trend_terms where scope = 'chart:DE:0'").fetch_one(&state.db).await.unwrap();
    assert_eq!(runs, 2);

    let (status, idea) = call(
        &app,
        Method::POST,
        "/api/ideas",
        Some(&admin),
        Some(json!({ "title": "Winter-Haul drehen", "note": "Trend #winter", "source_link": "https://www.youtube.com/watch?v=v1" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{idea}");
    let (status, _) = call(&app, Method::POST, "/api/ideas", Some(&admin), Some(json!({ "title": "x", "source_link": "javascript:alert(1)" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let iid = idea["id"].as_str().unwrap();
    let (status, idea) = call(&app, Method::PATCH, &format!("/api/ideas/{iid}"), Some(&admin), Some(json!({ "note": "Drehtag Freitag", "source_link": null }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((idea["note"].as_str(), idea["source_link"].as_str()), (Some("Drehtag Freitag"), None));
    let (_, list) = call(&app, Method::GET, "/api/ideas?q=haul", Some(&admin), None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (status, _) = call(&app, Method::DELETE, &format!("/api/ideas/{iid}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, Method::DELETE, &format!("/api/trends/watchlists/{wid}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "./migrations")]
async fn compare_and_retention(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (yt, _) = insert_channel(&state, "youtube", &[]).await;
    let (tt, _) = insert_channel(&state, "tiktok", &[]).await;
    let me = admin_id(&state).await;
    let (post, yt_target) = published_target(&state, me, yt, "vid-r").await;
    let (tt_target,): (Uuid,) = sqlx::query_as(
        "insert into post_targets (post_id, channel_id, status, remote_id, published_at) values ($1, $2, 'published', 'tt-1', now() - interval '3 days') returning id",
    )
    .bind(post)
    .bind(tt)
    .fetch_one(&state.db)
    .await
    .unwrap();
    for (target, at, views, likes) in [(yt_target, "50 hours", 400_i64, 10_i64), (yt_target, "1 hour", 1000, 40), (tt_target, "1 hour", 5000, 400)] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "insert into metric_snapshots (target_id, at, views, likes, comments, shares, avg_view_duration_s) values ($1, now() - interval '{at}', $2, $3, 5, 5, 30)"
        )))
        .bind(target)
        .bind(views)
        .bind(likes)
        .execute(&state.db)
        .await
        .unwrap();
    }
    sqlx::query("insert into channel_snapshots (channel_id, at, followers) values ($1, now() - interval '4 days', 100), ($1, now(), 130)")
        .bind(yt)
        .execute(&state.db)
        .await
        .unwrap();

    let (status, rows) = call(&app, Method::GET, &format!("/api/analytics/posts/{post}/compare"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{rows}");
    let yt_row = rows.as_array().unwrap().iter().find(|r| r["channel"]["platform"] == "youtube").unwrap();
    assert_eq!(yt_row["views"], 1000);
    assert_eq!(yt_row["views_24h"], 400);
    assert_eq!(yt_row["engagement"], 50);
    assert_eq!(yt_row["engagement_rate"], 0.05);
    assert_eq!(yt_row["follower_gain"], 30);
    let tt_row = rows.as_array().unwrap().iter().find(|r| r["channel"]["platform"] == "tiktok").unwrap();
    assert_eq!(tt_row["engagement"], 410);
    assert!(tt_row["follower_gain"].is_null());

    Mock::given(method("GET"))
        .and(path("/v2/reports"))
        .and(query_param("dimensions", "elapsedVideoTimeRatio"))
        .and(query_param("filters", "video==vid-r"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "rows": [[0.01, 1.0, 0.5], [0.5, 0.9, 0.6], [0.51, 0.4, 0.3], [1.0, 0.35, 0.3]] })))
        .mount(&server)
        .await;
    let (status, r) = call(&app, Method::GET, &format!("/api/analytics/targets/{yt_target}/retention"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["points"].as_array().unwrap().len(), 4);
    assert_eq!(r["points"][1]["relative_retention"], 0.6);
    assert_eq!(r["biggest_drop_at"], 0.5);
    let (status, _) = call(&app, Method::GET, &format!("/api/analytics/targets/{tt_target}/retention"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "./migrations")]
async fn quota_budgets_hold_across_runs_edits_and_manual_syncs(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (yt, _) = insert_channel(&state, "youtube", &[]).await;
    Mock::given(method("GET"))
        .and(path("/youtube/v3/videos"))
        .and(query_param("chart", "mostPopular"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [] })))
        .mount(&server)
        .await;
    // Over the whole test exactly one keyword search may happen.
    Mock::given(method("GET"))
        .and(path("/youtube/v3/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [] })))
        .expect(1)
        .mount(&server)
        .await;

    // Editing the keywords does not make a watchlist due again the same day.
    let (_, w) = call(&app, Method::POST, "/api/trends/watchlists", Some(&admin), Some(json!({ "name": "A", "keywords": ["eins"] }))).await;
    fanout_hub::engage::trends::sync(&state).await.unwrap();
    let wid = w["id"].as_str().unwrap();
    let (_, edited) = call(&app, Method::PATCH, &format!("/api/trends/watchlists/{wid}"), Some(&admin), Some(json!({ "keywords": ["zwei"] }))).await;
    assert!(edited["last_search_at"].is_string(), "{edited}");
    fanout_hub::engage::trends::sync(&state).await.unwrap();

    // The daily search budget counts every search of the last 24 h, from any run: a new watchlist waits.
    sqlx::query("insert into quota_log (kind, units, at) values ('youtube_search', 808, now() - interval '3 hours')").execute(&state.db).await.unwrap();
    call(&app, Method::POST, "/api/trends/watchlists", Some(&admin), Some(json!({ "name": "B", "keywords": ["drei", "vier"] }))).await;
    fanout_hub::engage::trends::sync(&state).await.unwrap();
    let (searched,): (i64,) = sqlx::query_as("select coalesce(sum(units), 0)::bigint from quota_log where kind = 'youtube_search'").fetch_one(&state.db).await.unwrap();
    assert_eq!(searched, 808 + 101);

    // Manual syncs are throttled.
    let (status, _) = call(&app, Method::POST, "/api/trends/sync", Some(&admin), None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, body) = call(&app, Method::POST, "/api/trends/sync", Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, _) = call(&app, Method::POST, "/api/comments/sync", Some(&admin), Some(json!({ "channel_id": yt }))).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _) = call(&app, Method::POST, "/api/comments/sync", Some(&admin), Some(json!({ "channel_id": yt }))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (queued,): (i64,) = sqlx::query_as("select count(*) from jobs where kind = 'comment_sync' and ref_id = $1").bind(yt).fetch_one(&state.db).await.unwrap();
    assert_eq!(queued, 1);

    // A/B tests: together they must fit the daily budget (60-min rotation ≈ 2,424 units/day).
    let me = admin_id(&state).await;
    let (_, t1) = published_target(&state, me, yt, "vid-q1").await;
    let (_, t2) = published_target(&state, me, yt, "vid-q2").await;
    let test = |target: Uuid, rotation: i32| {
        json!({ "target_id": target, "variants": [{ "title": "A" }, { "title": "B" }], "rotation_minutes": rotation, "duration_hours": 48 })
    };
    let (status, first) = call(&app, Method::POST, "/api/ab-tests", Some(&admin), Some(test(t1, 60))).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let (status, body) = call(&app, Method::POST, "/api/ab-tests", Some(&admin), Some(test(t2, 60))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, _) = call(&app, Method::POST, "/api/ab-tests", Some(&admin), Some(test(t2, 360))).await;
    assert_eq!(status, StatusCode::CREATED);

    // With the rolling budget used up, a due switch waits instead of calling YouTube.
    sqlx::query("insert into quota_log (kind, units) values ('youtube_abtest', 3000)").execute(&state.db).await.unwrap();
    // (Only the A/B jobs should run here – not the manual comment and trend syncs queued above.)
    sqlx::query("delete from jobs where kind <> 'ab_test'").execute(&state.db).await.unwrap();
    let before = server.received_requests().await.unwrap().len();
    step(&state, &["ab_test"]).await;
    assert_eq!(server.received_requests().await.unwrap().len(), before);
    let (_, t) = call(&app, Method::GET, &format!("/api/ab-tests/{}", first["id"].as_str().unwrap()), Some(&admin), None).await;
    assert_eq!(t["status"], "planned");
    let (queued,): (i64,) = sqlx::query_as("select count(*) from jobs where kind = 'ab_test' and status = 'queued' and run_at > now() + interval '30 minutes'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(queued, 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn platform_commands_and_the_agent_gate(pool: PgPool) {
    let server = MockServer::start().await;
    let (app, state, admin) = setup(pool, &server).await;
    let (ig, _) = insert_channel(&state, "instagram", &["instagram_manage_comments"]).await;
    sqlx::query("insert into comments (channel_id, remote_id, remote_media_id, published_at, text) values ($1, 'c1', 'm1', now(), 'Hallo')")
        .bind(ig)
        .execute(&state.db)
        .await
        .unwrap();
    let img = upload(&app, &admin, "a.jpg", "image/jpeg", jpeg(1080, 1080)).await;

    let (_, catalog) = call(&app, Method::GET, "/api/commands", Some(&admin), None).await;
    let entry = |name: &str| catalog.as_array().unwrap().iter().find(|c| c["name"] == name).cloned().unwrap_or(Value::Null);
    assert_eq!(entry("comment.reply")["approval"], "always");
    assert_eq!(entry("comment.mark_done")["approval"], "never");
    assert_eq!(entry("abtest.create")["risk"], "publish");
    assert!(entry("post.create")["input_schema"]["properties"]["media_items"].is_object());
    for n in ["comment.list", "idea.create", "trend.list", "manual_task.done", "analytics.retention", "analytics.best_times", "series.list", "post_comment.create"] {
        assert!(entry(n).is_object(), "missing {n}");
    }

    // A gallery post through the registry.
    let (status, r) = call(
        &app,
        Method::POST,
        "/api/commands/post.create",
        Some(&admin),
        Some(json!({ "input": { "title": "Karussell", "kind": "gallery", "media_items": [{ "media_id": img["id"] }],
                                "targets": [{ "channel_id": ig, "options": { "media_type": "FEED" } }] } })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["result"]["kind"], "gallery");

    // An agent may read the inbox, but a public reply becomes a proposal.
    let (status, t) = call(&app, Method::POST, "/api/me/tokens", Some(&admin), Some(json!({ "name": "Claude", "kind": "agent" }))).await;
    assert_eq!(status, StatusCode::CREATED, "{t}");
    let agent = t["token"].as_str().unwrap();
    let (status, list) = call(&app, Method::POST, "/api/commands/comment.list", Some(agent), Some(json!({ "input": {} }))).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let id = list["result"][0]["id"].as_str().unwrap();
    let (status, r) = call(&app, Method::POST, "/api/commands/comment.reply", Some(agent), Some(json!({ "input": { "id": id, "text": "Danke!" }, "reason": "Test" }))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{r}");
    assert_eq!(r["status"], "proposed");
    assert!(server.received_requests().await.unwrap().is_empty(), "nothing was sent to Instagram");
    let (status, r) = call(&app, Method::POST, "/api/commands/comment.mark_done", Some(agent), Some(json!({ "input": { "id": id } }))).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert!(r["result"]["done_at"].is_string());
}
