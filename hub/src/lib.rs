//! Fanout Hub: users and RBAC, platform connections, posts, scheduling, assets and analytics.

// sqlx row tuples (`query_as::<_, (Uuid, String, …)>`) are the house style for small queries.
#![allow(clippy::type_complexity)]

pub mod api;
pub mod audit;
pub mod auth;
pub mod berlin;
pub mod commands;
pub mod config;
pub mod crypto;
pub mod engage;
pub mod error;
pub mod holidays;
pub mod legal;
pub mod mcp;
pub mod notify;
pub mod platforms;
pub mod rbac;
pub mod scheduler;
pub mod state;
pub mod storage;
pub mod tokens;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::extract::Request;
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, patch, post, put};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::api::{abtests, admin as a, analytics, assets, channels, community, compare, media, posts, system, templates, trends, uploads as up};
use crate::commands::proposals;
use crate::error::AppError;
use crate::mcp::oauth;
use crate::state::AppState;

async fn health() -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({ "status": "ok" }))
}

async fn api_not_found() -> AppError {
    AppError::NotFound
}

async fn security_headers(mut response: Response) -> Response {
    let h = response.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    h.entry(header::X_CONTENT_TYPE_OPTIONS).or_insert(HeaderValue::from_static("nosniff"));
    response
}

/// Caching for the mobile PWA: hashed build assets forever, everything else (index.html, the service worker,
/// the manifest) revalidated on every load so updates arrive.
/// `/m` itself redirects to `/m/`, the scope of the PWA (service worker, manifest).
async fn mobile_cache(request: Request, next: Next) -> Response {
    let original = request.extensions().get::<axum::extract::OriginalUri>().map(|u| u.path().to_owned());
    if original.as_deref() == Some("/m") {
        let query = request.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
        return Redirect::permanent(&format!("/m/{query}")).into_response();
    }
    let immutable = request.uri().path().starts_with("/assets/");
    let mut response = next.run(request).await;
    let value = if immutable && response.status().is_success() { "public, max-age=31536000, immutable" } else { "no-cache" };
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
    response
}

