//! Commands, API tokens, the approval gate for agents, the OAuth server for MCP connectors and `/mcp` itself.
//! Run with `DATABASE_URL=postgres://fanout:fanout@localhost:5432/fanout cargo test -p fanout-hub`.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fanout_hub::config::Config;
use fanout_hub::state::AppState;
use http_body_util::BodyExt;
use object_store::memory::InMemory;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;

const ADMIN_EMAIL: &str = "admin@fanout.test";
const ADMIN_PASSWORD: &str = "admin-passwort-123";
const ORIGIN: &str = "http://localhost:8080";

async fn setup(pool: PgPool) -> (Router, AppState) {
    let mut cfg = Config::for_tests(String::new());
    cfg.bootstrap_admin = Some((ADMIN_EMAIL.into(), ADMIN_PASSWORD.into()));
    let state = AppState::new(pool, cfg, Arc::new(InMemory::new()));
    fanout_hub::auth::bootstrap_admin(&state).await.unwrap();
    (fanout_hub::router(state.clone()), state)
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value, Response<()>) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = resp.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (parts.status, json, Response::from_parts(parts, ()))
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
    let (status, json, _) = send(app, req).await;
    (status, json)
}

async fn login(app: &Router, email: &str, password: &str) -> String {
    let (status, body) = call(app, Method::POST, "/api/auth/login", None, Some(json!({ "email": email, "password": password }))).await;
    assert_eq!(status, StatusCode::OK, "login failed: {body}");
    body["token"].as_str().unwrap().to_owned()
}

