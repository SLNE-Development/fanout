//! Permissions, roles and how they combine into what a user may do – globally and per channel.

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::error::{AppError, AppResult};

/// Every permission with its group and German label, in display order.
pub const PERMISSIONS: &[(&str, &str, &str)] = &[
    ("post.view", "Posts & Medien", "Posts ansehen"),
    ("post.create", "Posts & Medien", "Posts anlegen & Videos hochladen"),
    ("post.edit.own", "Posts & Medien", "Eigene Entwürfe bearbeiten"),
    ("post.edit.any", "Posts & Medien", "Alle Posts bearbeiten"),
    ("post.submit", "Posts & Medien", "Zur Freigabe einreichen"),
    ("post.approve", "Posts & Medien", "Posts freigeben"),
    ("post.publish", "Posts & Medien", "Planen & veröffentlichen"),
    ("post.visibility", "Posts & Medien", "Sichtbarkeit ändern"),
    ("post.delete", "Posts & Medien", "Posts löschen"),
    ("asset.view", "Asset-Bibliothek", "Assets ansehen & verwenden"),
    ("asset.upload", "Asset-Bibliothek", "Assets hochladen & Ordner anlegen"),
    ("asset.manage", "Asset-Bibliothek", "Fremde Assets verwalten & löschen"),
    ("analytics.view", "Analytics", "Analytics ansehen"),
    ("analytics.export", "Analytics", "Analytics exportieren (CSV)"),
    ("abtest.manage", "Analytics", "Titel- & Thumbnail-Tests starten"),
    ("comment.view", "Community", "Kommentare lesen"),
    ("comment.moderate", "Community", "Kommentare beantworten, ausblenden & erledigen"),
    ("trend.view", "Community", "Trend-Radar ansehen"),
    ("trend.manage", "Community", "Trend-Merklisten pflegen"),
    ("channel.view", "Kanäle", "Kanäle sehen"),
    ("channel.manage", "Kanäle", "Kanäle verbinden & trennen"),
    ("planning.manage", "Planung", "Serien & Kalendertermine verwalten"),
    ("admin.access", "Verwaltung", "Admin-Oberfläche öffnen"),
    ("user.manage", "Verwaltung", "Benutzer & Gruppen verwalten"),
    ("role.manage", "Verwaltung", "Rollen bearbeiten"),
    ("audit.view", "Verwaltung", "Audit-Log & Jobs einsehen"),
    ("integration.manage", "Verwaltung", "Benachrichtigungen (Discord & Slack) verwalten"),
];

pub const ADMIN_ROLE: &str = "admin";

pub fn is_permission(key: &str) -> bool {
    PERMISSIONS.iter().any(|(k, _, _)| *k == key)
}

fn all() -> HashSet<String> {
    PERMISSIONS.iter().map(|(k, _, _)| (*k).to_owned()).collect()
}

/// What one user may do. `global` applies to everything; `scoped` adds permissions for single channels.
#[derive(Clone, Debug, Default)]
pub struct Grants {
    pub global: HashSet<String>,
    pub scoped: HashMap<Uuid, HashSet<String>>,
    /// Holds the `admin` role without a channel restriction (directly or via a group).
    pub global_admin: bool,
    /// Holds the `admin` role on at least one channel only.
    pub scoped_admin: bool,
}

impl Grants {
    /// Builds grants from `(role_key, channel_id, permission)` rows of the user's direct and group assignments.
    pub fn from_rows(rows: impl IntoIterator<Item = (String, Option<Uuid>, Option<String>)>) -> Self {
        let mut grants = Grants::default();
        for (role, channel, permission) in rows {
            let perms: HashSet<String> = if role == ADMIN_ROLE {
                if channel.is_none() {
                    grants.global_admin = true;
                } else {
                    grants.scoped_admin = true;
                }
                all()
            } else {
                permission.into_iter().collect()
            };
            match channel {
                None => grants.global.extend(perms),
                Some(id) => grants.scoped.entry(id).or_default().extend(perms),
            }
        }
        grants
    }

    pub fn has(&self, permission: &str) -> bool {
        self.global.contains(permission)
    }

    pub fn has_on(&self, permission: &str, channel: Uuid) -> bool {
        self.has(permission) || self.scoped.get(&channel).is_some_and(|p| p.contains(permission))
    }

    /// True when the user holds the permission globally or for at least one channel.
    pub fn has_anywhere(&self, permission: &str) -> bool {
        self.has(permission) || self.scoped.values().any(|p| p.contains(permission))
    }

    pub fn require(&self, permission: &str) -> AppResult<()> {
        if self.has(permission) { Ok(()) } else { Err(AppError::Forbidden) }
    }

    pub fn require_on(&self, permission: &str, channel: Uuid) -> AppResult<()> {
        if self.has_on(permission, channel) { Ok(()) } else { Err(AppError::Forbidden) }
    }

    pub fn require_anywhere(&self, permission: &str) -> AppResult<()> {
        if self.has_anywhere(permission) { Ok(()) } else { Err(AppError::Forbidden) }
    }

    /// Effective permissions on one channel, sorted.
    pub fn on_channel(&self, channel: Uuid) -> Vec<String> {
        let mut set = self.global.clone();
        if let Some(scoped) = self.scoped.get(&channel) {
            set.extend(scoped.iter().cloned());
        }
        sorted(set)
    }

    pub fn global_sorted(&self) -> Vec<String> {
        sorted(self.global.clone())
    }

