//! API tokens (`/api/me/tokens`): personal access tokens for scripts and the CLI (`human`) or agents (`agent`),
//! plus the access tokens issued to MCP clients through OAuth. Only hashes are stored; a token is shown once.

use std::collections::HashSet;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::api::trimmed;
use crate::audit;
use crate::auth::{ActorKind, CurrentUser};
use crate::crypto::{random_token, sha256};
use crate::error::{AppError, AppResult};
use crate::rbac::{Grants, PERMISSIONS, is_permission};
use crate::state::AppState;

/// Every API token starts with this, so the auth layer knows where to look it up.
pub const PREFIX: &str = "fanout_";

/// A new random token with a readable kind marker (`fanout_pat_…`, `fanout_agt_…`, `fanout_mcp_…`).
pub fn generate(marker: &str) -> String {
    format!("{PREFIX}{marker}_{}", random_token())
}

/// Narrows grants to the token's scopes: what the user may do *now*, intersected with what the token may do.
pub fn restrict(mut grants: Grants, scopes: &[String]) -> Grants {
    let allowed: HashSet<&str> = scopes.iter().map(String::as_str).collect();
    let everything = PERMISSIONS.iter().all(|(k, _, _)| allowed.contains(k));
    grants.global.retain(|p| allowed.contains(p.as_str()));
    for perms in grants.scoped.values_mut() {
        perms.retain(|p| allowed.contains(p.as_str()));
    }
    grants.scoped.retain(|_, perms| !perms.is_empty());
    if !everything {
        grants.global_admin = false;
        grants.scoped_admin = false;
    }
    grants
}

/// What both may do – globally and per channel (an approved proposal runs with the approver's permissions narrowed
/// to the requesting agent's, so approval never grants the agent more than it could do itself).
pub fn intersect(a: &Grants, b: &Grants) -> Grants {
    let global: HashSet<String> = a.global.intersection(&b.global).cloned().collect();
    let channels: HashSet<Uuid> = a.scoped.keys().chain(b.scoped.keys()).copied().collect();
    let scoped = channels
        .into_iter()
        .map(|c| {
            let effective = |g: &Grants| -> HashSet<String> { g.on_channel(c).into_iter().collect() };
            let both: HashSet<String> = effective(a).intersection(&effective(b)).filter(|p| !global.contains(*p)).cloned().collect();
            (c, both)
        })
        .filter(|(_, perms)| !perms.is_empty())
        .collect();
    Grants {
        global,
        scoped,
        global_admin: a.global_admin && b.global_admin,
        scoped_admin: (a.global_admin || a.scoped_admin) && (b.global_admin || b.scoped_admin) && !(a.global_admin && b.global_admin),
    }
}

