use std::sync::{Arc, Mutex};

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use serde_json::Value;
use uuid::Uuid;

use crate::auth::Actor;

tokio::task_local! {
    static ACTOR: ActorSlot;
}

/// Who is acting in the current request (session, personal token or agent token). The `CurrentUser` extractor
/// fills it, `record` reads it, so every existing audit call marks agent actions without being changed.
#[derive(Clone, Default)]
pub struct ActorSlot(Arc<Mutex<Option<Actor>>>);

impl ActorSlot {
    pub fn set(&self, actor: Actor) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(actor);
    }

    fn get(&self) -> Option<Actor> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Middleware: gives every request its own actor slot for the audit log.
pub async fn actor_scope(mut req: Request, next: Next) -> Response {
    let slot = ActorSlot::default();
    req.extensions_mut().insert(slot.clone());
    ACTOR.scope(slot, next.run(req)).await
}

/// Runs `fut` with `actor` as the audit actor (commands run from MCP, which may run on other tasks).
pub async fn with_actor<F: Future>(actor: Actor, fut: F) -> F::Output {
    let slot = ActorSlot::default();
    slot.set(actor);
    ACTOR.scope(slot, fut).await
}

fn current() -> Option<Actor> {
    ACTOR.try_with(ActorSlot::get).ok().flatten()
}

/// Writes an audit entry. Failures are logged, never surfaced: the action itself already happened.
pub async fn record(db: &sqlx::PgPool, actor: Option<Uuid>, action: &str, target: Option<String>, detail: Value) {
    let who = current().filter(|_| actor.is_some());
    let result = sqlx::query("insert into audit_log (actor_id, action, target, detail, actor_kind, token_id) values ($1, $2, $3, $4, $5, $6)")
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(detail)
        .bind(who.map(|a| a.kind.as_str()))
        .bind(who.and_then(|a| a.token_id))
        .execute(db)
        .await;
    if let Err(e) = result {
        tracing::error!(error = %e, action, "could not write audit entry");
    }
}
