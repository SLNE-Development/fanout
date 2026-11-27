//! Users, groups, roles and role assignments.

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::{ChannelRef, UserRef, admin, trimmed};
use crate::audit;
use crate::auth::{CurrentUser, hash_limited, normalize_email};
use crate::error::{AppError, AppResult};
use crate::rbac::{
    ADMIN_ROLE, PERMISSIONS, count_active_global_admins, is_permission, load_grants, load_group_grants, role_permissions,
};
use crate::state::AppState;

// ---------- shapes ----------

#[derive(Serialize, Clone)]
pub struct RoleRef {
    id: Uuid,
    key: String,
    name: String,
}

#[derive(Serialize, Clone)]
pub struct Assignment {
    id: Uuid,
    role: RoleRef,
    user_id: Option<Uuid>,
    group_id: Option<Uuid>,
    channel: Option<ChannelRef>,
}

#[derive(Serialize, Clone)]
struct GroupRef {
    id: Uuid,
    name: String,
}

#[derive(Serialize)]
pub struct User {
    id: Uuid,
    email: String,
    name: String,
    is_active: bool,
    created_at: DateTime<Utc>,
    last_login_at: Option<DateTime<Utc>>,
    groups: Vec<GroupRef>,
    assignments: Vec<Assignment>,
}

#[derive(Serialize)]
pub struct Group {
    id: Uuid,
    name: String,
    description: String,
    members: Vec<UserRef>,
    assignments: Vec<Assignment>,
}

#[derive(Serialize)]
pub struct Role {
    id: Uuid,
    key: String,
    name: String,
    is_builtin: bool,
    permissions: Vec<String>,
    assignment_count: i64,
}

// ---------- loading ----------

type AssignmentRow = (Uuid, Option<Uuid>, Option<Uuid>, Uuid, String, String, Option<Uuid>, Option<String>, Option<String>);

async fn assignments(state: &AppState) -> AppResult<Vec<Assignment>> {
    let rows: Vec<AssignmentRow> = sqlx::query_as(
        "select ra.id, ra.user_id, ra.group_id, r.id, r.key, r.name, c.id, c.platform, c.display_name
         from role_assignments ra
         join roles r on r.id = ra.role_id
         left join channels c on c.id = ra.channel_id
         order by r.key",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, user_id, group_id, role_id, key, name, ch_id, platform, display_name)| Assignment {
            id,
            role: RoleRef { id: role_id, key, name },
            user_id,
            group_id,
            channel: ch_id.map(|id| ChannelRef {
                id,
                platform: platform.unwrap_or_default(),
                display_name: display_name.unwrap_or_default(),
            }),
        })
        .collect())
}

async fn load_users(state: &AppState, only: Option<Uuid>) -> AppResult<Vec<User>> {
    let rows: Vec<(Uuid, String, String, bool, DateTime<Utc>, Option<DateTime<Utc>>)> = sqlx::query_as(
        "select id, email, name, is_active, created_at, last_login_at from users
         where $1::uuid is null or id = $1 order by name",
    )
    .bind(only)
    .fetch_all(&state.db)
    .await?;
    let memberships: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "select gm.user_id, g.id, g.name from group_members gm join groups g on g.id = gm.group_id order by g.name",
    )
    .fetch_all(&state.db)
    .await?;
    let mut groups: HashMap<Uuid, Vec<GroupRef>> = HashMap::new();
    for (user_id, id, name) in memberships {
        groups.entry(user_id).or_default().push(GroupRef { id, name });
    }
    let mut by_user: HashMap<Uuid, Vec<Assignment>> = HashMap::new();
    for a in assignments(state).await? {
        if let Some(u) = a.user_id {
            by_user.entry(u).or_default().push(a);
        }
    }
    Ok(rows
        .into_iter()
        .map(|(id, email, name, is_active, created_at, last_login_at)| User {
            id,
            email,
            name,
            is_active,
            created_at,
            last_login_at,
            groups: groups.remove(&id).unwrap_or_default(),
            assignments: by_user.remove(&id).unwrap_or_default(),
        })
        .collect())
}

async fn load_user(state: &AppState, id: Uuid) -> AppResult<User> {
    load_users(state, Some(id)).await?.into_iter().next().ok_or(AppError::NotFound)
}

