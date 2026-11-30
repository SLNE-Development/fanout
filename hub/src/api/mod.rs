pub mod admin;
pub mod analytics;
pub mod abtests;
pub mod assets;
pub mod calendar;
pub mod channels;
pub mod community;
pub mod compare;
pub mod collab;
pub mod comments;
pub mod insights;
pub mod media;
pub mod posts;
pub mod series;
pub mod system;
pub mod templates;
pub mod trends;
pub mod uploads;
pub mod webhooks;

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::auth::CurrentUser;
use crate::error::AppResult;

#[derive(Serialize, Clone, Debug, sqlx::FromRow)]
pub struct UserRef {
    pub id: Uuid,
    pub name: String,
    pub email: String,
}

#[derive(Serialize, Clone, Debug, sqlx::FromRow)]
pub struct ChannelRef {
    pub id: Uuid,
    pub platform: String,
    pub display_name: String,
}

/// Admin endpoints need `admin.access` plus their own permission.
pub fn admin(user: &CurrentUser, permission: &str) -> AppResult<()> {
    user.require("admin.access")?;
    user.require(permission)
}

/// `connected`, `expiring` (< 7 days left and no way to refresh) or `expired`.
pub fn channel_status(
    token_expires_at: Option<DateTime<Utc>>,
    has_refresh: bool,
    refresh_expires_at: Option<DateTime<Utc>>,
) -> &'static str {
    let now = Utc::now();
    let refresh_valid = has_refresh && refresh_expires_at.is_none_or(|t| t > now);
    match token_expires_at {
        _ if refresh_valid => {
            if refresh_expires_at.is_some_and(|t| t - now < chrono::Duration::days(7)) { "expiring" } else { "connected" }
        }
        None => "connected",
        Some(t) if t <= now => "expired",
        Some(t) if t - now < chrono::Duration::days(7) => "expiring",
        Some(_) => "connected",
    }
}

pub fn trimmed(value: &str, field: &str, max: usize) -> AppResult<String> {
    let v = value.trim();
    if v.is_empty() {
        return Err(crate::error::AppError::Validation(format!("{field} darf nicht leer sein")));
    }
    if v.chars().count() > max {
        return Err(crate::error::AppError::Validation(format!("{field} ist zu lang (maximal {max} Zeichen)")));
    }
    Ok(v.to_owned())
}