    /// Every permission held anywhere (globally or on any channel).
    pub fn everything(&self) -> HashSet<String> {
        let mut set = self.global.clone();
        for scoped in self.scoped.values() {
            set.extend(scoped.iter().cloned());
        }
        set
    }

    /// True when `perms` are all held on the given scope (`None` = globally).
    pub fn covers(&self, perms: &HashSet<String>, channel: Option<Uuid>) -> bool {
        match channel {
            None => perms.iter().all(|p| self.has(p)),
            Some(c) => perms.iter().all(|p| self.has_on(p, c)),
        }
    }

    /// True when `self` may manage an account (or group) holding `target`: every permission `target` has anywhere
    /// must be one `self` holds globally, and admins can only be managed by global admins.
    pub fn dominates(&self, target: &Grants) -> bool {
        if (target.global_admin || target.scoped_admin) && !self.global_admin {
            return false;
        }
        self.covers(&target.everything(), None)
    }
}

fn sorted(set: HashSet<String>) -> Vec<String> {
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort_by_key(|k| PERMISSIONS.iter().position(|(p, _, _)| p == k).unwrap_or(usize::MAX));
    v
}

/// Permissions a role grants (`admin` → all) and whether it is the admin role.
pub async fn role_permissions<'e, E: sqlx::PgExecutor<'e>>(db: E, role_id: Uuid) -> AppResult<(bool, HashSet<String>)> {
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "select r.key, rp.permission from roles r left join role_permissions rp on rp.role_id = r.id where r.id = $1",
    )
    .bind(role_id)
    .fetch_all(db)
    .await?;
    let Some((key, _)) = rows.first() else {
        return Err(AppError::Validation("Diese Rolle gibt es nicht".into()));
    };
    if key == ADMIN_ROLE {
        return Ok((true, all()));
    }
    Ok((false, rows.into_iter().filter_map(|(_, p)| p).collect()))
}

pub async fn load_grants<'e, E: sqlx::PgExecutor<'e>>(db: E, user_id: Uuid) -> AppResult<Grants> {
    let rows: Vec<(String, Option<Uuid>, Option<String>)> = sqlx::query_as(
        "with assigned as (
             select role_id, channel_id from role_assignments where user_id = $1
             union all
             select ra.role_id, ra.channel_id
             from role_assignments ra join group_members gm on gm.group_id = ra.group_id
             where gm.user_id = $1
         )
         select r.key, a.channel_id, rp.permission
         from assigned a
         join roles r on r.id = a.role_id
         left join role_permissions rp on rp.role_id = r.id",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    Ok(Grants::from_rows(rows))
}

/// What membership in a group grants (only the group's own role assignments).
pub async fn load_group_grants<'e, E: sqlx::PgExecutor<'e>>(db: E, group_id: Uuid) -> AppResult<Grants> {
    let rows: Vec<(String, Option<Uuid>, Option<String>)> = sqlx::query_as(
        "select r.key, ra.channel_id, rp.permission
         from role_assignments ra
         join roles r on r.id = ra.role_id
         left join role_permissions rp on rp.role_id = r.id
         where ra.group_id = $1",
    )
    .bind(group_id)
    .fetch_all(db)
    .await?;
    Ok(Grants::from_rows(rows))
}

/// Number of active users holding the global admin role (directly or via a group).
pub async fn count_active_global_admins<'e, E: sqlx::PgExecutor<'e>>(db: E) -> AppResult<i64> {
    let (count,): (i64,) = sqlx::query_as(
        "select count(*) from users u
         where u.is_active and exists (
             select 1 from role_assignments ra join roles r on r.id = ra.role_id
             where r.key = 'admin' and ra.channel_id is null
               and (ra.user_id = u.id
                    or ra.group_id in (select gm.group_id from group_members gm where gm.user_id = u.id))
         )",
    )
    .fetch_one(db)
    .await?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_gets_everything() {
        let g = Grants::from_rows([("admin".to_owned(), None, None)]);
        assert!(g.has("user.manage") && g.has("post.publish"));
    }

    #[test]
    fn scoped_roles_only_apply_to_their_channel() {
        let tiktok = Uuid::new_v4();
        let youtube = Uuid::new_v4();
        let g = Grants::from_rows([
            ("viewer".to_owned(), None, Some("post.view".to_owned())),
            ("editor".to_owned(), Some(tiktok), Some("post.create".to_owned())),
        ]);
        assert!(g.has("post.view"));
        assert!(!g.has("post.create"));
        assert!(g.has_on("post.create", tiktok));
        assert!(!g.has_on("post.create", youtube));
        assert!(g.has_anywhere("post.create"));
        assert_eq!(g.on_channel(tiktok), vec!["post.view", "post.create"]);
    }

    #[test]
    fn dominance() {
        let admin = Grants::from_rows([("admin".to_owned(), None, None)]);
        let manager = Grants::from_rows([
            ("um".to_owned(), None, Some("user.manage".to_owned())),
            ("um".to_owned(), None, Some("post.view".to_owned())),
        ]);
        let viewer = Grants::from_rows([("viewer".to_owned(), None, Some("post.view".to_owned()))]);
        assert!(admin.global_admin && !manager.global_admin);
        assert!(admin.dominates(&manager) && manager.dominates(&viewer));
        assert!(!manager.dominates(&admin));
        let scoped = Grants::from_rows([("editor".to_owned(), Some(Uuid::new_v4()), Some("post.create".to_owned()))]);
        assert!(!manager.dominates(&scoped) && admin.dominates(&scoped));
    }
}
