//! MCP server at `/mcp` (streamable HTTP, stateless): one tool per command the caller may use, generated from the
//! command catalog. Authentication is a bearer token only (OAuth access token, agent or personal token) – never the
//! session cookie. Every call counts as an agent call, so risky commands become proposals.

pub mod oauth;

use std::sync::Arc;

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};

use crate::auth::{CurrentUser, authenticate_token, bearer_token};
use crate::commands::{self, Command, Outcome, Risk};
use crate::state::AppState;

/// Extra tool argument for commands that may need approval: the agent's reason, shown to the approver.
const NOTE_ARG: &str = "approval_note";

const INSTRUCTIONS: &str = "Fanout plant und veröffentlicht Videos auf YouTube, TikTok und Instagram. Lies zuerst channel_list \
und post_list. Veröffentlichen, Freigeben, Planen und Löschen führst du nicht selbst aus: Solche Aufrufe legen einen Vorschlag an, \
den ein Mensch in Fanout freigibt (Status mit proposal_list / proposal_get). Gib dafür in approval_note kurz an, warum. \
Dateien lädst du nicht über Werkzeuge hoch, siehe media_upload_info.";

/// MCP tool names allow no dots for many clients (`post.create` → `post_create`).
pub fn tool_name(command: &str) -> String {
    command.replace('.', "_")
}

fn tool(cmd: &Command) -> Tool {
    let mut schema: JsonObject = cmd.input_schema.as_object().cloned().unwrap_or_default();
    let mut description = format!("{}: {}", cmd.title, cmd.description);
    if cmd.approval() != "never" {
        if let Some(Value::Object(props)) = schema.get_mut("properties") {
            props.insert(
                NOTE_ARG.into(),
                json!({ "type": "string", "description": "Kurze Begründung für den Menschen, der den Vorschlag freigibt." }),
            );
        }
        description.push_str(if cmd.approval() == "always" {
            " Braucht die Freigabe durch einen Menschen: Der Aufruf legt einen Vorschlag an."
        } else {
            " Bei schon freigegebenen oder geplanten Posts braucht das die Freigabe durch einen Menschen (Vorschlag)."
        });
    }
    let annotations = ToolAnnotations::with_title(cmd.title)
        .read_only(cmd.risk == Risk::Read)
        .destructive(cmd.risk == Risk::Destructive)
        .open_world(matches!(cmd.risk, Risk::Publish));
    Tool::new(tool_name(cmd.name), description, Arc::new(schema)).with_title(cmd.title).with_annotations(annotations)
}

fn user_of(ctx: &RequestContext<RoleServer>) -> Result<CurrentUser, ErrorData> {
    ctx.extensions
        .get::<axum::http::request::Parts>()
        .and_then(|p| p.extensions.get::<CurrentUser>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("missing user", None))
}

fn text_json(value: &Value) -> ContentBlock {
    ContentBlock::text(serde_json::to_string_pretty(value).unwrap_or_default())
}

#[derive(Clone)]
pub struct FanoutMcp {
    state: AppState,
}

impl ServerHandler for FanoutMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("fanout-hub", env!("CARGO_PKG_VERSION")).with_title("Fanout"))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(&self, _request: Option<PaginatedRequestParams>, ctx: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        let user = user_of(&ctx)?;
        Ok(ListToolsResult::with_all_items(commands::catalog_for(&user).map(tool).collect()))
    }

    async fn call_tool(&self, request: CallToolRequestParams, ctx: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        let user = user_of(&ctx)?;
        let Some(cmd) = commands::catalog_for(&user).find(|c| tool_name(c.name) == request.name) else {
            return Ok(CallToolResult::error(vec![ContentBlock::text("Unbekanntes oder nicht erlaubtes Werkzeug")]).into());
        };
        let mut args = request.arguments.unwrap_or_default();
        let reason = args.remove(NOTE_ARG).and_then(|v| v.as_str().map(str::to_owned));
        let result = match commands::run(&self.state, user, cmd.name, Value::Object(args), reason).await {
            Ok(Outcome::Done(value)) => CallToolResult::success(vec![text_json(&value)]),
            Ok(Outcome::Proposed(p)) => CallToolResult::success(vec![
                ContentBlock::text(format!(
                    "Nicht ausgeführt – braucht eine Freigabe. Vorschlag {} („{}“) wartet auf einen Menschen in Fanout; \
                     den Stand liefert proposal_get.",
                    p.id, p.summary
                )),
                text_json(&serde_json::to_value(&p).unwrap_or_default()),
            ]),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e.to_string())]),
        };
        Ok(result.into())
    }
}

/// The streamable HTTP service mounted at `/mcp`.
pub fn service(state: AppState) -> StreamableHttpService<FanoutMcp, NeverSessionManager> {
    // Host/Origin checks guard local servers against DNS rebinding; this endpoint only accepts bearer tokens,
    // which a foreign web page cannot attach, and runs behind the operator's reverse proxy.
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .disable_allowed_hosts()
        .disable_allowed_origins()
        .with_max_request_body_bytes(4 * 1024 * 1024);
    StreamableHttpService::new(move || Ok(FanoutMcp { state: state.clone() }), Arc::new(NeverSessionManager::default()), config)
}

/// `401` with the `WWW-Authenticate` header that sends MCP clients to the OAuth metadata.
pub fn unauthorized(state: &AppState, invalid_token: bool) -> Response {
    let metadata = format!("{}/.well-known/oauth-protected-resource/mcp", oauth::issuer(state));
    let mut value = format!("Bearer resource_metadata=\"{metadata}\"");
    if invalid_token {
        value.push_str(", error=\"invalid_token\"");
    }
    let mut response =
        (StatusCode::UNAUTHORIZED, Json(json!({ "error": { "code": "unauthenticated", "message": "Nicht angemeldet" } }))).into_response();
    if let Ok(v) = HeaderValue::from_str(&value) {
        response.headers_mut().insert(header::WWW_AUTHENTICATE, v);
    }
    response
}

/// Middleware for `/mcp`: bearer token → `CurrentUser` (as agent) in the request extensions.
pub async fn auth(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let Some(token) = bearer_token(req.headers()) else { return unauthorized(&state, false) };
    match authenticate_token(&state, &token).await {
        Ok(user) => {
            req.extensions_mut().insert(user.as_agent());
            next.run(req).await
        }
        Err(_) => unauthorized(&state, true),
    }
}
