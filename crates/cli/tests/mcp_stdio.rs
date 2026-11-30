//! Starts the real `fanout mcp` binary and speaks MCP over stdio with it (initialize, tools/list,
//! tools/call) against a mock Hub. No keyring, no production Hub: the login comes from
//! `FANOUT_HUB_URL` / `FANOUT_TOKEN`, data and cache dirs are temporary.

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

#[derive(Clone, Default)]
struct Mock {
    calls: Arc<Mutex<Vec<(String, Value)>>>,
}

fn authorized(h: &HeaderMap) -> bool {
    h.get("authorization")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("Bearer fanout_"))
}

async fn mock_hub() -> (String, Mock) {
    let mock = Mock::default();
    let app = Router::new()
        .route(
            "/api/me",
            get(|h: HeaderMap| async move {
                if !authorized(&h) {
                    return (StatusCode::UNAUTHORIZED, Json(json!({"error": {"code": "unauthenticated", "message": "Nicht angemeldet"}})));
                }
                (StatusCode::OK, Json(json!({"id": "u1", "name": "Testerin", "email": "t@fanout.test", "permissions": ["post.view"]})))
            }),
        )
        .route(
            "/api/commands",
            get(|| async {
                Json(json!([
                    {"name": "post.list", "title": "Posts auflisten", "description": "Listet Posts.", "risk": "read",
                     "permissions": ["post.view"], "approval": "never", "human_only": false,
                     "input_schema": {"type": "object", "properties": {"status": {"type": "string"}}, "additionalProperties": false},
                     "output_schema": {}},
                    {"name": "post.schedule", "title": "Post planen", "description": "Plant einen Post.", "risk": "publish",
                     "permissions": ["post.publish"], "approval": "always", "human_only": false,
                     "input_schema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]},
                     "output_schema": {}},
                    {"name": "proposal.approve", "title": "Vorschlag freigeben", "description": "x", "risk": "write",
                     "approval": "never", "human_only": true, "input_schema": {"type": "object"}, "output_schema": {}}
                ]))
            }),
        )
        .route(
            "/api/commands/{name}",
            post(|State(m): State<Mock>, Path(name): Path<String>, Json(body): Json<Value>| async move {
                m.calls.lock().unwrap().push((name.clone(), body.clone()));
                if name == "post.schedule" {
                    return (
                        StatusCode::ACCEPTED,
                        Json(json!({"status": "proposed", "proposal": {"id": "p-1", "summary": "Post planen – „Herbst“", "status": "pending", "reason": body["reason"]}})),
                    );
                }
                (StatusCode::OK, Json(json!({"status": "done", "result": [{"id": "1", "title": "Herbst", "status": "draft"}]})))
            }),
        )
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://127.0.0.1:{}", addr.port()), mock)
}

struct Client {
    _child: Child,
    stdin: ChildStdin,
    lines: tokio::io::Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl Client {
    fn spawn(hub: Option<(&str, &str)>, data: &std::path::Path, cache: &std::path::Path) -> Client {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_fanout"));
        cmd.arg("mcp")
            .env("FANOUT_DATA_DIR", data)
            .env("FANOUT_CACHE_DIR", cache)
            .env("FANOUT_NO_KEYRING", "1")
            .env_remove("FANOUT_HUB_URL")
            .env_remove("FANOUT_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some((url, token)) = hub {
            cmd.env("FANOUT_HUB_URL", url).env("FANOUT_TOKEN", token);
        }
        let mut child = cmd.spawn().expect("spawn fanout mcp");
        let stdin = child.stdin.take().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Client {
            _child: child,
            stdin,
            lines,
            next_id: 1,
        }
    }

    async fn send(&mut self, msg: Value) {
        let mut line = serde_json::to_string(&msg).unwrap();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.unwrap();
        self.stdin.flush().await.unwrap();
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            let line = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line())
                .await
                .expect("response in time")
                .unwrap()
                .expect("server closed stdout");
            let v: Value = serde_json::from_str(&line).expect("stdout carries only JSON-RPC");
            if v.get("id") == Some(&json!(id)) {
                return v;
            }
        }
    }

    async fn initialize(&mut self) -> Value {
        let r = self
            .request(
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
            )
            .await;
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        r
    }

    async fn call(&mut self, name: &str, args: Value) -> Value {
        self.request("tools/call", json!({"name": name, "arguments": args}))
            .await["result"]
            .clone()
    }
}

