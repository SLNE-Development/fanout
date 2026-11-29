//! Command registry: every action the Hub offers to agents, the CLI and the Studio command palette, with German
//! title and description, JSON schemas, required permission and risk level. Executors call the existing handler
//! code directly (no HTTP round trip), so permission checks and validation stay in one place.
//!
//! Agents (agent tokens, every `/mcp` call) do not run `publish` and `destructive` commands – or writes that change
//! an already approved or scheduled post – directly: those become a proposal a human approves (`proposals.rs`).

mod defs;
mod extra;
pub mod proposals;

use std::future::Future;
use std::pin::Pin;
use std::sync::LazyLock;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::audit;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub use proposals::Proposal;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    Read,
    Write,
    Publish,
    Destructive,
}

/// When an agent's call needs a human's approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    /// `publish` and `destructive` always, everything else never.
    ByRisk,
    /// Like `ByRisk`, plus when the post (`id` in the input) is already approved, scheduled or published.
    PostReleased,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionMode {
    /// One of the permissions is enough.
    Any,
    /// Every permission is needed.
    All,
}

type BoxFuture = Pin<Box<dyn Future<Output = AppResult<Value>> + Send>>;
type Exec = Box<dyn Fn(AppState, CurrentUser, Value) -> BoxFuture + Send + Sync>;
type Validate = Box<dyn Fn(&Value) -> AppResult<()> + Send + Sync>;
pub(crate) type CheckFuture = Pin<Box<dyn Future<Output = AppResult<()>> + Send>>;
/// Resource-level authorization without side effects (the post is visible, the permission holds on all its
/// channels …). Every command that can become a proposal has one: it runs for the agent when the proposal is made
/// and again when it is approved.
type Authorize = Box<dyn Fn(AppState, CurrentUser, Value) -> CheckFuture + Send + Sync>;

pub struct Command {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub permissions: &'static [&'static str],
    pub permission_mode: PermissionMode,
    /// The permission may be held for single channels only (the executor narrows to those channels).
    pub channel_scoped: bool,
    pub risk: Risk,
    /// Never available to agents (deciding about proposals).
    pub human_only: bool,
    gate: Gate,
    pub input_schema: Value,
    pub output_schema: Value,
    validate: Validate,
    authorize: Option<Authorize>,
    exec: Exec,
}

/// JSON schema of `T` with every subschema inlined (MCP clients handle that best).
pub fn schema_of<T: JsonSchema>() -> Value {
    let generator = schemars::generate::SchemaSettings::draft2020_12().with(|s| s.inline_subschemas = true).into_generator();
    let mut schema = serde_json::to_value(generator.into_root_schema_for::<T>()).unwrap_or_else(|_| json!({}));
    if let Some(obj) = schema.as_object_mut() {
        obj.remove("$schema");
    }
    schema
}

fn bad_input(e: serde_json::Error) -> AppError {
    AppError::Validation(format!("Ungültige Eingabe: {}", describe_input_error(&e.to_string())))
}

/// German wording for the serde errors agents and CLI users see most often; anything else stays as it is.
fn describe_input_error(e: &str) -> String {
    let quoted = |s: &str| s.split('`').nth(1).map(str::to_owned);
    if let Some(field) = e.strip_prefix("missing field ").and_then(quoted) {
        return format!("Pflichtfeld „{field}“ fehlt");
    }
    if let Some(field) = e.strip_prefix("unknown field ").and_then(quoted) {
        let expected = e.split_once("expected one of ").map(|(_, rest)| format!(" (erlaubt: {})", rest.replace('`', ""))).unwrap_or_default();
        return format!("Unbekanntes Feld „{field}“{expected}");
    }
    if e.starts_with("UUID parsing failed") || e.contains("invalid length: expected length 32") {
        return "Keine gültige ID – erwartet wird eine UUID wie 01a2…-…".to_owned();
    }
    if let Some(rest) = e.strip_prefix("invalid type: ") {
        return format!("Falscher Typ ({rest})");
    }
    if let Some(rest) = e.strip_prefix("unknown variant ") {
        return format!("Unbekannter Wert {}", rest.replace("expected one of", "erlaubt:").replace("expected", "erlaubt:"));
    }
    e.to_owned()
}

