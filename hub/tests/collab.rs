//! Integration tests for the collaboration features (comments, project, series, calendar, webhooks, insights).
//! Run with `DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout cargo test -p fanout-hub`.

use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use chrono::{Datelike, Days, Duration, NaiveTime, Utc};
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

async fn me_id(app: &Router, token: &str) -> Uuid {
    let (_, me) = call(app, Method::GET, "/api/me", Some(token), None).await;
    me["id"].as_str().unwrap().parse().unwrap()
}

/// A published target with one metric snapshot `age_hours` after publishing.
async fn published(state: &AppState, author: Uuid, channel: Uuid, text: &str, at: chrono::DateTime<Utc>, views: i64, age_hours: i64) -> Uuid {
    let (post,): (Uuid,) = sqlx::query_as("insert into posts (title, description, status, created_by) values ('P', $1, 'published', $2) returning id")
        .bind(text)
        .bind(author)
        .fetch_one(&state.db)
        .await
        .unwrap();
    let (target,): (Uuid,) = sqlx::query_as(
        "insert into post_targets (post_id, channel_id, status, published_at, remote_id) values ($1, $2, 'published', $3, $4) returning id",
    )
    .bind(post)
    .bind(channel)
    .bind(at)
    .bind(Uuid::new_v4().to_string())
    .fetch_one(&state.db)
    .await
    .unwrap();
    sqlx::query("insert into metric_snapshots (target_id, at, views, likes, comments, shares) values ($1, $2, $3, $4, 0, 0)")
        .bind(target)
        .bind(at + Duration::hours(age_hours))
        .bind(views)
        .bind(views / 20)
        .execute(&state.db)
        .await
        .unwrap();
    post
}

/// A local webhook receiver answering with `status` (changeable) and recording the bodies.
struct Receiver {
    url: String,
    bodies: Arc<Mutex<Vec<Value>>>,
    status: Arc<AtomicU16>,
}