fn tool_names(list: &Value) -> Vec<String> {
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

fn text_of(result: &Value) -> String {
    result["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn handshake_lists_local_and_hub_tools_and_gates_risky_calls() {
    let (url, mock) = mock_hub().await;
    let data = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut c = Client::spawn(Some((&url, "fanout_agt_test")), data.path(), cache.path());

    let init = c.initialize().await;
    assert_eq!(init["result"]["serverInfo"]["name"], "fanout");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("allow-folder")
    );

    let list = c.request("tools/list", json!({})).await;
    let names = tool_names(&list);
    for expected in [
        "fanout_status",
        "media_probe",
        "media_analyze",
        "media_beats",
        "media_frames",
        "transcribe",
        "cut_suggestions",
        "render_project",
        "upload_file",
        "create_draft_from_file",
        "synth_docs",
        "synth_presets",
        "synth_instantiate_preset",
        "synth_render",
        "synth_sfx",
        "post_list",
        "post_schedule",
    ] {
        assert!(
            names.contains(&expected.to_owned()),
            "missing tool {expected}: {names:?}"
        );
    }
    assert!(
        !names.contains(&"proposal_approve".to_owned()),
        "human-only commands are not offered"
    );
    let schedule = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "post_schedule")
        .unwrap();
    assert!(schedule["inputSchema"]["properties"]["approval_note"].is_object());
    assert!(
        schedule["description"]
            .as_str()
            .unwrap()
            .contains("Freigabe")
    );

    // Risky Hub command → proposal, with the note forwarded as reason.
    let r = c
        .call(
            "post_schedule",
            json!({"id": "post-1", "approval_note": "Wochenplan"}),
        )
        .await;
    assert_ne!(r["isError"], json!(true));
    assert!(text_of(&r).contains("braucht eine Freigabe"));
    {
        let calls = mock.calls.lock().unwrap();
        let (name, body) = calls.iter().find(|(n, _)| n == "post.schedule").unwrap();
        assert_eq!(name, "post.schedule");
        assert_eq!(body["input"], json!({"id": "post-1"}));
        assert_eq!(body["reason"], "Wochenplan");
    }

    let r = c.call("post_list", json!({"status": "draft"})).await;
    assert!(text_of(&r).contains("Herbst"));

    // Local tools: no folder allowed → explains how to allow one.
    let outside = data.path().join("clip.mp4");
    std::fs::write(&outside, b"not a video").unwrap();
    let r = c
        .call("media_probe", json!({"path": outside.to_string_lossy()}))
        .await;
    assert_eq!(r["isError"], json!(true));
    assert!(text_of(&r).contains("fanout config allow-folder"));

    let r = c.call("synth_presets", json!({})).await;
    assert!(text_of(&r).contains("lofi_chill"));
    let r = c.call("synth_docs", json!({})).await;
    assert!(text_of(&r).contains("fanout-synth"));

    // Music lands in the cache (always allowed) with a beat grid.
    let r = c
        .call(
            "synth_instantiate_preset",
            json!({"preset": "techno_minimal", "seconds": 4}),
        )
        .await;
    let song: Value = serde_json::from_str(&text_of(&r)).unwrap();
    let r = c.call("synth_render", json!({"song": song})).await;
    assert_ne!(r["isError"], json!(true), "{}", text_of(&r));
    let out: Value = serde_json::from_str(&text_of(&r)).unwrap();
    assert!(std::path::Path::new(out["path"].as_str().unwrap()).is_file());
    assert!(!out["grid"]["beats_ms"].as_array().unwrap().is_empty());

    let r = c.call("fanout_status", json!({})).await;
    let status: Value = serde_json::from_str(&text_of(&r)).unwrap();
    assert_eq!(status["hub"]["connected"], json!(true));
    assert_eq!(status["hub"]["user"]["name"], "Testerin");
}

#[tokio::test]
async fn human_tokens_and_no_login_get_local_tools_only() {
    let (url, _mock) = mock_hub().await;
    let data = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    for hub in [Some((url.as_str(), "fanout_pat_human")), None] {
        let mut c = Client::spawn(hub, data.path(), cache.path());
        c.initialize().await;
        let names = tool_names(&c.request("tools/list", json!({})).await);
        assert!(names.contains(&"media_probe".to_owned()));
        assert!(!names.iter().any(|n| n.starts_with("post_")), "{names:?}");
        let r = c.call("upload_file", json!({"path": "x.mp4"})).await;
        assert_eq!(r["isError"], json!(true));
        let r = c.call("fanout_status", json!({})).await;
        assert!(text_of(&r).contains("fanout login"));
    }
}

#[tokio::test]
async fn allowed_folders_are_readable() {
    let data = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let mut settings = fanout_connect::Settings::default();
    settings.allow_folder(media.path()).unwrap();
    settings.save_to(&data.path().join("cli.json")).unwrap();
    let song = media.path().join("song.json");
    let s = fanout_synth::presets::instantiate(
        "house",
        &fanout_synth::PresetParams {
            seconds: Some(3.0),
            ..Default::default()
        },
    )
    .unwrap();
    std::fs::write(&song, s.to_json()).unwrap();

    let mut c = Client::spawn(None, data.path(), cache.path());
    c.initialize().await;
    let out = media.path().join("house.wav");
    let r = c
        .call(
            "synth_render",
            json!({"song": song.to_string_lossy(), "output": out.to_string_lossy()}),
        )
        .await;
    assert_ne!(r["isError"], json!(true), "{}", text_of(&r));
    assert!(out.is_file());
    // Existing files are not overwritten.
    let r = c
        .call(
            "synth_render",
            json!({"song": song.to_string_lossy(), "output": out.to_string_lossy()}),
        )
        .await;
    assert_eq!(r["isError"], json!(true));
}
