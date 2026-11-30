//! Proposals: commands an agent asked for that wait for a human. Approving runs the stored command as the approver
//! (with the approver's permissions) and audit-logs both sides; agents can list their own proposals, never decide.

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Command, execute, find};
use crate::audit;
use crate::auth::{Actor, ActorKind, CurrentUser, user_as};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::tokens;

#[derive(Serialize, Deserialize, JsonSchema, sqlx::FromRow, Clone, Debug)]
pub struct Proposal {
    pub id: Uuid,
    /// Name of the command that runs on approval.
    pub command: String,
    pub input: Value,
    /// Short German description of what will happen.
    pub summary: String,
    /// The agent's reason, if given.
    pub reason: Option<String>,
    pub requested_by: Uuid,
    pub requested_by_name: Option<String>,
    pub token_id: Option<Uuid>,
    /// `pending`, `approved`, `rejected`, `expired` or `failed`.
    pub status: String,
    pub decided_by: Option<Uuid>,
    pub decided_by_name: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decision_note: Option<String>,
    /// Output of the command after approval.
    pub result: Option<Value>,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

const SELECT: &str = "select p.id, p.command, p.input, p.summary, p.reason, p.requested_by, r.name as requested_by_name, p.token_id,
        p.status, p.decided_by, d.name as decided_by_name, p.decided_at, p.decision_note, p.result, p.error, p.created_at, p.expires_at
 from proposals p join users r on r.id = p.requested_by left join users d on d.id = p.decided_by";

const MAX_REASON: usize = 2000;

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max { text.to_owned() } else { format!("{}…", text.chars().take(max).collect::<String>()) }
}

/// "01.12.2026, 18:00 Uhr" (Berlin time) for an RFC 3339 timestamp; anything unparsable is shown as it is.
fn local_time(at: &str) -> String {
    match DateTime::parse_from_rfc3339(at) {
        Ok(t) => crate::berlin::to_local(t.with_timezone(&Utc)).format("%d.%m.%Y, %H:%M Uhr").to_string(),
        Err(_) => clip(at, 40),
    }
}

fn uuid_field(input: &Value, field: &str) -> Option<Uuid> {
    input.get(field).and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok())
}

/// What a command acts on, in words: the post, idea, template, asset or platform comment behind the ids in its
/// input. `None` when the command has no such subject (or it is gone).
async fn subject(state: &AppState, command: &str, input: &Value) -> AppResult<Option<String>> {
    let one = |sql: &'static str, id: Uuid| async move {
        sqlx::query_as::<_, (String,)>(sql).bind(id).fetch_optional(&state.db).await.map(|r| r.map(|(t,)| format!("„{}“", clip(&t, 120))))
    };
    let id = uuid_field(input, "id");
    Ok(match (command, id) {
        (c, Some(id)) if c.starts_with("post.") => one("select title from posts where id = $1", id).await?,
        ("idea.delete", Some(id)) => one("select title from ideas where id = $1", id).await?,
        ("template.delete", Some(id)) => one("select name from templates where id = $1", id).await?,
        ("asset.delete", Some(id)) => one("select name from assets where id = $1", id).await?,
        ("abtest.cancel", Some(id)) => {
            one("select p.title from ab_tests a join post_targets t on t.id = a.target_id join posts p on p.id = t.post_id where a.id = $1", id).await?
        }
        ("manual_task.done", Some(id)) => one("select p.title from manual_tasks m join posts p on p.id = m.post_id where m.id = $1", id).await?,
        ("comment.reply" | "comment.hide", Some(id)) => {
            let row: Option<(String, String)> =
                sqlx::query_as("select author_name, text from comments where id = $1").bind(id).fetch_optional(&state.db).await?;
            row.map(|(author, text)| {
                let author = if author.is_empty() { "unbekannt".to_owned() } else { clip(&author, 60) };
                format!("Kommentar von {author}: „{}“", clip(&text, 80))
            })
        }
        ("abtest.create", _) => match uuid_field(input, "target_id") {
            Some(target) => one("select p.title from post_targets t join posts p on p.id = t.post_id where t.id = $1", target).await?,
            None => None,
        },
        _ => None,
    })
}

/// A German one-liner for the approver: the command title plus what it acts on (post title, idea, comment …),
/// a planned time and, for replies, the text. Unknown inputs fall back to the raw JSON.
async fn summarize(state: &AppState, cmd: &Command, input: &Value) -> AppResult<String> {
    let mut text = cmd.title.to_owned();
    match subject(state, cmd.name, input).await? {
        Some(subject) => {
            text.push_str(" – ");
            text.push_str(&subject);
            if let Some(at) = input.get("scheduled_at").and_then(Value::as_str) {
                text.push_str(&format!(" ({})", local_time(at)));
            }
            if cmd.name == "comment.reply"
                && let Some(reply) = input.get("text").and_then(Value::as_str)
            {
                text.push_str(&format!(" – Antwort: „{}“", clip(reply, 120)));
            }
            if cmd.name == "comment.hide" && input.get("hidden").and_then(Value::as_bool) == Some(false) {
                text.push_str(" (wieder einblenden)");
            }
        }
        None if input.as_object().is_some_and(|o| !o.is_empty()) => text.push_str(&format!(" – {}", clip(&input.to_string(), 200))),
        None => {}
    }
    Ok(text)
}