async fn receiver() -> Receiver {
    fanout_hub::notify::allow_loopback_webhooks_for_tests();
    let bodies: Arc<Mutex<Vec<Value>>> = Arc::default();
    let status = Arc::new(AtomicU16::new(204));
    let (b, s) = (bodies.clone(), status.clone());
    let app = Router::new().route(
        "/hook",
        axum::routing::post(move |axum::Json(body): axum::Json<Value>| {
            let (b, s) = (b.clone(), s.clone());
            async move {
                b.lock().unwrap().push(body);
                StatusCode::from_u16(s.load(Ordering::Relaxed)).unwrap()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Receiver { url: format!("http://127.0.0.1:{}/hook", addr.port()), bodies, status }
}

#[sqlx::test(migrations = "./migrations")]
async fn timecode_comments(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;
    let viewer = create_user(&app, &admin, "viewer@fanout.test", "viewer").await;
    let (_, post) = call(&app, Method::POST, "/api/posts", Some(&editor), Some(json!({ "title": "Review", "description": "" }))).await;
    let id = post["id"].as_str().unwrap();
    assert_eq!(post["comment_count"], 0);
    let base = format!("/api/posts/{id}/comments");

    let (status, c) = call(&app, Method::POST, &base, Some(&viewer), Some(json!({ "body": "Schnitt zu hart", "timecode_ms": 12500 }))).await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!(c["timecode_ms"], 12500);
    assert_eq!(c["resolved"], false);
    let cid = c["id"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::POST, &base, Some(&viewer), Some(json!({ "body": "  " }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&app, Method::POST, &base, Some(&viewer), Some(json!({ "body": "x", "timecode_ms": -1 }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, reply) = call(&app, Method::POST, &base, Some(&editor), Some(json!({ "body": "Passe ich an", "parent_id": cid }))).await;
    assert_eq!(status, StatusCode::CREATED);
    // A reply to a reply lands in the same thread.
    let (_, nested) = call(&app, Method::POST, &base, Some(&viewer), Some(json!({ "body": "Danke", "parent_id": reply["id"] }))).await;
    assert_eq!(nested["parent_id"], cid.as_str());
    call(&app, Method::POST, &base, Some(&viewer), Some(json!({ "body": "Allgemein" }))).await;

    let (status, threads) = call(&app, Method::GET, &base, Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK);
    let threads = threads.as_array().unwrap();
    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0]["id"], cid.as_str());
    assert_eq!(threads[0]["replies"].as_array().unwrap().len(), 2);
    assert_eq!(threads[1]["timecode_ms"], Value::Null);

    let (_, detail) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&viewer), None).await;
    assert_eq!(detail["comment_count"], 4);
    assert_eq!(detail["open_comment_count"], 2);
    let (_, list) = call(&app, Method::GET, "/api/posts", Some(&viewer), None).await;
    assert_eq!(list[0]["comment_count"], 4);

    // Only the author edits; resolving needs edit rights on the post.
    let (status, _) = call(&app, Method::PATCH, &format!("{base}/{cid}"), Some(&editor), Some(json!({ "body": "fremd" }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, edited) = call(&app, Method::PATCH, &format!("{base}/{cid}"), Some(&viewer), Some(json!({ "body": "Schnitt etwas zu hart", "timecode_ms": null }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edited["timecode_ms"], Value::Null);
    assert!(edited["edited_at"].is_string());
    assert_eq!(edited["replies"].as_array().unwrap().len(), 2);
    let (status, _) = call(&app, Method::POST, &format!("{base}/{cid}/resolve"), Some(&viewer), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, resolved) = call(&app, Method::POST, &format!("{base}/{cid}/resolve"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resolved["resolved"], true);
    assert_eq!(resolved["resolved_by"]["email"], "editor@fanout.test");
    let (_, detail) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&viewer), None).await;
    assert_eq!(detail["open_comment_count"], 1);
    let (_, reopened) = call(&app, Method::POST, &format!("{base}/{cid}/resolve"), Some(&editor), Some(json!({ "resolved": false }))).await;
    assert_eq!(reopened["resolved"], false);

    // Deleting: own comments only (editor has no post.edit.any); deleting a root removes its replies.
    let (status, _) = call(&app, Method::DELETE, &format!("{base}/{cid}"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, Method::DELETE, &format!("{base}/{cid}"), Some(&viewer), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, detail) = call(&app, Method::GET, &format!("/api/posts/{id}"), Some(&viewer), None).await;
    assert_eq!(detail["comment_count"], 1);

    let (status, _) = call(&app, Method::GET, &format!("/api/posts/{}/comments", Uuid::new_v4()), Some(&viewer), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "./migrations")]
async fn post_project_is_opaque_json(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let project = json!({ "version": 1, "canvas": { "width": 1080, "height": 1920, "fps": 30 }, "video": [] });
    let (status, post) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "Edit", "project": project }))).await;
    assert_eq!(status, StatusCode::CREATED, "{post}");
    assert_eq!(post["project"], project);
    assert_eq!(post["has_project"], true);
    let id = post["id"].as_str().unwrap();

    let (_, list) = call(&app, Method::GET, "/api/posts", Some(&admin), None).await;
    assert!(list[0].get("project").is_none());
    assert_eq!(list[0]["has_project"], true);

    for bad in [json!({ "version": 2 }), json!([1, 2]), json!({ "video": [] }), json!({ "version": 1, "pad": "x".repeat(600 * 1024) })] {
        let (status, body) = call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&admin), Some(json!({ "project": bad }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    // Other updates leave it alone, null clears it.
    let (_, updated) = call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&admin), Some(json!({ "title": "Neu" }))).await;
    assert_eq!(updated["project"], project);
    let (_, cleared) = call(&app, Method::PATCH, &format!("/api/posts/{id}"), Some(&admin), Some(json!({ "project": null }))).await;
    assert_eq!(cleared["project"], Value::Null);
    assert_eq!(cleared["has_project"], false);
}

#[sqlx::test(migrations = "./migrations")]
async fn series_slots(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;
    let viewer = create_user(&app, &admin, "viewer@fanout.test", "viewer").await;
    let channel = insert_channel(&state, "youtube").await;
    let today = fanout_hub::berlin::today();
    let start = today - Days::new(14);
    let cadence = json!({ "kind": "interval", "every_days": 7, "start": start, "time": "18:00" });
    let input = json!({ "name": "Wochenrückblick", "channel_ids": [channel], "cadence": cadence, "checklist": ["Thumbnail", { "label": "Musik" }], "color": "#FF8800" });

    let (status, _) = call(&app, Method::POST, "/api/series", Some(&viewer), Some(input.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, Method::POST, "/api/series", Some(&editor), Some(json!({ "name": "X", "cadence": { "kind": "weekly", "weekdays": [9], "time": "18:00" } }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, series) = call(&app, Method::POST, "/api/series", Some(&editor), Some(input)).await;
    assert_eq!(status, StatusCode::CREATED, "{series}");
    assert_eq!(series["color"], "#ff8800");
    assert_eq!(series["checklist"][1]["label"], "Musik");
    assert_eq!(series["channels"][0]["id"], channel.to_string());
    let sid = series["id"].as_str().unwrap().to_owned();

    // Episode 1 went out an hour after the first slot; episode 2 is a draft without date.
    let author = me_id(&app, &editor).await;
    let first_slot = fanout_hub::berlin::from_local(start.and_time(NaiveTime::from_hms_opt(18, 0, 0).unwrap()));
    let p1 = published(&state, author, channel, "Folge 1", first_slot + Duration::hours(1), 100, 72).await;
    let (status, _) = call(&app, Method::PATCH, &format!("/api/posts/{p1}"), Some(&admin), Some(json!({ "series_id": sid, "episode": 1 }))).await;
    assert_eq!(status, StatusCode::CONFLICT); // published posts are not editable through the API
    sqlx::query("update posts set series_id = $2, episode = 1 where id = $1").bind(p1).bind(Uuid::parse_str(&sid).unwrap()).execute(&state.db).await.unwrap();
    let (status, draft) = call(&app, Method::POST, "/api/posts", Some(&editor), Some(json!({ "title": "Folge 2", "series_id": sid, "episode": 2 }))).await;
    assert_eq!(status, StatusCode::CREATED, "{draft}");
    assert_eq!(draft["series_id"], sid.as_str());
    assert_eq!(draft["episode"], 2);
    let (status, _) = call(&app, Method::POST, "/api/posts", Some(&editor), Some(json!({ "title": "X", "series_id": Uuid::new_v4() }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, slots) = call(&app, Method::GET, &format!("/api/series/{sid}/slots?from={start}&to={}", today + Days::new(14)), Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK, "{slots}");
    let slots_list = slots["slots"].as_array().unwrap();
    assert_eq!(slots_list.len(), 5);
    assert_eq!(slots_list[0]["status"], "filled");
    assert_eq!(slots_list[0]["post"]["id"], p1.to_string());
    assert_eq!(slots_list[1]["status"], "missing");
    assert_eq!(slots_list[3]["status"], "open");
    assert_eq!(slots["unassigned"][0]["title"], "Folge 2");

    let (_, one) = call(&app, Method::GET, &format!("/api/series/{sid}"), Some(&viewer), None).await;
    assert_eq!(one["post_count"], 2);
    let (status, patched) = call(&app, Method::PATCH, &format!("/api/series/{sid}"), Some(&editor), Some(json!({ "active": false, "color": null }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(patched["active"], false);
    assert_eq!(patched["color"], Value::Null);
    let (_, active) = call(&app, Method::GET, "/api/series?active=true", Some(&viewer), None).await;
    assert_eq!(active.as_array().unwrap().len(), 0);
    let (status, _) = call(&app, Method::DELETE, &format!("/api/series/{sid}"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{}", draft["id"].as_str().unwrap()), Some(&editor), None).await;
    assert_eq!(post["series_id"], Value::Null);
}

#[sqlx::test(migrations = "./migrations")]
async fn calendar_events_holidays_and_reminders(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;
    let viewer = create_user(&app, &admin, "viewer@fanout.test", "viewer").await;
    let hook = receiver().await;
    let (status, _) = call(&app, Method::POST, "/api/admin/webhooks", Some(&admin), Some(json!({ "name": "Team", "kind": "slack", "url": hook.url, "events": ["reminder"] }))).await;
    assert_eq!(status, StatusCode::CREATED);

    let today = fanout_hub::berlin::today();
    let event = json!({ "title": "Messe", "kind": "event", "starts_on": today + Days::new(2), "ends_on": today + Days::new(4), "reminder_days_before": 3 });
    let (status, _) = call(&app, Method::POST, "/api/calendar/events", Some(&viewer), Some(event.clone())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, created) = call(&app, Method::POST, "/api/calendar/events", Some(&editor), Some(event)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let eid = created["id"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::POST, "/api/calendar/events", Some(&editor), Some(json!({ "title": "X", "kind": "party", "starts_on": today }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&app, Method::POST, "/api/calendar/events", Some(&editor), Some(json!({ "title": "X", "starts_on": today, "ends_on": today - Days::new(1) }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Not due yet: starts in 10 days, reminder 3 days before.
    call(&app, Method::POST, "/api/calendar/events", Some(&editor), Some(json!({ "title": "Später", "starts_on": today + Days::new(10), "reminder_days_before": 3 }))).await;

    let (status, range) = call(&app, Method::GET, &format!("/api/calendar?from={today}&to={}", today + Days::new(30)), Some(&viewer), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(range["events"].as_array().unwrap().len(), 2);
    let (_, xmas) = call(&app, Method::GET, &format!("/api/calendar?from={y}-12-20&to={y}-12-31", y = today.year()), Some(&viewer), None).await;
    let names: Vec<&str> = xmas["holidays"].as_array().unwrap().iter().filter_map(|h| h["name"].as_str()).collect();
    assert_eq!(names, ["1. Weihnachtsfeiertag", "2. Weihnachtsfeiertag"]);
    assert_eq!(xmas["holidays"][0]["nationwide"], true);
    let (_, hol) = call(&app, Method::GET, "/api/calendar/holidays?year=2026", Some(&viewer), None).await;
    let fron = hol.as_array().unwrap().iter().find(|h| h["name"] == "Fronleichnam").unwrap();
    assert_eq!(fron["date"], "2026-06-04");
    assert!(fron["states"].as_array().unwrap().contains(&json!("NW")));

    assert_eq!(fanout_hub::api::calendar::send_due_reminders(&state).await.unwrap(), 1);
    assert_eq!(fanout_hub::api::calendar::send_due_reminders(&state).await.unwrap(), 0);
    fanout_hub::notify::deliver_due(&state).await.unwrap();
    let bodies = hook.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1);
    assert!(bodies[0]["text"].as_str().unwrap().contains("Erinnerung: Messe (in 2 Tagen)"), "{}", bodies[0]);

    // Moving the date re-arms the reminder.
    let (status, _) = call(&app, Method::PATCH, &format!("/api/calendar/events/{eid}"), Some(&editor), Some(json!({ "starts_on": today + Days::new(1) }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fanout_hub::api::calendar::send_due_reminders(&state).await.unwrap(), 1);
    let (status, _) = call(&app, Method::DELETE, &format!("/api/calendar/events/{eid}"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "./migrations")]
async fn webhooks_are_admin_only_and_never_leak_the_url(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let publisher = create_user(&app, &admin, "pub@fanout.test", "publisher").await;
    let hook = receiver().await;

    let (status, _) = call(&app, Method::GET, "/api/admin/webhooks", Some(&publisher), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, Method::POST, "/api/admin/webhooks", Some(&admin), Some(json!({ "name": "X", "kind": "discord", "url": "https://evil.example/api/webhooks/1/x" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&app, Method::POST, "/api/admin/webhooks", Some(&admin), Some(json!({ "name": "X", "kind": "discord", "url": hook.url, "events": ["weekly"] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, events) = call(&app, Method::GET, "/api/admin/webhooks/events", Some(&admin), None).await;
    assert_eq!(events.as_array().unwrap().len(), fanout_hub::notify::EVENTS.len());

    let (status, created) = call(&app, Method::POST, "/api/admin/webhooks", Some(&admin), Some(json!({ "name": "Discord", "kind": "discord", "url": hook.url, "events": ["review_requested", "post_failed"] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert!(!created.to_string().contains("/hook"));
    assert_eq!(created["url_hint"], "127.0.0.1/…");
    let wid = created["id"].as_str().unwrap().to_owned();
    let (enc,): (Vec<u8>,) = sqlx::query_as("select url_enc from webhooks").fetch_one(&state.db).await.unwrap();
    assert!(!String::from_utf8_lossy(&enc).contains("127.0.0.1"));

    let (status, ok) = call(&app, Method::POST, &format!("/api/admin/webhooks/{wid}/test"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{ok}");
    assert_eq!(hook.bodies.lock().unwrap()[0]["allowed_mentions"]["parse"], json!([]));

    // Submitting a post for review notifies; a server error is retried, the URL never shows up in errors.
    hook.status.store(500, Ordering::Relaxed);
    let (_, post) = call(&app, Method::POST, "/api/posts", Some(&publisher), Some(json!({ "title": "Bitte prüfen" }))).await;
    let (status, _) = call(&app, Method::POST, &format!("/api/posts/{}/submit", post["id"].as_str().unwrap()), Some(&publisher), None).await;
    assert_eq!(status, StatusCode::OK);
    let (jobs,): (i64,) = sqlx::query_as("select count(*) from jobs where kind = 'notify' and status = 'queued'").fetch_one(&state.db).await.unwrap();
    assert_eq!(jobs, 1);
    fanout_hub::notify::deliver_due(&state).await.unwrap();
    let (_, deliveries) = call(&app, Method::GET, &format!("/api/admin/webhooks/{wid}/deliveries"), Some(&admin), None).await;
    assert_eq!(deliveries[0]["status"], "queued");
    assert_eq!(deliveries[0]["attempts"], 1);
    assert!(deliveries[0]["last_error"].as_str().unwrap().contains("500"));
    assert!(!deliveries.to_string().contains("/hook"));
    let (status, err) = call(&app, Method::POST, &format!("/api/admin/webhooks/{wid}/test"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(!err.to_string().contains("/hook"));

    hook.status.store(204, Ordering::Relaxed);
    sqlx::query("update notification_log set next_attempt_at = now()").execute(&state.db).await.unwrap();
    fanout_hub::notify::deliver_due(&state).await.unwrap();
    let (_, list) = call(&app, Method::GET, "/api/admin/webhooks", Some(&admin), None).await;
    assert_eq!(list[0]["last_status"], "sent");
    let texts: Vec<String> = hook.bodies.lock().unwrap().iter().map(|b| b.to_string()).collect();
    assert!(texts.last().unwrap().contains("Zur Freigabe: Bitte prüfen"));

    // Unsubscribed events are not queued; inactive hooks get nothing.
    fanout_hub::notify::proposal_created(&state, Uuid::new_v4(), "post.schedule", "Post planen", "Admin").await;
    let (_, patched) = call(&app, Method::PATCH, &format!("/api/admin/webhooks/{wid}"), Some(&admin), Some(json!({ "active": false, "events": ["proposal_created"] }))).await;
    assert_eq!(patched["active"], false);
    fanout_hub::notify::proposal_created(&state, Uuid::new_v4(), "post.schedule", "Post planen", "Admin").await;
    let (count,): (i64,) = sqlx::query_as("select count(*) from notification_log").fetch_one(&state.db).await.unwrap();
    assert_eq!(count, 1);
    let (status, _) = call(&app, Method::PATCH, &format!("/api/admin/webhooks/{wid}"), Some(&admin), Some(json!({ "kind": "slack" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&app, Method::DELETE, &format!("/api/admin/webhooks/{wid}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = "./migrations")]
async fn best_time_and_hashtags_from_own_data(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let author = me_id(&app, &admin).await;
    let channel = insert_channel(&state, "tiktok").await;
    let other = insert_channel(&state, "youtube").await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;

    let (status, thin) = call(&app, Method::GET, &format!("/api/insights/best-times/{channel}"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{thin}");
    assert_eq!(thin["source"], "defaults");
    assert_eq!(thin["sample_size"], 0);
    assert_eq!(thin["recommendations"].as_array().unwrap().len(), 5);

    // Strong posts on Tuesdays 19:00 Berlin, weak ones on Fridays 07:00 – eight weeks of history.
    let base = Utc::now() - Duration::days(70);
    let at_local = |weeks_ago: i64, weekday: u32, hour: u32| {
        let mut day = (base + Duration::weeks(weeks_ago)).date_naive();
        while day.weekday().number_from_monday() != weekday {
            day = day.succ_opt().unwrap();
        }
        fanout_hub::berlin::from_local(day.and_hms_opt(hour, 0, 0).unwrap())
    };
    for w in 0..8 {
        published(&state, author, channel, "Neu #Tutorial #fanout", at_local(w, 2, 19), 5000, 160).await;
        published(&state, author, channel, "Alt #fanout #langweilig", at_local(w, 5, 7), 500, 160).await;
    }
    published(&state, author, other, "#tutorial auf YouTube", at_local(1, 3, 12), 100, 160).await;

    let (_, best) = call(&app, Method::GET, &format!("/api/insights/best-times/{channel}"), Some(&admin), None).await;
    assert_eq!(best["source"], "own_data", "{best}");
    assert_eq!(best["sample_size"], 16);
    assert_eq!(best["recommendations"][0]["weekday"], 2);
    assert_eq!(best["recommendations"][0]["hour"], 19);
    assert_eq!(best["recommendations"][0]["confidence"], "high");

    let after = Utc::now() + Duration::days(1);
    let (status, next) = call(&app, Method::GET, &format!("/api/insights/best-times/{channel}/next?after={}", after.to_rfc3339().replace('+', "%2B")), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{next}");
    let at: chrono::DateTime<Utc> = next["at"].as_str().unwrap().parse().unwrap();
    assert!(at > after && at < after + Duration::days(8));
    assert_eq!((next["weekday"].as_u64(), next["hour"].as_u64()), (Some(2), Some(19)));

    let (_, tags) = call(&app, Method::GET, &format!("/api/insights/hashtags?channel_id={channel}"), Some(&admin), None).await;
    let tags = tags["tags"].as_array().unwrap();
    assert_eq!(tags[0]["tag"], "#Tutorial");
    assert_eq!(tags[0]["uses"], 8);
    assert_eq!(tags.last().unwrap()["tag"], "#langweilig");
    let (_, all) = call(&app, Method::GET, "/api/insights/hashtags?q=%23tut", Some(&admin), None).await;
    assert_eq!(all["tags"].as_array().unwrap().len(), 1);
    assert_eq!(all["tags"][0]["uses"], 9);
    assert_eq!(all["tags"][0]["channels"], 2);
    let (_, yt) = call(&app, Method::GET, "/api/insights/hashtags?platform=youtube", Some(&admin), None).await;
    assert_eq!(yt["tags"].as_array().unwrap().len(), 1);

    // Analytics permission is needed per channel.
    let (status, _) = call(&app, Method::GET, &format!("/api/insights/best-times/{channel}"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::OK);
    let analyst_less = create_user(&app, &admin, "nix@fanout.test", "viewer").await;
    sqlx::query("delete from role_permissions where permission = 'analytics.view'").execute(&state.db).await.unwrap();
    let (status, _) = call(&app, Method::GET, "/api/insights/hashtags", Some(&analyst_less), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// A user without global roles who holds `role` only on `channel`.
async fn scoped_user(app: &Router, admin: &str, email: &str, role: &str, channel: Uuid) -> String {
    let (status, body) = call(
        app,
        Method::POST,
        "/api/admin/users",
        Some(admin),
        Some(json!({ "name": email, "email": email, "password": "sicheres-passwort-1", "role_ids": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let token = login(app, email, "sicheres-passwort-1").await;
    let (_, roles) = call(app, Method::GET, "/api/admin/roles", Some(admin), None).await;
    let role_id = roles.as_array().unwrap().iter().find(|r| r["key"] == role).unwrap()["id"].as_str().unwrap().to_owned();
    let user_id = me_id(app, &token).await;
    let (status, body) =
        call(app, Method::POST, "/api/admin/assignments", Some(admin), Some(json!({ "role_id": role_id, "user_id": user_id, "channel_id": channel }))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    token
}

#[sqlx::test(migrations = "./migrations")]
async fn series_and_insights_respect_post_visibility(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let a = insert_channel(&state, "tiktok").await;
    let b = insert_channel(&state, "youtube").await;
    let scoped = scoped_user(&app, &admin, "agentur@fanout.test", "editor", a).await;

    // A series without channels is visible to the scoped user, but only with the posts it may see.
    let cadence = json!({ "kind": "weekly", "weekdays": [1], "time": "18:00" });
    let (_, open) = call(&app, Method::POST, "/api/series", Some(&admin), Some(json!({ "name": "Offen", "cadence": cadence }))).await;
    let open_id = open["id"].as_str().unwrap().to_owned();
    let (status, _) =
        call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "Geheim auf B", "targets": [{ "channel_id": b }], "series_id": open_id }))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, mine) =
        call(&app, Method::POST, "/api/posts", Some(&scoped), Some(json!({ "title": "Auf A", "targets": [{ "channel_id": a }], "series_id": open_id }))).await;
    assert_eq!(status, StatusCode::CREATED, "{mine}");
    call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "Ohne Kanal", "series_id": open_id }))).await;

    let (_, as_admin) = call(&app, Method::GET, &format!("/api/series/{open_id}"), Some(&admin), None).await;
    assert_eq!(as_admin["post_count"], 3);
    let (_, as_scoped) = call(&app, Method::GET, &format!("/api/series/{open_id}"), Some(&scoped), None).await;
    assert_eq!(as_scoped["post_count"], 1);
    let (_, listed) = call(&app, Method::GET, "/api/series", Some(&scoped), None).await;
    assert_eq!(listed[0]["post_count"], 1);
    let (status, slots) = call(&app, Method::GET, &format!("/api/series/{open_id}/slots"), Some(&scoped), None).await;
    assert_eq!(status, StatusCode::OK);
    let titles: Vec<&str> = slots["unassigned"].as_array().unwrap().iter().filter_map(|p| p["title"].as_str()).collect();
    assert_eq!(titles, ["Auf A"]);
    assert!(!slots.to_string().contains("Geheim"));
    let (_, admin_slots) = call(&app, Method::GET, &format!("/api/series/{open_id}/slots"), Some(&admin), None).await;
    assert_eq!(admin_slots["unassigned"].as_array().unwrap().len(), 3);

    // A series on channel B is invisible to the scoped user and cannot be assigned by it.
    let cadence = json!({ "kind": "weekly", "weekdays": [2], "time": "12:00" });
    let (_, hidden) = call(&app, Method::POST, "/api/series", Some(&admin), Some(json!({ "name": "Nur B", "channel_ids": [b], "cadence": cadence }))).await;
    let hidden_id = hidden["id"].as_str().unwrap().to_owned();
    let (status, _) = call(&app, Method::GET, &format!("/api/series/{hidden_id}"), Some(&scoped), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) =
        call(&app, Method::POST, "/api/posts", Some(&scoped), Some(json!({ "title": "X", "targets": [{ "channel_id": a }], "series_id": hidden_id }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mine_path = format!("/api/posts/{}", mine["id"].as_str().unwrap());
    let (status, _) = call(&app, Method::PATCH, &mine_path, Some(&scoped), Some(json!({ "series_id": hidden_id }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Nor can it put someone else's post into a series it can see (no edit rights on that post).
    let (_, others) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(json!({ "title": "Fremd auf A", "targets": [{ "channel_id": a }] }))).await;
    let others_path = format!("/api/posts/{}", others["id"].as_str().unwrap());
    let (status, _) = call(&app, Method::PATCH, &others_path, Some(&scoped), Some(json!({ "series_id": open_id }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Insights only use posts of channels the caller may see.
    let author = me_id(&app, &admin).await;
    published(&state, author, b, "Intern #geheim", Utc::now() - Duration::days(5), 1000, 100).await;
    published(&state, author, a, "Offen #sichtbar", Utc::now() - Duration::days(5), 1000, 100).await;
    let (_, tags) = call(&app, Method::GET, "/api/insights/hashtags", Some(&scoped), None).await;
    let names: Vec<&str> = tags["tags"].as_array().unwrap().iter().filter_map(|t| t["tag"].as_str()).collect();
    assert_eq!(names, ["#sichtbar"]);
    let (status, _) = call(&app, Method::GET, &format!("/api/insights/best-times/{b}"), Some(&scoped), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, Method::GET, &format!("/api/insights/best-times/{a}"), Some(&scoped), None).await;
    assert_eq!(status, StatusCode::OK);

    // analytics.view without post.view: no post-derived data.
    let (status, role) =
        call(&app, Method::POST, "/api/admin/roles", Some(&admin), Some(json!({ "key": "zahlen", "name": "Zahlen", "permissions": ["analytics.view"] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    let numbers = create_user(&app, &admin, "zahlen@fanout.test", "zahlen").await;
    let (_, tags) = call(&app, Method::GET, "/api/insights/hashtags", Some(&numbers), None).await;
    assert_eq!(tags["tags"], json!([]));
    let (status, _) = call(&app, Method::GET, &format!("/api/insights/best-times/{a}"), Some(&numbers), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