/// Parses a command input (missing = empty object).
fn parse<I: DeserializeOwned>(input: &Value) -> AppResult<I> {
    let input = if input.is_null() { json!({}) } else { input.clone() };
    serde_json::from_value(input).map_err(bad_input)
}

struct Builder {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    permissions: &'static [&'static str],
    permission_mode: PermissionMode,
    channel_scoped: bool,
    risk: Risk,
    human_only: bool,
    gate: Gate,
    output_schema: Value,
    authorize: Option<Authorize>,
}

fn command(name: &'static str, title: &'static str, description: &'static str) -> Builder {
    Builder {
        name,
        title,
        description,
        permissions: &[],
        permission_mode: PermissionMode::Any,
        channel_scoped: false,
        risk: Risk::Read,
        human_only: false,
        gate: Gate::ByRisk,
        output_schema: json!({}),
        authorize: None,
    }
}

impl Builder {
    fn perm(mut self, permissions: &'static [&'static str]) -> Self {
        self.permissions = permissions;
        self
    }
    fn all(mut self) -> Self {
        self.permission_mode = PermissionMode::All;
        self
    }
    fn scoped(mut self) -> Self {
        self.channel_scoped = true;
        self
    }
    fn risk(mut self, risk: Risk) -> Self {
        self.risk = risk;
        self
    }
    fn human_only(mut self) -> Self {
        self.human_only = true;
        self
    }
    fn gate_released_post(mut self) -> Self {
        self.gate = Gate::PostReleased;
        self
    }
    fn output<O: JsonSchema>(mut self) -> Self {
        self.output_schema = schema_of::<O>();
        self
    }
    fn authorize(mut self, f: impl Fn(AppState, CurrentUser, Value) -> CheckFuture + Send + Sync + 'static) -> Self {
        self.authorize = Some(Box::new(f));
        self
    }

    fn run<I, F, Fut>(self, f: F) -> Command
    where
        I: DeserializeOwned + JsonSchema + Send + 'static,
        F: Fn(AppState, CurrentUser, I) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = AppResult<Value>> + Send + 'static,
    {
        let f = std::sync::Arc::new(f);
        Command {
            name: self.name,
            title: self.title,
            description: self.description,
            permissions: self.permissions,
            permission_mode: self.permission_mode,
            channel_scoped: self.channel_scoped,
            risk: self.risk,
            human_only: self.human_only,
            gate: self.gate,
            input_schema: schema_of::<I>(),
            output_schema: self.output_schema,
            validate: Box::new(|v| parse::<I>(v).map(|_| ())),
            authorize: self.authorize,
            exec: Box::new(move |state, user, value| {
                let f = f.clone();
                Box::pin(async move {
                    let input = parse::<I>(&value)?;
                    f(state, user, input).await
                })
            }),
        }
    }
}

impl Command {
    /// Whether the caller may use the command at all (catalog filter; executors check the details).
    pub fn allowed(&self, user: &CurrentUser) -> bool {
        if self.human_only && user.is_agent() {
            return false;
        }
        let holds = |p: &&str| if self.channel_scoped { user.grants.has_anywhere(p) } else { user.grants.has(p) };
        match self.permission_mode {
            _ if self.permissions.is_empty() => true,
            PermissionMode::Any => self.permissions.iter().any(holds),
            PermissionMode::All => self.permissions.iter().all(holds),
        }
    }

    /// `never`, `always` (for agents) or `if_post_released` (for agents, when the post is approved or later).
    pub fn approval(&self) -> &'static str {
        match (self.risk, self.gate) {
            (Risk::Publish | Risk::Destructive, _) => "always",
            (_, Gate::PostReleased) => "if_post_released",
            _ => "never",
        }
    }

    async fn needs_approval(&self, state: &AppState, input: &Value) -> AppResult<bool> {
        match self.approval() {
            "always" => Ok(true),
            "if_post_released" => {
                let Some(id) = input.get("id").and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok()) else { return Ok(false) };
                let status: Option<(String,)> = sqlx::query_as("select status from posts where id = $1").bind(id).fetch_optional(&state.db).await?;
                Ok(status.is_some_and(|(s,)| !["draft", "in_review"].contains(&s.as_str())))
            }
            _ => Ok(false),
        }
    }

    /// Whether `user` could run this command on this input right now (no side effects). Commands that can become a
    /// proposal must have a resource-level check; without one they are refused rather than proposed blindly.
    pub(crate) async fn check(&self, state: &AppState, user: &CurrentUser, input: &Value) -> AppResult<()> {
        if !self.allowed(user) {
            return Err(AppError::Forbidden);
        }
        match &self.authorize {
            Some(f) => f(state.clone(), user.clone(), input.clone()).await,
            None if self.approval() == "never" => Ok(()),
            None => Err(AppError::internal(format!("command {} has no authorization check", self.name))),
        }
    }

    #[cfg(test)]
    pub(crate) fn has_check(&self) -> bool {
        self.authorize.is_some()
    }

    /// Catalog entry as JSON.
    pub fn describe(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "risk": self.risk,
            "permissions": self.permissions,
            "permission_mode": self.permission_mode,
            "channel_scoped": self.channel_scoped,
            "approval": self.approval(),
            "human_only": self.human_only,
            "input_schema": self.input_schema,
            "output_schema": self.output_schema,
        })
    }
}

