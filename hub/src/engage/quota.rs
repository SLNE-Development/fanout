//! Rolling budgets for platform quota the Hub spends on its own (trend searches, inbox reads, A/B switches)
//! and for manual "sync now" triggers. Every spend is recorded in `quota_log`, so a budget holds across job
//! runs, restarts and repeated manual triggers – not just within one run.

use chrono::Duration;
use uuid::Uuid;

use crate::error::AppResult;
use crate::state::AppState;

/// Units spent for `kind` (optionally for one channel) within `window`.
pub async fn used(state: &AppState, kind: &str, channel: Option<Uuid>, window: Duration) -> AppResult<i64> {
    let (sum,): (Option<i64>,) = sqlx::query_as(
        "select sum(units)::bigint from quota_log where kind = $1 and channel_id is not distinct from $2 and at > now() - $3",
    )
    .bind(kind)
    .bind(channel)
    .bind(window)
    .fetch_one(&state.db)
    .await?;
    Ok(sum.unwrap_or(0))
}

/// Records `units` for `kind` if that keeps the spend within `limit` over the rolling `window`.
/// Check and record happen under one advisory lock, so parallel callers cannot overshoot together.
/// Returns whether the spend was allowed (and recorded).
pub async fn try_spend(state: &AppState, kind: &str, channel: Option<Uuid>, units: i64, limit: i64, window: Duration) -> AppResult<bool> {
    let mut tx = state.db.begin().await?;
    sqlx::query("select pg_advisory_xact_lock(hashtext('fanout.quota.' || $1 || coalesce($2::text, '')))")
        .bind(kind)
        .bind(channel)
        .execute(&mut *tx)
        .await?;
    let (sum,): (Option<i64>,) = sqlx::query_as(
        "select sum(units)::bigint from quota_log where kind = $1 and channel_id is not distinct from $2 and at > now() - $3",
    )
    .bind(kind)
    .bind(channel)
    .bind(window)
    .fetch_one(&mut *tx)
    .await?;
    if sum.unwrap_or(0) + units > limit {
        return Ok(false);
    }
    sqlx::query("insert into quota_log (kind, channel_id, units) values ($1, $2, $3)")
        .bind(kind)
        .bind(channel)
        .bind(units as i32)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// Records a spend that has to happen regardless of the budget (e.g. applying a test's winner).
pub async fn record(state: &AppState, kind: &str, channel: Option<Uuid>, units: i64) -> AppResult<()> {
    sqlx::query("insert into quota_log (kind, channel_id, units) values ($1, $2, $3)")
        .bind(kind)
        .bind(channel)
        .bind(units as i32)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// Allows a manual trigger at most once per `every` (counted as one unit against a limit of one).
pub async fn throttle(state: &AppState, kind: &str, channel: Option<Uuid>, every: Duration) -> AppResult<bool> {
    try_spend(state, kind, channel, 1, 1, every).await
}