/// Stores a proposal. The caller (`commands::run`) has already checked that the agent itself may run the command
/// on this input, so the summary only shows what the agent can see anyway.
pub async fn create(state: &AppState, user: &CurrentUser, cmd: &Command, input: Value, reason: Option<String>) -> AppResult<Proposal> {
    let reason = reason.map(|r| clip(r.trim(), MAX_REASON)).filter(|r| !r.is_empty());
    let summary = summarize(state, cmd, &input).await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into proposals (command, input, summary, reason, requested_by, token_id, via_token)
         values ($1, $2, $3, $4, $5, $6, $7) returning id",
    )
    .bind(cmd.name)
    .bind(&input)
    .bind(&summary)
    .bind(&reason)
    .bind(user.id)
    .bind(user.actor.token_id)
    .bind(user.actor.token_id.is_some())
    .fetch_one(&state.db)
    .await?;
    crate::notify::proposal_created(state, id, cmd.name, &summary, &user.name).await;
    audit::record(&state.db, Some(user.id), "proposal.create", Some(summary), json!({ "proposal_id": id, "command": cmd.name })).await;
    load(state, id).await
}

async fn expire(state: &AppState) -> AppResult<()> {
    sqlx::query("update proposals set status = 'expired' where status = 'pending' and expires_at < now()").execute(&state.db).await?;
    Ok(())
}

async fn load(state: &AppState, id: Uuid) -> AppResult<Proposal> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} where p.id = $1"))).bind(id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)
}

/// Own proposals are always visible; humans also see the ones they could approve: they may run the command on
/// exactly this input (so the summary never shows a post they cannot see).
async fn visible_to(state: &AppState, user: &CurrentUser, p: &Proposal) -> bool {
    if p.requested_by == user.id || (p.decided_by == Some(user.id) && !user.is_agent()) {
        return true;
    }
    match find(&p.command) {
        Some(c) if !user.is_agent() => c.check(state, user, &p.input).await.is_ok(),
        _ => false,
    }
}

#[derive(Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct ListQuery {
    /// `pending`, `approved`, `rejected`, `expired` or `failed`; empty = all.
    pub status: Option<String>,
    /// Only proposals I (or my agents) asked for.
    #[serde(default)]
    pub mine: bool,
}

pub async fn list_for(state: &AppState, user: &CurrentUser, q: ListQuery) -> AppResult<Vec<Proposal>> {
    expire(state).await?;
    let mine = q.mine || user.is_agent();
    let rows: Vec<Proposal> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} where ($1::text is null or p.status = $1) and ($2 = false or p.requested_by = $3)
         order by p.created_at desc limit 200"
    )))
    .bind(q.status.filter(|s| !s.is_empty()))
    .bind(mine)
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    let mut out = Vec::new();
    for p in rows {
        if visible_to(state, user, &p).await {
            out.push(p);
        }
    }
    Ok(out)
}