/// Checks requested scopes: known permissions the user holds (globally or on a channel) – never more.
pub fn validate_scopes(user: &CurrentUser, scopes: Vec<String>) -> AppResult<Vec<String>> {
    let held = user.grants.everything();
    let mut out: Vec<String> = Vec::new();
    for s in scopes {
        let s = s.trim().to_owned();
        if !is_permission(&s) {
            return Err(AppError::Validation(format!("Unbekannte Berechtigung: {s}")));
        }
        if !held.contains(&s) {
            return Err(AppError::Validation(format!("Diese Berechtigung hast du selbst nicht: {s}")));
        }
        if !out.contains(&s) {
            out.push(s);
        }
    }
    if out.is_empty() {
        return Err(AppError::Validation("Wähle mindestens eine Berechtigung aus".into()));
    }
    out.sort_by_key(|k| PERMISSIONS.iter().position(|(p, _, _)| p == k));
    Ok(out)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TokenInfo {
    id: Uuid,
    name: String,
    kind: String,
    /// `null` = everything the user may do.
    scopes: Option<Vec<String>>,
    created_at: DateTime<Utc>,
    expires_at: Option<DateTime<Utc>>,
    last_used_at: Option<DateTime<Utc>>,
    /// Name of the MCP client for tokens issued through OAuth.
    oauth_client: Option<String>,
}

const INFO_SELECT: &str = "select t.id, t.name, t.kind, t.scopes, t.created_at, coalesce(t.refresh_expires_at, t.expires_at) as expires_at,
        t.last_used_at, c.name as oauth_client
 from api_tokens t left join oauth_clients c on c.id = t.oauth_client_id";

pub async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<TokenInfo>>> {
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!("{INFO_SELECT} where t.user_id = $1 order by t.created_at desc")))
        .bind(user.id)
        .fetch_all(&state.db)
        .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct CreateInput {
    name: Option<String>,
    kind: Option<String>,
    scopes: Option<Vec<String>>,
    expires_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct Created {
    /// The token itself – shown only in this response.
    token: String,
    #[serde(flatten)]
    info: TokenInfo,
}

pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(input): Json<CreateInput>) -> AppResult<(StatusCode, Json<Created>)> {
    // A token must not mint tokens: a scoped token could otherwise create an unscoped one.
    if user.actor.kind != ActorKind::Session {
        return Err(AppError::Forbidden);
    }
    let name = trimmed(input.name.as_deref().unwrap_or(""), "Name", 80)?;
    let kind = input.kind.unwrap_or_else(|| "human".into());
    if kind != "human" && kind != "agent" {
        return Err(AppError::Validation("Art muss human oder agent sein".into()));
    }
    let scopes = input.scopes.map(|s| validate_scopes(&user, s)).transpose()?;
    if let Some(at) = input.expires_at {
        if at <= Utc::now() {
            return Err(AppError::Validation("Das Ablaufdatum muss in der Zukunft liegen".into()));
        }
        if at > Utc::now() + Duration::days(366) {
            return Err(AppError::Validation("Höchstens ein Jahr gültig".into()));
        }
    }
    let token = generate(if kind == "agent" { "agt" } else { "pat" });
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into api_tokens (user_id, name, kind, token_hash, scopes, expires_at) values ($1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(user.id)
    .bind(&name)
    .bind(&kind)
    .bind(sha256(token.as_bytes()))
    .bind(&scopes)
    .bind(input.expires_at)
    .fetch_one(&state.db)
    .await?;
    audit::record(&state.db, Some(user.id), "token.create", Some(name), json!({ "token_id": id, "kind": kind, "scopes": scopes })).await;
    let info = load(&state, user.id, id).await?;
    Ok((StatusCode::CREATED, Json(Created { token, info })))
}

async fn load(state: &AppState, user_id: Uuid, id: Uuid) -> AppResult<TokenInfo> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{INFO_SELECT} where t.user_id = $1 and t.id = $2")))
        .bind(user_id)
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(AppError::NotFound)
}

pub async fn revoke(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let info = load(&state, user.id, id).await?;
    sqlx::query("delete from api_tokens where id = $1 and user_id = $2").bind(id).bind(user.id).execute(&state.db).await?;
    audit::record(&state.db, Some(user.id), "token.revoke", Some(info.name), json!({ "token_id": id })).await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restrict_intersects_global_and_scoped() {
        let channel = Uuid::new_v4();
        let grants = Grants::from_rows([
            ("viewer".to_owned(), None, Some("post.view".to_owned())),
            ("viewer".to_owned(), None, Some("analytics.view".to_owned())),
            ("editor".to_owned(), Some(channel), Some("post.create".to_owned())),
        ]);
        let g = restrict(grants, &["post.view".into(), "post.create".into(), "post.publish".into()]);
        assert!(g.has("post.view") && !g.has("analytics.view"));
        assert!(g.has_on("post.create", channel));
        // Scopes never add anything the user does not have.
        assert!(!g.has_anywhere("post.publish"));
    }

    #[test]
    fn intersect_keeps_only_common_rights() {
        let (c1, c2) = (Uuid::new_v4(), Uuid::new_v4());
        let approver = Grants::from_rows([("admin".to_owned(), None, None)]);
        let agent = Grants::from_rows([
            ("v".to_owned(), None, Some("post.view".to_owned())),
            ("p".to_owned(), Some(c1), Some("post.publish".to_owned())),
        ]);
        let g = intersect(&approver, &agent);
        assert!(g.has("post.view") && !g.has("post.publish") && !g.global_admin);
        assert!(g.has_on("post.publish", c1) && !g.has_on("post.publish", c2));
        let scoped_approver = Grants::from_rows([("p".to_owned(), Some(c2), Some("post.publish".to_owned()))]);
        assert!(!intersect(&scoped_approver, &agent).has_anywhere("post.publish"));
    }

    #[test]
    fn scoped_admin_loses_admin_flag() {
        let admin = Grants::from_rows([("admin".to_owned(), None, None)]);
        assert!(!restrict(admin.clone(), &["post.view".into()]).global_admin);
        let all: Vec<String> = PERMISSIONS.iter().map(|(k, _, _)| (*k).to_owned()).collect();
        assert!(restrict(admin, &all).global_admin);
    }
}