async fn load_groups(state: &AppState, only: Option<Uuid>) -> AppResult<Vec<Group>> {
    let rows: Vec<(Uuid, String, String)> =
        sqlx::query_as("select id, name, description from groups where $1::uuid is null or id = $1 order by name")
            .bind(only)
            .fetch_all(&state.db)
            .await?;
    let members: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "select gm.group_id, u.id, u.name, u.email from group_members gm join users u on u.id = gm.user_id order by u.name",
    )
    .fetch_all(&state.db)
    .await?;
    let mut by_group: HashMap<Uuid, Vec<UserRef>> = HashMap::new();
    for (group_id, id, name, email) in members {
        by_group.entry(group_id).or_default().push(UserRef { id, name, email });
    }
    let mut assigned: HashMap<Uuid, Vec<Assignment>> = HashMap::new();
    for a in assignments(state).await? {
        if let Some(g) = a.group_id {
            assigned.entry(g).or_default().push(a);
        }
    }
    Ok(rows
        .into_iter()
        .map(|(id, name, description)| Group {
            id,
            name,
            description,
            members: by_group.remove(&id).unwrap_or_default(),
            assignments: assigned.remove(&id).unwrap_or_default(),
        })
        .collect())
}

async fn load_group(state: &AppState, id: Uuid) -> AppResult<Group> {
    load_groups(state, Some(id)).await?.into_iter().next().ok_or(AppError::NotFound)
}

fn validate_email(email: &str) -> AppResult<String> {
    let email = normalize_email(email);
    let valid = email.len() <= 254
        && email.split_once('@').is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.') && !domain.starts_with('.'));
    if valid { Ok(email) } else { Err(AppError::Validation("Bitte eine gültige E-Mail-Adresse eingeben".into())) }
}

fn validate_password(password: &str) -> AppResult<()> {
    if password.chars().count() < 12 {
        return Err(AppError::Validation("Das Passwort braucht mindestens 12 Zeichen".into()));
    }
    if password.len() > 1024 {
        return Err(AppError::Validation("Das Passwort ist zu lang".into()));
    }
    Ok(())
}

// ---------- escalation & last-admin guards ----------