async fn create_user(app: &Router, admin: &str, email: &str, role: &str) -> String {
    let (_, roles) = call(app, Method::GET, "/api/admin/roles", Some(admin), None).await;
    let role = roles.as_array().unwrap().iter().find(|r| r["key"] == role).unwrap()["id"].clone();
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

async fn new_token(app: &Router, session: &str, kind: &str, scopes: Option<Value>) -> String {
    let mut body = json!({ "name": format!("{kind} token"), "kind": kind });
    if let Some(s) = scopes {
        body["scopes"] = s;
    }
    let (status, created) = call(app, Method::POST, "/api/me/tokens", Some(session), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    created["token"].as_str().unwrap().to_owned()
}

fn names(catalog: &Value) -> Vec<String> {
    catalog.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_owned()).collect()
}

async fn run(app: &Router, token: &str, name: &str, input: Value) -> (StatusCode, Value) {
    call(app, Method::POST, &format!("/api/commands/{name}"), Some(token), Some(json!({ "input": input, "reason": "Test" }))).await
}

#[sqlx::test(migrations = "./migrations")]
async fn catalog_is_filtered_by_permissions(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let viewer = create_user(&app, &admin, "viewer@fanout.test", "viewer").await;

    let (status, catalog) = call(&app, Method::GET, "/api/commands", Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    let all = names(&catalog);
    for n in ["post.create", "post.delete", "system.status", "proposal.approve", "calendar.list", "analytics.summary"] {
        assert!(all.contains(&n.to_owned()), "admin misses {n}");
    }
    let entry = catalog.as_array().unwrap().iter().find(|c| c["name"] == "post.schedule").unwrap();
    assert_eq!(entry["risk"], "publish");
    assert_eq!(entry["approval"], "always");
    assert_eq!(entry["input_schema"]["type"], "object");
    assert!(entry["input_schema"]["properties"]["id"].is_object());

    let (_, catalog) = call(&app, Method::GET, "/api/commands", Some(&viewer), None).await;
    let seen = names(&catalog);
    assert!(seen.contains(&"post.list".to_owned()) && seen.contains(&"analytics.summary".to_owned()));
    for n in ["post.create", "post.delete", "system.status", "template.create"] {
        assert!(!seen.contains(&n.to_owned()), "viewer sees {n}");
    }
    let (status, _) = run(&app, &viewer, "post.create", json!({ "title": "x" })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = run(&app, &viewer, "nope.nothing", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Agents never see the decisions about proposals.
    let agent = new_token(&app, &admin, "agent", None).await;
    let (_, catalog) = call(&app, Method::GET, "/api/commands", Some(&agent), None).await;
    let seen = names(&catalog);
    assert!(seen.contains(&"proposal.list".to_owned()));
    assert!(!seen.contains(&"proposal.approve".to_owned()));

    // Input is validated against the schema.
    let (status, body) = run(&app, &admin, "post.get", json!({ "id": "kein-uuid" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[sqlx::test(migrations = "./migrations")]
async fn token_scopes_intersect_with_user_grants(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let editor = create_user(&app, &admin, "editor@fanout.test", "editor").await;

    // Never more than the user has.
    let (status, body) = call(&app, Method::POST, "/api/me/tokens", Some(&editor), Some(json!({ "name": "x", "scopes": ["post.publish"] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = call(&app, Method::POST, "/api/me/tokens", Some(&editor), Some(json!({ "name": "x", "scopes": ["gibt.es.nicht"] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let read_only = new_token(&app, &editor, "human", Some(json!(["post.view"]))).await;
    let (status, me) = call(&app, Method::GET, "/api/me", Some(&read_only), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["permissions"], json!(["post.view"]));
    let (status, _) = call(&app, Method::POST, "/api/posts", Some(&read_only), Some(json!({ "title": "x" }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, catalog) = call(&app, Method::GET, "/api/commands", Some(&read_only), None).await;
    assert!(!names(&catalog).contains(&"post.create".to_owned()));

    // A token cannot mint tokens.
    let (status, _) = call(&app, Method::POST, "/api/me/tokens", Some(&read_only), Some(json!({ "name": "y" }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Scopes follow the user's *current* grants: a scope the user loses is gone from the token too.
    let both = new_token(&app, &editor, "human", Some(json!(["post.view", "post.create"]))).await;
    let (status, _) = call(&app, Method::POST, "/api/posts", Some(&both), Some(json!({ "title": "ok" }))).await;
    assert_eq!(status, StatusCode::CREATED);
    sqlx::query("delete from role_permissions where permission = 'post.create' and role_id = (select id from roles where key = 'editor')")
        .execute(&state.db)
        .await
        .unwrap();
    let (status, _) = call(&app, Method::POST, "/api/posts", Some(&both), Some(json!({ "title": "nicht mehr" }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Listing shows metadata (never the token) and last use; revoking ends it.
    let (_, list) = call(&app, Method::GET, "/api/me/tokens", Some(&editor), None).await;
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert!(list[0].get("token").is_none());
    assert!(list.as_array().unwrap().iter().any(|t| !t["last_used_at"].is_null()));
    let id = list[0]["id"].as_str().unwrap();
    let (status, _) = call(&app, Method::DELETE, &format!("/api/me/tokens/{id}"), Some(&editor), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = call(&app, Method::GET, "/api/me/tokens", Some(&editor), None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    // Expired tokens do not work.
    sqlx::query("update api_tokens set expires_at = now() - interval '1 minute'").execute(&state.db).await.unwrap();
    let (status, _) = call(&app, Method::GET, "/api/me", Some(&read_only), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "./migrations")]
async fn agent_actions_become_proposals(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let agent = new_token(&app, &admin, "agent", None).await;

    // Writes outside the commands are closed to agents (the gate cannot be bypassed), reads are fine.
    let (status, _) = call(&app, Method::POST, "/api/posts", Some(&agent), Some(json!({ "title": "direkt" }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, Method::GET, "/api/posts", Some(&agent), None).await;
    assert_eq!(status, StatusCode::OK);

    // A draft is a plain write: done.
    let (status, body) = run(&app, &agent, "post.create", json!({ "title": "Von Claude" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "done");
    let post_id = body["result"]["id"].as_str().unwrap().to_owned();

    // Approving is risky: a proposal, nothing happens yet.
    let (status, body) = run(&app, &agent, "post.approve", json!({ "id": post_id })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["status"], "proposed");
    let proposal = body["proposal"].clone();
    assert_eq!(proposal["status"], "pending");
    assert_eq!(proposal["reason"], "Test");
    assert!(proposal["summary"].as_str().unwrap().contains("Von Claude"));
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{post_id}"), Some(&admin), None).await;
    assert_eq!(post["status"], "draft");

    // The agent sees its proposal but can never decide it.
    let (_, mine) = run(&app, &agent, "proposal.list", json!({ "status": "pending" })).await;
    assert_eq!(mine["result"].as_array().unwrap().len(), 1);
    let pid = proposal["id"].as_str().unwrap();
    let (status, _) = call(&app, Method::POST, &format!("/api/proposals/{pid}/approve"), Some(&agent), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = run(&app, &agent, "proposal.approve", json!({ "id": pid })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A human with the permission approves: the command runs as them.
    let (_, pending) = call(&app, Method::GET, "/api/proposals?status=pending", Some(&admin), None).await;
    assert_eq!(pending.as_array().unwrap().len(), 1);
    let (status, decided) = call(&app, Method::POST, &format!("/api/proposals/{pid}/approve"), Some(&admin), Some(json!({ "note": "passt" }))).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided["status"], "approved");
    assert_eq!(decided["result"]["status"], "approved");
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{post_id}"), Some(&admin), None).await;
    assert_eq!(post["status"], "approved");
    let (status, _) = call(&app, Method::POST, &format!("/api/proposals/{pid}/approve"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Editing an approved post is gated too; rejecting leaves it untouched.
    let (status, body) = run(&app, &agent, "post.update", json!({ "id": post_id, "title": "Neu" })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let pid2 = body["proposal"]["id"].as_str().unwrap().to_owned();
    let (status, decided) = call(&app, Method::POST, &format!("/api/proposals/{pid2}/reject"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(decided["status"], "rejected");
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{post_id}"), Some(&admin), None).await;
    assert_eq!(post["title"], "Von Claude");

    // Deleting is destructive: proposal as well. A human runs it directly.
    let (status, _) = run(&app, &agent, "post.delete", json!({ "id": post_id })).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, body) = run(&app, &admin, "post.duplicate", json!({ "id": post_id })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["title"], "Kopie: Von Claude");
    assert_eq!(body["result"]["status"], "draft");

    // The audit log marks agent actions with the token.
    let (_, log) = call(&app, Method::GET, "/api/admin/audit", Some(&admin), None).await;
    let entries = log.as_array().unwrap();
    // Newest first: the oldest post.create is the agent's, the newest the admin's duplicate.
    let created = entries.iter().rev().find(|e| e["action"] == "post.create").unwrap();
    assert_eq!(created["actor_kind"], "agent");
    assert!(created["token_id"].is_string());
    let approved = entries.iter().find(|e| e["action"] == "post.approve").unwrap();
    assert_eq!(approved["actor_kind"], "session");
    let decision = entries.iter().find(|e| e["action"] == "proposal.approve").unwrap();
    assert_eq!(decision["detail"]["token_id"], created["token_id"]);

    // Expired proposals cannot be approved.
    sqlx::query("update proposals set expires_at = now() - interval '1 minute' where status = 'pending'").execute(&state.db).await.unwrap();
    let (_, all) = call(&app, Method::GET, "/api/proposals?status=expired", Some(&admin), None).await;
    let expired = all[0]["id"].as_str().unwrap();
    let (status, _) = call(&app, Method::POST, &format!("/api/proposals/{expired}/approve"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

fn query_param(location: &str, key: &str) -> Option<String> {
    let url = url::Url::parse(location).unwrap();
    url.query_pairs().find(|(k, _)| k == key).map(|(_, v)| v.into_owned())
}

fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}

async fn post_form(app: &Router, path: &str, body: String, origin: Option<&str>) -> (StatusCode, Value, Response<()>) {
    let mut req = Request::builder().method(Method::POST).uri(path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(o) = origin {
        req = req.header(header::ORIGIN, o);
    }
    send(app, req.body(Body::from(body)).unwrap()).await
}

/// Registers a client and runs the authorization code flow with PKCE; returns the token response.
async fn oauth_tokens(app: &Router) -> (String, Value) {
    let redirect = "https://claude.ai/api/mcp/auth_callback";
    let (status, client) =
        call(app, Method::POST, "/oauth2/register", None, Some(json!({ "client_name": "Claude", "redirect_uris": [redirect] }))).await;
    assert_eq!(status, StatusCode::CREATED, "{client}");
    let client_id = client["client_id"].as_str().unwrap().to_owned();
    let verifier = "a".repeat(20) + "-verifier-with-enough-entropy-0123456789";
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let params = [
        ("response_type", "code"),
        ("client_id", client_id.as_str()),
        ("redirect_uri", redirect),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("state", "xyz"),
        ("scope", "fanout"),
    ];

    // Without a cookie the page first reloads itself (SameSite=Strict), then asks for the login.
    let (status, page) = call(app, Method::GET, &format!("/oauth2/authorize?{}", form(&params)), None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.as_str().unwrap().contains("http-equiv=\"refresh\""));
    let (status, page) = call(app, Method::GET, &format!("/oauth2/authorize?{}&_r=1", form(&params)), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let page = page.as_str().unwrap();
    assert!(page.contains("Claude") && page.contains("type=\"password\""));

    let mut deny: Vec<(&str, &str)> = params.to_vec();
    deny.push(("decision", "deny"));
    let (status, _, resp) = post_form(app, "/oauth2/authorize", form(&deny), Some(ORIGIN)).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(query_param(resp.headers()[header::LOCATION].to_str().unwrap(), "error").as_deref(), Some("access_denied"));

    let mut submit: Vec<(&str, &str)> = params.to_vec();
    submit.extend([("decision", "allow"), ("email", ADMIN_EMAIL), ("password", ADMIN_PASSWORD)]);
    // Cross-site posts are refused (CSRF).
    let (status, _, _) = post_form(app, "/oauth2/authorize", form(&submit), Some("https://evil.example")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // `Origin: null` (no-referrer pages, hardened browsers) falls back to Sec-Fetch-Site.
    let null_origin = |site: &'static str, body: String| {
        Request::builder()
            .method(Method::POST)
            .uri("/oauth2/authorize")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::ORIGIN, "null")
            .header("sec-fetch-site", site)
            .body(Body::from(body))
            .unwrap()
    };
    let (status, _, _) = send(app, null_origin("cross-site", form(&submit))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, resp) = send(app, null_origin("same-origin", form(&deny))).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "same-origin post with Origin: null must pass the CSRF check");
    assert_eq!(query_param(resp.headers()[header::LOCATION].to_str().unwrap(), "error").as_deref(), Some("access_denied"));
    let (status, _, resp) = post_form(app, "/oauth2/authorize", form(&submit), Some(ORIGIN)).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = resp.headers()[header::LOCATION].to_str().unwrap().to_owned();
    assert!(location.starts_with(redirect));
    assert_eq!(query_param(&location, "state").as_deref(), Some("xyz"));
    let code = query_param(&location, "code").unwrap();

    let exchange = |verifier: String| {
        form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect),
            ("client_id", client_id.as_str()),
            ("code_verifier", verifier.as_str()),
        ])
    };
    let (status, err, _) = post_form(app, "/oauth2/token", exchange("b".repeat(50)), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"], "invalid_grant");
    // A failed attempt used the code up; run the consent again for a fresh one.
    let (_, _, resp) = post_form(app, "/oauth2/authorize", form(&submit), Some(ORIGIN)).await;
    let location = resp.headers()[header::LOCATION].to_str().unwrap().to_owned();
    let code = query_param(&location, "code").unwrap();
    let body = form(&[
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect),
        ("client_id", client_id.as_str()),
        ("code_verifier", verifier.as_str()),
    ]);
    let (status, tokens, _) = post_form(app, "/oauth2/token", body.clone(), None).await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    assert_eq!(tokens["token_type"], "Bearer");
    // Codes are single use.
    let (status, _, _) = post_form(app, "/oauth2/token", body, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    (client_id, tokens)
}

#[sqlx::test(migrations = "./migrations")]
async fn oauth_code_flow_with_pkce(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let (_, meta) = call(&app, Method::GET, "/.well-known/oauth-authorization-server", None, None).await;
    assert_eq!(meta["issuer"], ORIGIN);
    assert_eq!(meta["code_challenge_methods_supported"], json!(["S256"]));
    let (_, resource) = call(&app, Method::GET, "/.well-known/oauth-protected-resource/mcp", None, None).await;
    assert_eq!(resource["resource"], format!("{ORIGIN}/mcp"));

    let (status, _) = call(&app, Method::POST, "/oauth2/register", None, Some(json!({ "redirect_uris": ["http://evil.example/cb"] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (client_id, tokens) = oauth_tokens(&app).await;
    let access = tokens["access_token"].as_str().unwrap();
    let (status, me) = call(&app, Method::GET, "/api/me", Some(access), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["email"], ADMIN_EMAIL);
    // OAuth tokens are agent tokens.
    let (status, _) = call(&app, Method::POST, "/api/posts", Some(access), Some(json!({ "title": "x" }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Refresh rotates: new pair, the old refresh token is dead.
    let refresh = tokens["refresh_token"].as_str().unwrap();
    let body = form(&[("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", client_id.as_str())]);
    let (status, renewed, _) = post_form(&app, "/oauth2/token", body.clone(), None).await;
    assert_eq!(status, StatusCode::OK, "{renewed}");
    assert_ne!(renewed["access_token"], tokens["access_token"]);
    let (status, _, _) = post_form(&app, "/oauth2/token", body, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&app, Method::GET, "/api/me", Some(access), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The connection shows up under the user's tokens.
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (_, list) = call(&app, Method::GET, "/api/me/tokens", Some(&admin), None).await;
    assert_eq!(list[0]["oauth_client"], "Claude");
    assert_eq!(list[0]["kind"], "agent");
    // Rotation keeps the token's identity (one row), so the connection's open proposals stay valid.
    assert_eq!(list.as_array().unwrap().len(), 1);
    let renewed_access = renewed["access_token"].as_str().unwrap();
    let (status, _) = call(&app, Method::GET, "/api/me", Some(renewed_access), None).await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn oauth_errors_never_redirect_to_unverified_uris(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let (_, client) = call(
        &app,
        Method::POST,
        "/oauth2/register",
        None,
        Some(json!({ "client_name": "Claude", "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"] })),
    )
    .await;
    let client_id = client["client_id"].as_str().unwrap();
    let challenge = "c".repeat(43);
    let cases = [
        // unknown client
        form(&[("response_type", "code"), ("client_id", "unbekannt"), ("redirect_uri", "https://evil.example/cb"), ("code_challenge", &challenge), ("code_challenge_method", "S256")]),
        // registered client, foreign redirect URI, broken request on top
        form(&[("response_type", "token"), ("client_id", client_id), ("redirect_uri", "https://evil.example/cb"), ("code_challenge_method", "plain")]),
        // no client id at all
        form(&[("response_type", "code"), ("redirect_uri", "https://evil.example/cb")]),
    ];
    for q in cases {
        for (status, _, resp) in [
            send(&app, Request::builder().uri(format!("/oauth2/authorize?{q}&_r=1")).body(Body::empty()).unwrap()).await,
            post_form(&app, "/oauth2/authorize", format!("{q}&decision=allow"), Some(ORIGIN)).await,
        ] {
            assert_eq!(status, StatusCode::BAD_REQUEST, "{q}");
            assert!(resp.headers().get(header::LOCATION).is_none(), "{q}");
        }
    }
    // Only after client and redirect URI are verified do errors go back to the client.
    let q = form(&[("response_type", "token"), ("client_id", client_id), ("redirect_uri", "https://claude.ai/api/mcp/auth_callback")]);
    let (status, _, resp) = send(&app, Request::builder().uri(format!("/oauth2/authorize?{q}&_r=1")).body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = resp.headers()[header::LOCATION].to_str().unwrap();
    assert!(location.starts_with("https://claude.ai/api/mcp/auth_callback?") && location.contains("error=unsupported_response_type"));
    // The consent page names the return host prominently.
    let q = form(&[
        ("response_type", "code"),
        ("client_id", client_id),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ]);
    let (_, page, _) = send(&app, Request::builder().uri(format!("/oauth2/authorize?{q}&_r=1")).body(Body::empty()).unwrap()).await;
    assert!(page.as_str().unwrap().contains("Weiterleitung an <strong>claude.ai</strong>"));
}

async fn user_id(app: &Router, token: &str) -> String {
    let (_, me) = call(app, Method::GET, "/api/me", Some(token), None).await;
    me["id"].as_str().unwrap().to_owned()
}

async fn assign(app: &Router, admin: &str, user: &str, role: &str, channel: Option<&str>) -> String {
    let (_, roles) = call(app, Method::GET, "/api/admin/roles", Some(admin), None).await;
    let role = roles.as_array().unwrap().iter().find(|r| r["key"] == role).unwrap()["id"].clone();
    let (status, body) =
        call(app, Method::POST, "/api/admin/assignments", Some(admin), Some(json!({ "role_id": role, "user_id": user, "channel_id": channel }))).await;
    assert!(status.is_success(), "{body}");
    body["id"].as_str().unwrap().to_owned()
}

async fn insert_channel(state: &AppState, platform: &str) -> String {
    let token = state.crypto.encrypt("access-token").unwrap();
    let (id,): (uuid::Uuid,) = sqlx::query_as(
        "insert into channels (platform, external_id, display_name, access_token, token_expires_at)
         values ($1, $2, $3, $4, now() + interval '30 days') returning id",
    )
    .bind(platform)
    .bind(format!("ext-{}", uuid::Uuid::new_v4()))
    .bind(format!("@{platform}-test"))
    .bind(token)
    .fetch_one(&state.db)
    .await
    .unwrap();
    id.to_string()
}

async fn proposal_count(state: &AppState) -> i64 {
    let (n,): (i64,) = sqlx::query_as("select count(*) from proposals").fetch_one(&state.db).await.unwrap();
    n
}

#[sqlx::test(migrations = "./migrations")]
async fn approval_never_widens_what_the_agent_may_do(pool: PgPool) {
    let (app, state) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (yt, tt) = (insert_channel(&state, "youtube").await, insert_channel(&state, "tiktok").await);
    let post_on = |channel: String| json!({ "title": format!("Geheim {channel}"), "targets": [{ "channel_id": channel, "options": {} }] });
    let (_, on_yt) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(post_on(yt.clone()))).await;
    let (_, on_tt) = call(&app, Method::POST, "/api/posts", Some(&admin), Some(post_on(tt.clone()))).await;
    let (yt_post, tt_post) = (on_yt["id"].as_str().unwrap().to_owned(), on_tt["id"].as_str().unwrap().to_owned());

    // Sees every post, may approve only on YouTube.
    let viewer = create_user(&app, &admin, "scoped@fanout.test", "viewer").await;
    let viewer_id = user_id(&app, &viewer).await;
    let grant = assign(&app, &admin, &viewer_id, "publisher", Some(&yt)).await;
    let agent = new_token(&app, &viewer, "agent", None).await;

    // The agent cannot even propose what it may not do itself.
    let (status, _) = run(&app, &agent, "post.approve", json!({ "id": tt_post })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(proposal_count(&state).await, 0);

    // Someone who cannot see a post gets 404 – and the proposal summary never shows its title.
    let outsider = create_user(&app, &admin, "outsider@fanout.test", "editor").await;
    let outsider_id = user_id(&app, &outsider).await;
    sqlx::query("delete from role_assignments where user_id = $1").bind(uuid::Uuid::parse_str(&outsider_id).unwrap()).execute(&state.db).await.unwrap();
    assign(&app, &admin, &outsider_id, "publisher", Some(&yt)).await;
    let outsider_agent = new_token(&app, &outsider, "agent", None).await;
    let (status, body) = run(&app, &outsider_agent, "post.delete", json!({ "id": tt_post })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!body.to_string().contains("Geheim"));
    assert_eq!(proposal_count(&state).await, 0);

    // A proposal it may make ...
    let (status, body) = run(&app, &agent, "post.approve", json!({ "id": yt_post })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let pid = body["proposal"]["id"].as_str().unwrap().to_owned();
    // ... is shown to people who could approve it on this post, hidden from those who could not.
    let (_, seen) = call(&app, Method::GET, "/api/proposals", Some(&outsider), None).await;
    assert!(seen.as_array().unwrap().iter().any(|p| p["id"] == pid.as_str()));
    let watcher = create_user(&app, &admin, "watcher@fanout.test", "viewer").await;
    let (_, seen) = call(&app, Method::GET, "/api/proposals", Some(&watcher), None).await;
    assert!(seen.as_array().unwrap().is_empty());
    let (status, _) = call(&app, Method::GET, &format!("/api/proposals/{pid}"), Some(&watcher), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // ... and is void once the agent's user lost the right, even though the admin approving it has it.
    call(&app, Method::DELETE, &format!("/api/admin/assignments/{grant}"), Some(&admin), None).await;
    let (status, body) = call(&app, Method::POST, &format!("/api/proposals/{pid}/approve"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{yt_post}"), Some(&admin), None).await;
    assert_eq!(post["status"], "draft");
    let (_, p) = call(&app, Method::GET, &format!("/api/proposals/{pid}"), Some(&admin), None).await;
    assert_eq!(p["status"], "failed");

    // Revoking the agent's token voids its open proposals.
    assign(&app, &admin, &viewer_id, "publisher", Some(&yt)).await;
    let (_, body) = run(&app, &agent, "post.approve", json!({ "id": yt_post })).await;
    let pid = body["proposal"]["id"].as_str().unwrap().to_owned();
    let (_, tokens) = call(&app, Method::GET, "/api/me/tokens", Some(&viewer), None).await;
    let token_id = tokens[0]["id"].as_str().unwrap();
    call(&app, Method::DELETE, &format!("/api/me/tokens/{token_id}"), Some(&viewer), None).await;
    let (status, _) = call(&app, Method::POST, &format!("/api/proposals/{pid}/approve"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Token scopes bind the approved action too: a token without post.approve cannot get it approved.
    let narrow = new_token(&app, &viewer, "agent", Some(json!(["post.view"]))).await;
    let (status, _) = run(&app, &narrow, "post.approve", json!({ "id": yt_post })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // With the right still in place, approval runs – with the rights both share.
    let agent = new_token(&app, &viewer, "agent", None).await;
    let (_, body) = run(&app, &agent, "post.approve", json!({ "id": yt_post })).await;
    let pid = body["proposal"]["id"].as_str().unwrap().to_owned();
    let (status, body) = call(&app, Method::POST, &format!("/api/proposals/{pid}/approve"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, post) = call(&app, Method::GET, &format!("/api/posts/{yt_post}"), Some(&admin), None).await;
    assert_eq!(post["status"], "approved");
}

async fn mcp(app: &Router, token: Option<&str>, body: Value) -> (StatusCode, Value, Response<()>) {
    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header(header::HOST, "localhost:8080")
        .header("mcp-protocol-version", "2025-06-18");
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    send(app, req.body(Body::from(body.to_string())).unwrap()).await
}

#[sqlx::test(migrations = "./migrations")]
async fn mcp_lists_and_calls_tools(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let (status, _, resp) = mcp(&app, None, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let www = resp.headers()[header::WWW_AUTHENTICATE].to_str().unwrap();
    assert!(www.contains("resource_metadata=\"http://localhost:8080/.well-known/oauth-protected-resource/mcp\""), "{www}");
    let (status, _, resp) = mcp(&app, Some("fanout_mcp_falsch"), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(resp.headers()[header::WWW_AUTHENTICATE].to_str().unwrap().contains("invalid_token"));

    let (_, tokens) = oauth_tokens(&app).await;
    let token = tokens["access_token"].as_str().unwrap();

    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }
    });
    let (status, body, _) = mcp(&app, Some(token), init).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["serverInfo"]["name"], "fanout-hub");
    assert!(body["result"]["capabilities"]["tools"].is_object());

    let (status, body, _) = mcp(&app, Some(token), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let tools = body["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"post_create") && names.contains(&"proposal_list") && names.contains(&"calendar_list"));
    assert!(!names.contains(&"proposal_approve"));
    assert!(names.iter().all(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')));
    let delete = tools.iter().find(|t| t["name"] == "post_delete").unwrap();
    assert_eq!(delete["annotations"]["destructiveHint"], true);
    assert!(delete["inputSchema"]["properties"]["approval_note"].is_object());

    let call_tool = |id: i64, name: &str, args: Value| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } });
    let (status, body, _) = mcp(&app, Some(token), call_tool(3, "post_create", json!({ "title": "Per MCP" }))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_ne!(body["result"]["isError"], true, "{body}");
    let created: Value = serde_json::from_str(body["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(created["title"], "Per MCP");
    let id = created["id"].as_str().unwrap();

    let (_, body, _) = mcp(&app, Some(token), call_tool(4, "post_delete", json!({ "id": id, "approval_note": "Doppelt angelegt" }))).await;
    let text = body["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Freigabe"), "{text}");
    let proposal: Value = serde_json::from_str(body["result"]["content"][1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(proposal["reason"], "Doppelt angelegt");
    assert_eq!(proposal["command"], "post.delete");

    let (_, body, _) = mcp(&app, Some(token), call_tool(5, "proposal_list", json!({ "status": "pending" }))).await;
    let pending: Value = serde_json::from_str(body["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(pending.as_array().unwrap().len(), 1);

    // Errors are tool results the model can read.
    let (_, body, _) = mcp(&app, Some(token), call_tool(6, "post_get", json!({ "id": "00000000-0000-0000-0000-000000000000" }))).await;
    assert_eq!(body["result"]["isError"], true);
    assert_eq!(body["result"]["content"][0]["text"], "Nicht gefunden");
}

#[sqlx::test(migrations = "./migrations")]
async fn proposal_summaries_name_what_they_act_on(pool: PgPool) {
    let (app, _) = setup(pool).await;
    let admin = login(&app, ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let agent = new_token(&app, &admin, "agent", None).await;

    // Deleting an idea names the idea instead of dumping the JSON input.
    let (status, idea) = run(&app, &agent, "idea.create", json!({ "title": "Vorher/Nachher" })).await;
    assert_eq!(status, StatusCode::OK, "{idea}");
    let idea_id = idea["result"]["id"].as_str().unwrap();
    let (status, body) = run(&app, &agent, "idea.delete", json!({ "id": idea_id })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["proposal"]["summary"], "Idee löschen – „Vorher/Nachher“");

    // Planned times are Berlin wall-clock time, not the raw input.
    let (_, post) = run(&app, &agent, "post.create", json!({ "title": "Herbst-Teaser" })).await;
    let post_id = post["result"]["id"].as_str().unwrap();
    let (status, body) = run(&app, &agent, "post.schedule", json!({ "id": post_id, "scheduled_at": "2026-12-01T17:00:00Z" })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["proposal"]["summary"], "Post planen – „Herbst-Teaser“ (01.12.2026, 18:00 Uhr)");
}
