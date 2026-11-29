//! The chunked upload client against a small mock Hub: chunking, retries with backoff, resume from the session
//! state, completion retry, fallback to the single request, cancel.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use fanout_connect::upload::{self, Kind, Options, StaticToken, Upload, UploadError};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
enum Fault {
    /// Answer with this status without storing the part.
    Status(u16),
    /// Store the part, then answer 502 (the response got lost on the way).
    StoreThenBadGateway,
}

#[derive(Default)]
struct Hub {
    sessions: bool,
    part_size: u64,
    total: u64,
    created: Option<Value>,
    parts: BTreeMap<u64, Vec<u8>>,
    faults: HashMap<u64, VecDeque<Fault>>,
    complete_faults: VecDeque<u16>,
    puts: HashMap<u64, u32>,
    gets: u32,
    deletes: u32,
    completed: Option<Vec<u8>>,
    single: Option<(HashMap<String, String>, Vec<u8>)>,
}

type Shared = Arc<Mutex<Hub>>;

fn state_json(hub: &Hub) -> Value {
    let count = hub.total.div_ceil(hub.part_size);
    let parts: Vec<Value> = hub
        .parts
        .iter()
        .map(|(n, b)| json!({ "number": n, "size": b.len() }))
        .collect();
    json!({ "id": "s1", "part_size": hub.part_size, "part_count": count, "parts": parts })
}

async fn create(State(hub): State<Shared>, body: axum::Json<Value>) -> Response {
    let mut hub = hub.lock().unwrap();
    if !hub.sessions {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(json!({ "error": { "code": "not_found", "message": "Nicht gefunden" } })),
        )
            .into_response();
    }
    hub.part_size = body["part_size"].as_u64().unwrap();
    hub.total = body["size"].as_u64().unwrap();
    hub.created = Some(body.0);
    (StatusCode::CREATED, axum::Json(state_json(&hub))).into_response()
}

async fn part(
    State(hub): State<Shared>,
    Path((_, n)): Path<(String, u64)>,
    body: Bytes,
) -> Response {
    let mut hub = hub.lock().unwrap();
    *hub.puts.entry(n).or_default() += 1;
    match hub.faults.get_mut(&n).and_then(VecDeque::pop_front) {
        Some(Fault::Status(s)) => return StatusCode::from_u16(s).unwrap().into_response(),
        Some(Fault::StoreThenBadGateway) => {
            hub.parts.insert(n, body.to_vec());
            return StatusCode::BAD_GATEWAY.into_response();
        }
        None => {}
    }
    hub.parts.insert(n, body.to_vec());
    axum::Json(state_json(&hub)).into_response()
}

async fn session(State(hub): State<Shared>) -> Response {
    let mut hub = hub.lock().unwrap();
    hub.gets += 1;
    axum::Json(state_json(&hub)).into_response()
}

async fn abort(State(hub): State<Shared>) -> StatusCode {
    hub.lock().unwrap().deletes += 1;
    StatusCode::NO_CONTENT
}

async fn complete(State(hub): State<Shared>) -> Response {
    let mut hub = hub.lock().unwrap();
    if let Some(s) = hub.complete_faults.pop_front() {
        return StatusCode::from_u16(s).unwrap().into_response();
    }
    let file: Vec<u8> = hub.parts.values().flatten().copied().collect();
    let size = file.len();
    hub.completed = Some(file);
    (
        StatusCode::CREATED,
        axum::Json(json!({ "id": "m1", "size": size })),
    )
        .into_response()
}

async fn single(
    State(hub): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    hub.lock().unwrap().single = Some((q, body.to_vec()));
    (StatusCode::CREATED, axum::Json(json!({ "id": "m2" }))).into_response()
}

async fn serve(hub: Hub) -> (String, Shared) {
    let shared = Arc::new(Mutex::new(hub));
    let app = Router::new()
        .route("/api/uploads", post(create))
        .route("/api/uploads/{id}", get(session).delete(abort))
        .route("/api/uploads/{id}/parts/{n}", put(part))
        .route("/api/uploads/{id}/complete", post(complete))
        .route("/api/media", post(single))
        .with_state(shared.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), shared)
}

fn file(len: usize) -> (tempfile::TempDir, std::path::PathBuf, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clip.mp4");
    let data: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(&path, &data).unwrap();
    (dir, path, data)
}

fn opts() -> Options {
    Options {
        part_size: 1000,
        attempts: 4,
        backoff: Duration::from_millis(5),
        ..Options::default()
    }
}

fn spec(path: &std::path::Path) -> Upload<'_> {
    Upload {
        kind: Kind::Media,
        path,
        filename: "clip.mp4".into(),
        content_type: "video/mp4".into(),
        params: vec![
            ("duration_ms".into(), "4200".into()),
            ("tags".into(), "a, b".into()),
            ("width".into(), "".into()),
        ],
    }
}

type Seen = Arc<Mutex<Vec<(u64, u64)>>>;

fn recorder() -> (upload::Progress, Seen) {
    let seen: Seen = Arc::default();
    let s = seen.clone();
    (
        Arc::new(move |sent, total| s.lock().unwrap().push((sent, total))),
        seen,
    )
}