/// The caller may only hand out a role whose permissions they hold themselves on that scope;
/// the admin role only by global admins.
async fn require_grantable(state: &AppState, user: &CurrentUser, role_id: Uuid, channel: Option<Uuid>) -> AppResult<()> {
    let (is_admin, perms) = role_permissions(&state.db, role_id).await?;
    if (is_admin && !user.grants.global_admin) || !user.grants.covers(&perms, channel) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

/// The caller may only manage accounts whose permissions are a subset of their own global permissions.
async fn require_manageable_user(state: &AppState, user: &CurrentUser, target: Uuid) -> AppResult<()> {
    let grants = load_grants(&state.db, target).await?;
    if user.grants.dominates(&grants) { Ok(()) } else { Err(AppError::Forbidden) }
}

/// Same for groups: what the group grants its members must be a subset of the caller's global permissions.
async fn require_manageable_group(state: &AppState, user: &CurrentUser, group: Uuid) -> AppResult<()> {
    let grants = load_group_grants(&state.db, group).await?;
    if user.grants.dominates(&grants) { Ok(()) } else { Err(AppError::Forbidden) }
}

/// Serialises every change that could remove the last admin and returns the current number of active global admins.
async fn lock_admins(tx: &mut sqlx::PgConnection) -> AppResult<i64> {
    sqlx::query("select id from roles where key = 'admin' for update").execute(&mut *tx).await?;
    count_active_global_admins(&mut *tx).await
}

/// Refuses (and thereby rolls back) a change that leaves no active global admin.
async fn ensure_admin_left(tx: &mut sqlx::PgConnection, before: i64) -> AppResult<()> {
    if before > 0 && count_active_global_admins(&mut *tx).await? == 0 {
        return Err(AppError::Conflict("Es muss mindestens ein aktiver Admin bleiben".into()));
    }
    Ok(())
}

// ---------- users ----------

pub async fn list_users(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<User>>> {
    admin(&user, "user.manage")?;
    Ok(Json(load_users(&state, None).await?))
}

#[derive(Deserialize)]
pub struct CreateUser {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    group_ids: Vec<Uuid>,
    #[serde(default)]
    role_ids: Vec<Uuid>,
}

pub async fn create_user(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(input): Json<CreateUser>,
) -> AppResult<(StatusCode, Json<User>)> {
    admin(&user, "user.manage")?;
    let name = trimmed(&input.name, "Name", 120)?;
    let email = validate_email(&input.email)?;
    validate_password(&input.password)?;
    for role_id in &input.role_ids {
        require_grantable(&state, &user, *role_id, None).await?;
    }
    for group_id in &input.group_ids {
        require_manageable_group(&state, &user, *group_id).await?;
    }
    let password_hash = hash_limited(&state, input.password).await?;

    let mut tx = state.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as("insert into users (email, name, password_hash) values ($1, $2, $3) returning id")
        .bind(&email)
        .bind(&name)
        .bind(password_hash)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => AppError::Conflict("Diese E-Mail-Adresse ist schon vergeben".into()),
            other => other,
        })?;
    for group_id in &input.group_ids {
        sqlx::query("insert into group_members (group_id, user_id) values ($1, $2) on conflict do nothing")
            .bind(group_id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for role_id in &input.role_ids {
        sqlx::query("insert into role_assignments (role_id, user_id) values ($1, $2) on conflict do nothing")
            .bind(role_id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "user.create", Some(email), json!({ "user_id": id })).await;
    Ok((StatusCode::CREATED, Json(load_user(&state, id).await?)))
}

#[derive(Deserialize)]
pub struct UpdateUser {
    name: Option<String>,
    email: Option<String>,
    password: Option<String>,
    is_active: Option<bool>,
}

pub async fn update_user(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateUser>,
) -> AppResult<Json<User>> {
    admin(&user, "user.manage")?;
    load_user(&state, id).await?;
    if input.is_active == Some(false) && id == user.id {
        return Err(AppError::Conflict("Du kannst dich nicht selbst deaktivieren".into()));
    }
    if input.email.is_some() || input.password.is_some() || input.is_active.is_some() {
        require_manageable_user(&state, &user, id).await?;
    }
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 120)).transpose()?;
    let email = input.email.as_deref().map(validate_email).transpose()?;
    let password_hash = match input.password {
        Some(p) => {
            validate_password(&p)?;
            Some(hash_limited(&state, p).await?)
        }
        None => None,
    };
    let mut tx = state.db.begin().await?;
    let admins = lock_admins(&mut tx).await?;
    sqlx::query(
        "update users set name = coalesce($2, name), email = coalesce($3, email),
                password_hash = coalesce($4, password_hash), is_active = coalesce($5, is_active)
         where id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&email)
    .bind(&password_hash)
    .bind(input.is_active)
    .execute(&mut *tx)
    .await
    .map_err(|e| match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("Diese E-Mail-Adresse ist schon vergeben".into()),
        other => other,
    })?;
    ensure_admin_left(&mut tx, admins).await?;
    tx.commit().await?;
    // A deactivated user or a new password ends every session of that user.
    if input.is_active == Some(false) || (password_hash.is_some() && id != user.id) {
        sqlx::query("delete from sessions where user_id = $1").bind(id).execute(&state.db).await?;
    }
    audit::record(
        &state.db,
        Some(user.id),
        "user.update",
        Some(id.to_string()),
        json!({ "name": name, "email": email, "password_changed": password_hash.is_some(), "is_active": input.is_active }),
    )
    .await;
    Ok(Json(load_user(&state, id).await?))
}

#[derive(Deserialize)]
pub struct GroupIds {
    group_ids: Vec<Uuid>,
}