static REGISTRY: LazyLock<Vec<Command>> = LazyLock::new(|| {
    let mut all = defs::all();
    all.extend(extra::all());
    all
});

pub fn all() -> &'static [Command] {
    &REGISTRY
}

pub fn find(name: &str) -> Option<&'static Command> {
    REGISTRY.iter().find(|c| c.name == name)
}

/// Commands the caller may use.
pub fn catalog_for(user: &CurrentUser) -> impl Iterator<Item = &'static Command> {
    REGISTRY.iter().filter(move |c| c.allowed(user))
}

pub enum Outcome {
    Done(Value),
    Proposed(Box<Proposal>),
}

/// Runs a command for the caller – or, for an agent and a risky command, stores a proposal instead.
pub async fn run(state: &AppState, user: CurrentUser, name: &str, input: Value, reason: Option<String>) -> AppResult<Outcome> {
    let cmd = find(name).ok_or(AppError::NotFound)?;
    if !cmd.allowed(&user) {
        return Err(AppError::Forbidden);
    }
    let input = if input.is_null() { json!({}) } else { input };
    (cmd.validate)(&input)?;
    if user.is_agent() && cmd.needs_approval(state, &input).await? {
        // The agent must be allowed to do this itself – the gate is the only thing between it and the action.
        cmd.check(state, &user, &input).await?;
        return Ok(Outcome::Proposed(Box::new(proposals::create(state, &user, cmd, input, reason).await?)));
    }
    Ok(Outcome::Done(execute(state, user, cmd, input).await?))
}

/// Executes without the approval gate (used directly and when a human approves a proposal).
async fn execute(state: &AppState, user: CurrentUser, cmd: &Command, input: Value) -> AppResult<Value> {
    let actor = user.actor;
    audit::with_actor(actor, (cmd.exec)(state.clone(), user, input)).await
}

// ---------- HTTP ----------

pub async fn list(user: CurrentUser) -> Json<Vec<Value>> {
    Json(catalog_for(&user).map(Command::describe).collect())
}

#[derive(Deserialize, Default)]
pub struct RunInput {
    #[serde(default)]
    input: Value,
    reason: Option<String>,
}

pub async fn call(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(name): Path<String>,
    body: Option<Json<RunInput>>,
) -> AppResult<Response> {
    let RunInput { input, reason } = body.map(|b| b.0).unwrap_or_default();
    Ok(match run(&state, user, &name, input, reason).await? {
        Outcome::Done(result) => Json(json!({ "status": "done", "result": result })).into_response(),
        Outcome::Proposed(proposal) => (StatusCode::ACCEPTED, Json(json!({ "status": "proposed", "proposal": proposal }))).into_response(),
    })
}

#[cfg(test)]
mod input_error_tests {
    #[test]
    fn input_errors_are_german() {
        use super::describe_input_error as d;
        assert_eq!(d("missing field `title`"), "Pflichtfeld „title“ fehlt");
        assert_eq!(d("unknown field `foo`, expected one of `id`, `note`"), "Unbekanntes Feld „foo“ (erlaubt: id, note)");
        assert!(d("UUID parsing failed: invalid character: found `n` at 0").starts_with("Keine gültige ID"));
        assert_eq!(d("invalid type: string \"a\", expected u32"), "Falscher Typ (string \"a\", expected u32)");
        assert_eq!(d("something else"), "something else");
    }
}
