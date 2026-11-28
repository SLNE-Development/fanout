//! The `fanout` binary against a mock Hub: catalog, `run`, shortcuts and the proposal answer.

use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::CommandFactory;
use serde_json::{Value, json};

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

async fn mock_hub() -> (String, Calls) {
    let calls: Calls = Arc::default();
    let app = Router::new()
        .route(
            "/api/commands",
            get(|| async {
                Json(json!([
                    {"name": "post.list", "title": "Posts auflisten", "description": "", "risk": "read", "approval": "never", "input_schema": {}},
                    {"name": "post.schedule", "title": "Post planen", "description": "", "risk": "publish", "approval": "always", "input_schema": {}},
                    {"name": "calendar.list", "title": "Kalender", "description": "", "risk": "read", "approval": "never", "input_schema": {}}
                ]))
            }),
        )
        .route(
            "/api/commands/{name}",
            post(|State(c): State<Calls>, Path(name): Path<String>, Json(body): Json<Value>| async move {
                c.lock().unwrap().push((name.clone(), body));
                if name == "post.schedule" {
                    return (StatusCode::ACCEPTED, Json(json!({"status": "proposed", "proposal": {"id": "p-9", "summary": "Post planen – „Herbst“"}})));
                }
                (StatusCode::OK, Json(json!({"status": "done", "result": [{"id": "1", "title": "Herbst-Teaser", "status": "draft", "scheduled_at": null}]})))
            }),
        )
        .with_state(calls.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://127.0.0.1:{port}"), calls)
}

async fn fanout(url: &str, args: &[&str]) -> (bool, String, String) {
    let data = tempfile::tempdir().unwrap();
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_fanout"))
        .args(args)
        .env("FANOUT_HUB_URL", url)
        .env("FANOUT_TOKEN", "fanout_agt_test")
        .env("FANOUT_NO_KEYRING", "1")
        .env("FANOUT_DATA_DIR", data.path())
        .env("FANOUT_CACHE_DIR", data.path())
        .output()
        .await
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn clap_definition_is_consistent() {
    fanout_cli::cli::Cli::command().debug_assert();
}

#[tokio::test]
async fn commands_run_and_shortcuts() {
    let (url, calls) = mock_hub().await;

    let (ok, out, _) = fanout(&url, &["commands"]).await;
    assert!(ok);
    assert!(out.contains("post.schedule") && out.contains("FREIGABE"));

    let (ok, out, _) = fanout(
        &url,
        &["run", "post_list", "--arg", "status=draft", "--raw"],
    )
    .await;
    assert!(ok, "{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v[0]["title"], "Herbst-Teaser");

    let (ok, out, _) = fanout(&url, &["post", "list"]).await;
    assert!(ok);
    assert!(out.lines().next().unwrap().starts_with("ID") && out.contains("Herbst-Teaser"));

    let (ok, out, _) = fanout(
        &url,
        &[
            "post",
            "schedule",
            "abc",
            "--at",
            "2026-12-01T17:00:00Z",
            "--reason",
            "Plan",
        ],
    )
    .await;
    assert!(ok);
    assert!(out.contains("Vorschlag angelegt") && out.contains("p-9"));

    let (ok, _, _) = fanout(&url, &["calendar", "--next-week"]).await;
    assert!(ok);

    let (ok, _, err) = fanout(&url, &["run", "nope"]).await;
    assert!(!ok && err.contains("Unbekannter Befehl"));

    let calls = calls.lock().unwrap();
    let list = calls
        .iter()
        .find(|(n, b)| n == "post.list" && b["input"]["status"] == "draft");
    assert!(list.is_some());
    let (_, sched) = calls.iter().find(|(n, _)| n == "post.schedule").unwrap();
    assert_eq!(
        sched["input"],
        json!({"id": "abc", "scheduled_at": "2026-12-01T17:00:00Z"})
    );
    assert_eq!(sched["reason"], "Plan");
    let (_, cal) = calls.iter().find(|(n, _)| n == "calendar.list").unwrap();
    assert!(cal["input"]["from"].as_str().unwrap().ends_with('Z'));
}

#[tokio::test]
async fn local_tools_work_without_a_hub() {
    let (ok, out, _) = fanout("http://127.0.0.1:9", &["synth", "presets"]).await;
    assert!(ok);
    assert!(out.contains("techno_driving"));
    let (ok, _, err) = fanout("http://127.0.0.1:9", &["whoami"]).await;
    assert!(!ok && err.contains("Fehler"));
}

/// The project example in the Claude skill must stay valid for the real model.
#[test]
fn skill_project_example_is_valid() {
    let doc = include_str!("../../../skills/fanout/references/project-format.md");
    let start = doc.find("```json").expect("json block") + "```json".len();
    let end = start + doc[start..].find("```").unwrap();
    let mut project = fanout_media::Project::from_json(&doc[start..end]).expect("example parses");
    project.derive();
    project.validate().expect("example validates");
    assert_eq!(project.video.len(), 2);
}