pub async fn set_user_groups(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<GroupIds>,
) -> AppResult<Json<User>> {
    admin(&user, "user.manage")?;
    load_user(&state, id).await?;
    require_manageable_user(&state, &user, id).await?;
    for group_id in &input.group_ids {
        require_manageable_group(&state, &user, *group_id).await?;
    }
    let mut tx = state.db.begin().await?;
    let admins = lock_admins(&mut tx).await?;
    sqlx::query("delete from group_members where user_id = $1").bind(id).execute(&mut *tx).await?;
    for group_id in &input.group_ids {
        sqlx::query("insert into group_members (group_id, user_id) values ($1, $2) on conflict do nothing")
            .bind(group_id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    ensure_admin_left(&mut tx, admins).await?;
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "user.groups", Some(id.to_string()), json!({ "group_ids": input.group_ids })).await;
    Ok(Json(load_user(&state, id).await?))
}

// ---------- groups ----------

pub async fn list_groups(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Group>>> {
    admin(&user, "user.manage")?;
    Ok(Json(load_groups(&state, None).await?))
}

#[derive(Deserialize)]
pub struct GroupInput {
    name: Option<String>,
    description: Option<String>,
}

pub async fn create_group(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(input): Json<GroupInput>,
) -> AppResult<(StatusCode, Json<Group>)> {
    admin(&user, "user.manage")?;
    let name = trimmed(input.name.as_deref().unwrap_or(""), "Name", 80)?;
    let description = input.description.unwrap_or_default().trim().to_owned();
    let (id,): (Uuid,) = sqlx::query_as("insert into groups (name, description) values ($1, $2) returning id")
        .bind(&name)
        .bind(description)
        .fetch_one(&state.db)
        .await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => AppError::Conflict("Eine Gruppe mit diesem Namen gibt es schon".into()),
            other => other,
        })?;
    audit::record(&state.db, Some(user.id), "group.create", Some(name), json!({ "group_id": id })).await;
    Ok((StatusCode::CREATED, Json(load_group(&state, id).await?)))
}

pub async fn update_group(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<GroupInput>,
) -> AppResult<Json<Group>> {
    admin(&user, "user.manage")?;
    load_group(&state, id).await?;
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 80)).transpose()?;
    sqlx::query("update groups set name = coalesce($2, name), description = coalesce($3, description) where id = $1")
        .bind(id)
        .bind(&name)
        .bind(input.description.map(|d| d.trim().to_owned()))
        .execute(&state.db)
        .await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => AppError::Conflict("Eine Gruppe mit diesem Namen gibt es schon".into()),
            other => other,
        })?;
    audit::record(&state.db, Some(user.id), "group.update", Some(id.to_string()), json!({ "name": name })).await;
    Ok(Json(load_group(&state, id).await?))
}

pub async fn delete_group(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    admin(&user, "user.manage")?;
    require_manageable_group(&state, &user, id).await?;
    let mut tx = state.db.begin().await?;
    let admins = lock_admins(&mut tx).await?;
    let result = sqlx::query("delete from groups where id = $1").bind(id).execute(&mut *tx).await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    ensure_admin_left(&mut tx, admins).await?;
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "group.delete", Some(id.to_string()), json!({})).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct UserIds {
    user_ids: Vec<Uuid>,
}

pub async fn set_group_members(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<UserIds>,
) -> AppResult<Json<Group>> {
    admin(&user, "user.manage")?;
    load_group(&state, id).await?;
    require_manageable_group(&state, &user, id).await?;
    let mut tx = state.db.begin().await?;
    let admins = lock_admins(&mut tx).await?;
    sqlx::query("delete from group_members where group_id = $1").bind(id).execute(&mut *tx).await?;
    for user_id in &input.user_ids {
        sqlx::query("insert into group_members (group_id, user_id) values ($1, $2) on conflict do nothing")
            .bind(id)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
    }
    ensure_admin_left(&mut tx, admins).await?;
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "group.members", Some(id.to_string()), json!({ "user_ids": input.user_ids })).await;
    Ok(Json(load_group(&state, id).await?))
}

// ---------- assignments ----------

#[derive(Deserialize)]
pub struct AssignmentInput {
    role_id: Uuid,
    user_id: Option<Uuid>,
    group_id: Option<Uuid>,
    channel_id: Option<Uuid>,
}