pub fn router(state: AppState) -> Router {
    let uploads = Router::new()
        .route("/media", post(media::upload))
        .route("/assets", get(assets::list).post(assets::upload))
        // chunked, resumable upload sessions (parts ≤ 16 MiB each, checked by the handler)
        .route("/uploads", post(up::create))
        .route("/uploads/{id}", get(up::get).delete(up::abort))
        .route("/uploads/{id}/parts/{number}", put(up::put_part))
        .route("/uploads/{id}/complete", post(up::complete))
        .layer(DefaultBodyLimit::disable());

    let api = Router::new()
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/me", get(auth::me))
        .route("/me/tokens", get(tokens::list).post(tokens::create))
        .route("/me/tokens/{id}", delete(tokens::revoke))
        // commands & proposals (agents, CLI, command palette)
        .route("/commands", get(commands::list))
        .route("/commands/{name}", post(commands::call))
        .route("/proposals", get(proposals::list))
        .route("/proposals/{id}", get(proposals::get))
        .route("/proposals/{id}/approve", post(proposals::approve))
        .route("/proposals/{id}/reject", post(proposals::reject))
        // admin
        .route("/admin/users", get(a::list_users).post(a::create_user))
        .route("/admin/users/{id}", patch(a::update_user))
        .route("/admin/users/{id}/groups", put(a::set_user_groups))
        .route("/admin/groups", get(a::list_groups).post(a::create_group))
        .route("/admin/groups/{id}", patch(a::update_group).delete(a::delete_group))
        .route("/admin/groups/{id}/members", put(a::set_group_members))
        .route("/admin/assignments", post(a::create_assignment))
        .route("/admin/assignments/{id}", delete(a::delete_assignment))
        .route("/admin/permissions", get(a::list_permissions))
        .route("/admin/roles", get(a::list_roles).post(a::create_role))
        .route("/admin/roles/{id}", patch(a::update_role).delete(a::delete_role))
        .route("/admin/platforms", get(channels::list_platforms))
        .route("/admin/platforms/{platform}", put(channels::save_platform_app).delete(channels::delete_platform_app))
        .route("/admin/channels", get(channels::admin_channels))
        .route("/admin/channels/{id}", delete(channels::disconnect))
        .route("/admin/oauth/{platform}/start", post(channels::oauth_start))
        .route("/admin/system", get(system::system))
        .route("/admin/jobs", get(system::jobs))
        .route("/admin/jobs/{id}/retry", post(system::retry_job))
        .route("/admin/audit", get(system::audit_log))
        // studio
        .route("/channels", get(channels::studio_channels))
        .route("/channels/{id}/tiktok/creator-info", get(channels::tiktok_creator_info))
        .route("/channels/{id}/youtube/playlists", get(channels::youtube_playlists))
        .route("/media/{id}/content", get(media::content))
        .route("/media/{id}/stream", get(media::stream))
        .route("/posts", get(posts::list).post(posts::create))
        .route("/posts/campaigns", get(posts::campaigns))
        .route("/posts/{id}", get(posts::get).patch(posts::update).delete(posts::delete))
        .route("/posts/{id}/submit", post(posts::submit))
        .route("/posts/{id}/approve", post(posts::approve))
        .route("/posts/{id}/reject", post(posts::reject))
        .route("/posts/{id}/schedule", post(posts::schedule))
        .route("/posts/{id}/unschedule", post(posts::unschedule))
        .route("/posts/{id}/targets/{target_id}/visibility", post(posts::visibility))
        .route("/posts/{id}/targets/{target_id}/retry", post(posts::retry))
        .route("/templates", get(templates::list).post(templates::create))
        .route("/templates/{id}", patch(templates::update).delete(templates::delete))
        .route("/assets/folders", get(assets::list_folders).post(assets::create_folder))
        .route("/assets/folders/{id}", patch(assets::update_folder).delete(assets::delete_folder))
        .route("/assets/usage", get(assets::usage))
        .route("/assets/{id}", patch(assets::update).delete(assets::delete))
        .route("/assets/{id}/content", get(assets::content))
        .route("/analytics/overview", get(analytics::overview))
        .route("/analytics/export", get(analytics::export))
        .route("/analytics/posts/{id}", get(analytics::post))
        .route("/analytics/posts/{id}/youtube", get(analytics::youtube))
        // platforms & community (H3)
        .route("/analytics/posts/{id}/compare", get(compare::compare))
        .route("/analytics/targets/{id}/retention", get(compare::retention))
        .route("/posts/{id}/targets/{target_id}/thumbnail", post(abtests::set_thumbnail))
        .route("/manual-tasks", get(community::list_tasks))
        .route("/manual-tasks/{id}/done", post(community::task_done))
        .route("/manual-tasks/{id}/dismiss", post(community::task_dismiss))
        .route("/comments", get(community::list_comments))
        .route("/comments/sync", post(community::sync))
        .route("/comments/sentiment", post(community::sentiment))
        .route("/comments/{id}", delete(community::delete))
        .route("/comments/{id}/reply", post(community::reply))
        .route("/comments/{id}/hide", post(community::hide))
        .route("/comments/{id}/done", post(community::done))
        .route("/ab-tests", get(abtests::list).post(abtests::create))
        .route("/ab-tests/{id}", get(abtests::get))
        .route("/ab-tests/{id}/cancel", post(abtests::cancel))
        .route("/trends", get(trends::list))
        .route("/trends/sync", post(trends::sync))
        .route("/trends/watchlists", get(trends::list_watchlists).post(trends::create_watchlist))
        .route("/trends/watchlists/{id}", patch(trends::update_watchlist).delete(trends::delete_watchlist))
        .route("/ideas", get(trends::list_ideas).post(trends::create_idea))
        .route("/ideas/{id}", patch(trends::update_idea).delete(trends::delete_idea))
        .merge(uploads)
        .merge(api::collab::routes())
        .fallback(api_not_found);

    let mut app = Router::new()
        .route("/health", get(health))
        .route("/terms", get(legal::terms))
        .route("/privacy", get(legal::privacy))
        .route("/oauth/{platform}/callback", get(channels::oauth_callback))
        .route("/public/media/{id}", get(media::public))
        // OAuth 2.1 for MCP connectors (platform logins use /oauth/{platform}/callback)
        .route("/.well-known/oauth-protected-resource", get(oauth::protected_resource))
        .route("/.well-known/oauth-protected-resource/mcp", get(oauth::protected_resource))
        .route("/.well-known/oauth-authorization-server", get(oauth::authorization_server))
        .route("/oauth2/register", post(oauth::register))
        .route("/oauth2/authorize", get(oauth::authorize_page).post(oauth::authorize_submit))
        .route("/oauth2/token", post(oauth::token))
        .merge(
            Router::new()
                .route_service("/mcp", mcp::service(state.clone()))
                .route_layer(axum::middleware::from_fn_with_state(state.clone(), mcp::auth)),
        )
        .nest("/api", api);

    if let Some(dir) = state.cfg.mobile_dir.clone() {
        let index = ServeFile::new(dir.join("index.html"));
        let mobile = Router::new()
            .fallback_service(ServeDir::new(dir).fallback(index))
            .layer(axum::middleware::from_fn(mobile_cache));
        app = app.nest_service("/m", mobile);
    }

    if let Some(dir) = state.cfg.admin_dir.clone() {
        let index = ServeFile::new(dir.join("index.html"));
        app = app.fallback_service(ServeDir::new(dir).fallback(index));
    }

    app.layer(axum::middleware::map_response(security_headers))
        .layer(axum::middleware::from_fn(audit::actor_scope))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