#[tokio::test]
async fn chunks_retry_and_resume() {
    let (_dir, path, data) = file(2500);
    let mut hub = Hub {
        sessions: true,
        ..Hub::default()
    };
    hub.faults
        .insert(2, VecDeque::from([Fault::Status(504), Fault::Status(503)]));
    hub.faults
        .insert(3, VecDeque::from([Fault::StoreThenBadGateway]));
    hub.complete_faults = VecDeque::from([504]);
    let (url, hub) = serve(hub).await;
    let (progress, seen) = recorder();

    let http = reqwest::Client::new();
    let reply = upload::upload(
        &http,
        &url,
        &StaticToken("t".into()),
        &spec(&path),
        &opts(),
        progress,
        Arc::default(),
    )
    .await
    .unwrap();
    assert_eq!(reply.status, 201, "{:?}", reply.body);
    assert_eq!(reply.body["id"], "m1");

    let hub = hub.lock().unwrap();
    assert!(
        hub.completed.as_deref() == Some(&data[..]),
        "assembled file differs"
    );
    assert_eq!(hub.puts[&1], 1);
    assert_eq!(hub.puts[&2], 3, "part 2: two failures, then stored");
    assert_eq!(
        hub.puts[&3], 1,
        "part 3 arrived despite the 502; the session state says so, no resend"
    );
    assert!(hub.gets >= 1);
    assert_eq!(hub.deletes, 0);
    let created = hub.created.as_ref().unwrap();
    assert_eq!(created["kind"], "media");
    assert_eq!(created["size"], 2500);
    assert_eq!(created["duration_ms"], 4200);
    assert_eq!(created["tags"], json!(["a", "b"]));
    assert!(created.get("width").is_none());

    let seen = seen.lock().unwrap();
    assert_eq!(*seen.last().unwrap(), (2500, 2500));
    assert!(
        seen.windows(2).all(|w| w[0].0 <= w[1].0),
        "progress must not go backwards: {seen:?}"
    );
}

#[tokio::test]
async fn falls_back_to_one_request_on_old_hubs() {
    let (_dir, path, data) = file(1500);
    let (url, hub) = serve(Hub::default()).await;
    let (progress, seen) = recorder();
    let reply = upload::upload(
        &reqwest::Client::new(),
        &url,
        &StaticToken("t".into()),
        &spec(&path),
        &opts(),
        progress,
        Arc::default(),
    )
    .await
    .unwrap();
    assert_eq!(reply.status, 201);
    assert_eq!(reply.body["id"], "m2");
    let hub = hub.lock().unwrap();
    let (query, body) = hub.single.as_ref().unwrap();
    assert!(body == &data);
    assert_eq!(query["filename"], "clip.mp4");
    assert_eq!(query["duration_ms"], "4200");
    assert!(!query.contains_key("width"));
    assert_eq!(*seen.lock().unwrap().last().unwrap(), (1500, 1500));
}

#[tokio::test]
async fn gives_up_after_the_attempts_and_aborts() {
    let (_dir, path, _) = file(2500);
    let mut hub = Hub {
        sessions: true,
        ..Hub::default()
    };
    hub.faults
        .insert(2, VecDeque::from([Fault::Status(504); 10]));
    let (url, hub) = serve(hub).await;
    let (progress, _) = recorder();
    let err = upload::upload(
        &reqwest::Client::new(),
        &url,
        &StaticToken("t".into()),
        &spec(&path),
        &opts(),
        progress,
        Arc::default(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, UploadError::Network(ref m) if m.contains("504")),
        "{err:?}"
    );
    let hub = hub.lock().unwrap();
    assert_eq!(hub.puts[&2], 4);
    assert_eq!(hub.deletes, 1);
    assert!(hub.completed.is_none());
}

#[tokio::test]
async fn a_refused_part_is_returned_and_the_session_aborted() {
    let (_dir, path, _) = file(2500);
    let mut hub = Hub {
        sessions: true,
        ..Hub::default()
    };
    hub.faults.insert(1, VecDeque::from([Fault::Status(400)]));
    let (url, hub) = serve(hub).await;
    let (progress, _) = recorder();
    let reply = upload::upload(
        &reqwest::Client::new(),
        &url,
        &StaticToken("t".into()),
        &spec(&path),
        &opts(),
        progress,
        Arc::default(),
    )
    .await
    .unwrap();
    assert_eq!(reply.status, 400);
    let hub = hub.lock().unwrap();
    assert_eq!(hub.puts[&1], 1);
    assert_eq!(hub.deletes, 1);
}

#[tokio::test]
async fn cancel_aborts_the_session() {
    let (_dir, path, _) = file(5000);
    let (url, hub) = serve(Hub {
        sessions: true,
        ..Hub::default()
    })
    .await;
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    // Cancel once the first part is through.
    let progress: upload::Progress = Arc::new(move |sent, _| {
        if sent >= 1000 {
            flag.store(true, Ordering::SeqCst);
        }
    });
    let err = upload::upload(
        &reqwest::Client::new(),
        &url,
        &StaticToken("t".into()),
        &spec(&path),
        &opts(),
        progress,
        cancel,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, UploadError::Canceled), "{err:?}");
    let hub = hub.lock().unwrap();
    assert_eq!(hub.deletes, 1);
    assert!(hub.completed.is_none());
    assert!(hub.parts.len() < 5);
}