pub async fn create_assignment(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(input): Json<AssignmentInput>,
) -> AppResult<(StatusCode, Json<Assignment>)> {
    admin(&user, "user.manage")?;
    if input.user_id.is_some() == input.group_id.is_some() {
        return Err(AppError::Validation("Entweder einen Benutzer oder eine Gruppe angeben".into()));
    }
    require_grantable(&state, &user, input.role_id, input.channel_id).await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "insert into role_assignments (role_id, user_id, group_id, channel_id) values ($1, $2, $3, $4) returning id",
    )
    .bind(input.role_id)
    .bind(input.user_id)
    .bind(input.group_id)
    .bind(input.channel_id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| match AppError::from(e) {
        AppError::Conflict(m) if m.starts_with("Existiert") => AppError::Conflict("Diese Rolle ist hier schon zugewiesen".into()),
        other => other,
    })?;
    audit::record(
        &state.db,
        Some(user.id),
        "assignment.create",
        Some(id.to_string()),
        json!({ "role_id": input.role_id, "user_id": input.user_id, "group_id": input.group_id, "channel_id": input.channel_id }),
    )
    .await;
    let created = assignments(&state).await?.into_iter().find(|a| a.id == id).ok_or(AppError::NotFound)?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_assignment(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    admin(&user, "user.manage")?;
    let row: Option<(Uuid, String, Option<Uuid>, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "select r.id, r.key, ra.channel_id, ra.user_id, ra.group_id
         from role_assignments ra join roles r on r.id = ra.role_id where ra.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (role_id, role_key, channel, subject_user, subject_group) = row.ok_or(AppError::NotFound)?;
    // Taking a role away needs the same rights as handing it out, and the caller must be able to manage the holder.
    require_grantable(&state, &user, role_id, channel).await?;
    if let Some(target) = subject_user {
        require_manageable_user(&state, &user, target).await?;
    }
    if let Some(group) = subject_group {
        require_manageable_group(&state, &user, group).await?;
    }
    // Never remove the last active global admin – that would lock everyone out of the admin UI.
    let mut tx = state.db.begin().await?;
    let admins = lock_admins(&mut tx).await?;
    sqlx::query("delete from role_assignments where id = $1").bind(id).execute(&mut *tx).await?;
    ensure_admin_left(&mut tx, admins).await?;
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "assignment.delete", Some(id.to_string()), json!({ "role": role_key })).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- roles ----------

#[derive(Serialize)]
pub struct PermissionInfo {
    key: &'static str,
    group: &'static str,
    label: &'static str,
}

pub async fn list_permissions(user: CurrentUser) -> AppResult<Json<Vec<PermissionInfo>>> {
    user.require("admin.access")?;
    Ok(Json(PERMISSIONS.iter().map(|(key, group, label)| PermissionInfo { key, group, label }).collect()))
}

async fn load_roles(state: &AppState) -> AppResult<Vec<Role>> {
    let rows: Vec<(Uuid, String, String, bool, i64)> = sqlx::query_as(
        "select r.id, r.key, r.name, r.is_builtin, (select count(*) from role_assignments ra where ra.role_id = r.id)
         from roles r order by r.is_builtin desc, r.name",
    )
    .fetch_all(&state.db)
    .await?;
    let perms: Vec<(Uuid, String)> = sqlx::query_as("select role_id, permission from role_permissions").fetch_all(&state.db).await?;
    let mut by_role: HashMap<Uuid, Vec<String>> = HashMap::new();
    for (role_id, p) in perms {
        by_role.entry(role_id).or_default().push(p);
    }
    let order = |k: &String| PERMISSIONS.iter().position(|(p, _, _)| p == k).unwrap_or(usize::MAX);
    Ok(rows
        .into_iter()
        .map(|(id, key, name, is_builtin, assignment_count)| {
            let mut permissions = if key == ADMIN_ROLE {
                PERMISSIONS.iter().map(|(k, _, _)| (*k).to_owned()).collect()
            } else {
                by_role.remove(&id).unwrap_or_default()
            };
            permissions.sort_by_key(order);
            Role { id, key, name, is_builtin, permissions, assignment_count }
        })
        .collect())
}

pub async fn list_roles(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Role>>> {
    user.require("admin.access")?;
    Ok(Json(load_roles(&state).await?))
}

/// A role may only contain permissions the caller holds globally.
fn require_held(user: &CurrentUser, perms: &[String]) -> AppResult<()> {
    if perms.iter().all(|p| user.grants.has(p)) { Ok(()) } else { Err(AppError::Forbidden) }
}

fn validate_permissions(perms: &[String]) -> AppResult<Vec<String>> {
    let set: HashSet<&String> = perms.iter().collect();
    if let Some(bad) = set.iter().find(|p| !is_permission(p)) {
        return Err(AppError::Validation(format!("Unbekannte Berechtigung: {bad}")));
    }
    Ok(set.into_iter().cloned().collect())
}

#[derive(Deserialize)]
pub struct CreateRole {
    key: String,
    name: String,
    permissions: Vec<String>,
}

pub async fn create_role(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(input): Json<CreateRole>,
) -> AppResult<(StatusCode, Json<Role>)> {
    admin(&user, "role.manage")?;
    let key = input.key.trim().to_lowercase();
    if key.is_empty() || key.len() > 40 || !key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') {
        return Err(AppError::Validation("Schlüssel: nur a–z, 0–9, - und _ (maximal 40 Zeichen)".into()));
    }
    let name = trimmed(&input.name, "Name", 60)?;
    let permissions = validate_permissions(&input.permissions)?;
    require_held(&user, &permissions)?;
    let mut tx = state.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as("insert into roles (key, name) values ($1, $2) returning id")
        .bind(&key)
        .bind(&name)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| match AppError::from(e) {
            AppError::Conflict(_) => AppError::Conflict("Eine Rolle mit diesem Schlüssel gibt es schon".into()),
            other => other,
        })?;
    for p in &permissions {
        sqlx::query("insert into role_permissions (role_id, permission) values ($1, $2)").bind(id).bind(p).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "role.create", Some(key), json!({ "permissions": permissions })).await;
    let role = load_roles(&state).await?.into_iter().find(|r| r.id == id).ok_or(AppError::NotFound)?;
    Ok((StatusCode::CREATED, Json(role)))
}