pub async fn get_for(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<Proposal> {
    expire(state).await?;
    let p = load(state, id).await?;
    if visible_to(state, user, &p).await { Ok(p) } else { Err(AppError::NotFound) }
}

fn note(text: Option<String>) -> Option<String> {
    text.map(|t| clip(t.trim(), MAX_REASON)).filter(|t| !t.is_empty())
}

fn not_open() -> AppError {
    AppError::Conflict("Dieser Vorschlag ist nicht mehr offen".into())
}

/// Runs the proposal's command as `user` and records the decision.
pub async fn approve_for(state: &AppState, user: CurrentUser, id: Uuid, decision_note: Option<String>) -> AppResult<Proposal> {
    if user.is_agent() {
        return Err(AppError::Forbidden);
    }
    expire(state).await?;
    let mut tx = state.db.begin().await?;
    // Holding the row lock while the command runs makes a double click run it only once.
    let row: Option<(String, Value, String, Uuid, Option<Uuid>, bool)> =
        sqlx::query_as("select command, input, status, requested_by, token_id, via_token from proposals where id = $1 for update")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (command, input, status, requested_by, token_id, via_token) = row.ok_or(AppError::NotFound)?;
    let cmd = find(&command).ok_or(AppError::NotFound)?;
    if !cmd.allowed(&user) {
        return Err(AppError::Forbidden);
    }
    if status != "pending" {
        return Err(not_open());
    }
    let decision_note = note(decision_note);
    let detail = json!({ "proposal_id": id, "command": command, "requested_by": requested_by, "token_id": token_id });
    // The approver must be allowed to do it; a missing permission leaves the proposal open for someone else.
    cmd.check(state, &user, &input).await?;
    let outcome = match requester_now(state, requested_by, token_id, via_token).await {
        // The agent must still be allowed to do it itself, and the command runs only with what both may do:
        // approval lifts the gate, never the agent's limits.
        Ok(requester) => match cmd.check(state, &requester, &input).await {
            Ok(()) => {
                let mut deputy = user.clone();
                deputy.grants = tokens::intersect(&user.grants, &requester.grants);
                execute(state, deputy, cmd, input).await
            }
            Err(_) => Err(AppError::Conflict("Der Agent darf das inzwischen nicht mehr – der Vorschlag ist hinfällig".into())),
        },
        Err(e) => Err(e),
    };
    match outcome {
        Ok(result) => {
            sqlx::query(
                "update proposals set status = 'approved', decided_by = $2, decided_at = now(), decision_note = $3, result = $4 where id = $1",
            )
            .bind(id)
            .bind(user.id)
            .bind(&decision_note)
            .bind(&result)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            audit::record(&state.db, Some(user.id), "proposal.approve", Some(command), detail).await;
        }
        // Missing permissions leave it open for someone who has them.
        Err(e @ (AppError::Forbidden | AppError::Unauthenticated)) => return Err(e),
        Err(e) => {
            sqlx::query("update proposals set status = 'failed', decided_by = $2, decided_at = now(), decision_note = $3, error = $4 where id = $1")
                .bind(id)
                .bind(user.id)
                .bind(&decision_note)
                .bind(e.to_string())
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            audit::record(&state.db, Some(user.id), "proposal.failed", Some(command), json!({ "proposal_id": id, "error": e.to_string() })).await;
            return Err(e);
        }
    }
    load(state, id).await
}

/// The requesting agent as it could act right now: the user's current grants, narrowed to the token's scopes. A
/// revoked or expired token (or a deactivated user) voids the proposal.
async fn requester_now(state: &AppState, user_id: Uuid, token_id: Option<Uuid>, via_token: bool) -> AppResult<CurrentUser> {
    let gone = || AppError::Conflict("Der Zugang des Agenten wurde widerrufen oder ist abgelaufen – der Vorschlag ist hinfällig".into());
    let scopes = match (via_token, token_id) {
        (false, _) => None,
        (true, None) => return Err(gone()),
        (true, Some(t)) => {
            let row: Option<(Option<Vec<String>>,)> = sqlx::query_as(
                "select scopes from api_tokens where id = $1 and user_id = $2
                   and (expires_at is null or expires_at > now() or refresh_expires_at > now())",
            )
            .bind(t)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await?;
            row.ok_or_else(gone)?.0
        }
    };
    let actor = Actor { kind: ActorKind::Agent, token_id };
    user_as(state, user_id, actor, scopes.as_deref()).await.map_err(|e| if matches!(e, AppError::Forbidden) { gone() } else { e })
}

pub async fn reject_for(state: &AppState, user: CurrentUser, id: Uuid, decision_note: Option<String>) -> AppResult<Proposal> {
    if user.is_agent() {
        return Err(AppError::Forbidden);
    }
    expire(state).await?;
    let p = load(state, id).await?;
    if !visible_to(state, &user, &p).await {
        return Err(AppError::NotFound);
    }
    let r = sqlx::query(
        "update proposals set status = 'rejected', decided_by = $2, decided_at = now(), decision_note = $3 where id = $1 and status = 'pending'",
    )
    .bind(id)
    .bind(user.id)
    .bind(note(decision_note))
    .execute(&state.db)
    .await?;
    if r.rows_affected() == 0 {
        return Err(not_open());
    }
    audit::record(&state.db, Some(user.id), "proposal.reject", Some(p.command), json!({ "proposal_id": id, "requested_by": p.requested_by })).await;
    load(state, id).await
}

// ---------- HTTP ----------

pub async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ListQuery>) -> AppResult<Json<Vec<Proposal>>> {
    Ok(Json(list_for(&state, &user, q).await?))
}

pub async fn get(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Proposal>> {
    Ok(Json(get_for(&state, &user, id).await?))
}

#[derive(Deserialize, Default)]
pub struct DecisionInput {
    note: Option<String>,
}

pub async fn approve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, body: Option<Json<DecisionInput>>) -> AppResult<Json<Proposal>> {
    Ok(Json(approve_for(&state, user, id, body.and_then(|b| b.0.note)).await?))
}

pub async fn reject(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, body: Option<Json<DecisionInput>>) -> AppResult<Json<Proposal>> {
    Ok(Json(reject_for(&state, user, id, body.and_then(|b| b.0.note)).await?))
}

#[cfg(test)]
mod tests {
    use super::local_time;

    #[test]
    fn schedule_times_are_shown_in_berlin_time() {
        assert_eq!(local_time("2026-12-01T17:00:00.000Z"), "01.12.2026, 18:00 Uhr");
        assert_eq!(local_time("2026-07-01T17:00:00Z"), "01.07.2026, 19:00 Uhr");
        assert_eq!(local_time("2026-07-01T19:00:00+02:00"), "01.07.2026, 19:00 Uhr");
        assert_eq!(local_time("morgen"), "morgen");
    }
}
