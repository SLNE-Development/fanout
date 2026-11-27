use serde_json::Value;
use uuid::Uuid;

/// Writes an audit entry. Failures are logged, never surfaced: the action itself already happened.
pub async fn record(db: &sqlx::PgPool, actor: Option<Uuid>, action: &str, target: Option<String>, detail: Value) {
    let result = sqlx::query("insert into audit_log (actor_id, action, target, detail) values ($1, $2, $3, $4)")
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(detail)
        .execute(db)
        .await;
    if let Err(e) = result {
        tracing::error!(error = %e, action, "could not write audit entry");
    }
}