#[derive(Deserialize)]
pub struct UpdateRole {
    name: Option<String>,
    permissions: Option<Vec<String>>,
}

pub async fn update_role(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateRole>,
) -> AppResult<Json<Role>> {
    admin(&user, "role.manage")?;
    let (key,): (String,) = sqlx::query_as("select key from roles where id = $1").bind(id).fetch_one(&state.db).await?;
    if key == ADMIN_ROLE {
        return Err(AppError::Conflict("Die Admin-Rolle hat immer alle Rechte".into()));
    }
    if !user.grants.global_admin {
        let (holds,): (bool,) = sqlx::query_as(
            "select exists (select 1 from role_assignments ra where ra.role_id = $1
                 and (ra.user_id = $2 or ra.group_id in (select group_id from group_members where user_id = $2)))",
        )
        .bind(id)
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
        if holds {
            return Err(AppError::Forbidden);
        }
    }
    let name = input.name.as_deref().map(|n| trimmed(n, "Name", 60)).transpose()?;
    let permissions = input.permissions.as_deref().map(validate_permissions).transpose()?;
    if let Some(perms) = &permissions {
        require_held(&user, perms)?;
    }
    let mut tx = state.db.begin().await?;
    if let Some(name) = &name {
        sqlx::query("update roles set name = $2 where id = $1").bind(id).bind(name).execute(&mut *tx).await?;
    }
    if let Some(perms) = &permissions {
        sqlx::query("delete from role_permissions where role_id = $1").bind(id).execute(&mut *tx).await?;
        for p in perms {
            sqlx::query("insert into role_permissions (role_id, permission) values ($1, $2)").bind(id).bind(p).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    audit::record(&state.db, Some(user.id), "role.update", Some(key), json!({ "name": name, "permissions": permissions })).await;
    let role = load_roles(&state).await?.into_iter().find(|r| r.id == id).ok_or(AppError::NotFound)?;
    Ok(Json(role))
}

pub async fn delete_role(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    admin(&user, "role.manage")?;
    let (key, builtin): (String, bool) =
        sqlx::query_as("select key, is_builtin from roles where id = $1").bind(id).fetch_one(&state.db).await?;
    if builtin {
        return Err(AppError::Conflict("Eingebaute Rollen können nicht gelöscht werden".into()));
    }
    // Deleting a role strips it from everyone holding it: only allowed for roles the caller could hand out
    // globally, and not for a role the caller holds themself (unless global admin).
    let (_, perms) = crate::rbac::role_permissions(&state.db, id).await?;
    require_held(&user, &perms.into_iter().collect::<Vec<_>>())?;
    if !user.grants.global_admin {
        let (holds,): (bool,) = sqlx::query_as(
            "select exists (select 1 from role_assignments ra where ra.role_id = $1
                 and (ra.user_id = $2 or ra.group_id in (select group_id from group_members where user_id = $2)))",
        )
        .bind(id)
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
        if holds {
            return Err(AppError::Forbidden);
        }
    }
    sqlx::query("delete from roles where id = $1").bind(id).execute(&state.db).await?;
    audit::record(&state.db, Some(user.id), "role.delete", Some(key), json!({})).await;
    Ok(StatusCode::NO_CONTENT)
}
