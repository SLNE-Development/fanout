//! Collaboration features (work package H2): routes, plus the post fields they add (`project`, series, comment
//! counts). `posts.rs` only embeds [`PostCollab`] / [`PostCollabInput`] and calls the helpers here.

use std::collections::HashMap;

use axum::Router;
use axum::routing::{get, patch, post};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{calendar, comments, insights, series, webhooks};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/posts/{id}/comments", get(comments::list).post(comments::create))
        .route("/posts/{id}/comments/{comment_id}", patch(comments::update).delete(comments::delete))
        .route("/posts/{id}/comments/{comment_id}/resolve", post(comments::resolve))
        .route("/series", get(series::list).post(series::create))
        .route("/series/{id}", get(series::get).patch(series::update).delete(series::delete))
        .route("/series/{id}/slots", get(series::slots))
        .route("/calendar", get(calendar::range))
        .route("/calendar/holidays", get(calendar::holidays))
        .route("/calendar/events", post(calendar::create))
        .route("/calendar/events/{id}", patch(calendar::update).delete(calendar::delete))
        .route("/admin/webhooks", get(webhooks::list).post(webhooks::create))
        .route("/admin/webhooks/events", get(webhooks::events))
        .route("/admin/webhooks/{id}", patch(webhooks::update).delete(webhooks::delete))
        .route("/admin/webhooks/{id}/test", post(webhooks::test))
        .route("/admin/webhooks/{id}/deliveries", get(webhooks::deliveries))
        .route("/insights/best-times/{channel_id}", get(insights::best_times))
        .route("/insights/best-times/{channel_id}/next", get(insights::next_slot))
        .route("/insights/hashtags", get(insights::hashtags))
}

/// Additional post fields, flattened into the post JSON.
#[derive(Serialize, Default, Debug)]
pub struct PostCollab {
    pub series_id: Option<Uuid>,
    pub episode: Option<i32>,
    pub comment_count: i64,
    /// Unresolved top-level comments.
    pub open_comment_count: i64,
    pub has_project: bool,
    /// The edit decision list; only in single-post responses (`None` = not loaded, omitted in lists).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<Option<Value>>,
}

#[derive(sqlx::FromRow)]
struct ExtraRow {
    id: Uuid,
    series_id: Option<Uuid>,
    episode: Option<i32>,
    has_project: bool,
    comment_count: i64,
    open_comment_count: i64,
}

/// Series, episode and comment counts of the given posts.
pub async fn extras(db: &sqlx::PgPool, ids: &[Uuid]) -> AppResult<HashMap<Uuid, PostCollab>> {
    let rows: Vec<ExtraRow> = sqlx::query_as(
        "select p.id, p.series_id, p.episode, (p.project is not null) as has_project,
                (select count(*) from post_comments c where c.post_id = p.id) as comment_count,
                (select count(*) from post_comments c where c.post_id = p.id and c.parent_id is null and c.resolved_at is null)
                  as open_comment_count
         from posts p where p.id = any($1)",
    )
    .bind(ids)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let extra = PostCollab {
                series_id: r.series_id,
                episode: r.episode,
                comment_count: r.comment_count,
                open_comment_count: r.open_comment_count,
                has_project: r.has_project,
                project: None,
            };
            (r.id, extra)
        })
        .collect())
}

pub async fn project(db: &sqlx::PgPool, post_id: Uuid) -> AppResult<Option<Value>> {
    let row: Option<(Option<Value>,)> = sqlx::query_as("select project from posts where id = $1").bind(post_id).fetch_optional(db).await?;
    Ok(row.and_then(|(p,)| p))
}

/// Writable post fields of this module (absent = unchanged, `null` = cleared).
#[derive(Deserialize, Default, Debug)]
pub struct PostCollabInput {
    #[serde(default, deserialize_with = "double_option")]
    pub project: Option<Option<Value>>,
    #[serde(default, deserialize_with = "double_option")]
    pub series_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "double_option")]
    pub episode: Option<Option<i32>>,
}

fn double_option<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

pub const MAX_PROJECT_BYTES: usize = 512 * 1024;

pub fn validate_project(project: &Value) -> AppResult<()> {
    let Some(obj) = project.as_object() else {
        return Err(AppError::Validation("Das Projekt muss ein Objekt sein".into()));
    };
    match obj.get("version").and_then(Value::as_u64) {
        Some(v) if v <= 1 => {}
        Some(_) => return Err(AppError::Validation("Diese Projektversion kennt der Hub noch nicht – bitte Fanout aktualisieren".into())),
        None => return Err(AppError::Validation("Dem Projekt fehlt die Versionsnummer".into())),
    }
    let size = serde_json::to_vec(project).map_err(AppError::internal)?.len();
    if size > MAX_PROJECT_BYTES {
        return Err(AppError::Validation("Das Projekt ist zu groß (höchstens 512 KB)".into()));
    }
    Ok(())
}

impl PostCollabInput {
    pub fn is_empty(&self) -> bool {
        self.project.is_none() && self.series_id.is_none() && self.episode.is_none()
    }

    /// Checks the values before the post is written. Edit rights on the post are checked by the caller
    /// (`posts::create` / `posts::update`); assigning a series also needs that the caller can see it.
    pub async fn validate(&self, state: &AppState, user: &CurrentUser) -> AppResult<()> {
        if let Some(Some(p)) = &self.project {
            validate_project(p)?;
        }
        if let Some(Some(e)) = self.episode
            && !(1..=100_000).contains(&e)
        {
            return Err(AppError::Validation("Die Folgennummer muss zwischen 1 und 100.000 liegen".into()));
        }
        if let Some(Some(s)) = self.series_id
            && !series::can_see(state, user, s).await?
        {
            return Err(AppError::Validation("Diese Serie gibt es nicht".into()));
        }
        Ok(())
    }

    /// Writes the fields inside the post's transaction.
    pub async fn apply(&self, tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, post_id: Uuid) -> AppResult<()> {
        if self.is_empty() {
            return Ok(());
        }
        sqlx::query(
            "update posts set
               project = case when $2 then $3 else project end,
               series_id = case when $4 then $5 else series_id end,
               episode = case when $6 then $7 else episode end
             where id = $1",
        )
        .bind(post_id)
        .bind(self.project.is_some())
        .bind(self.project.clone().flatten())
        .bind(self.series_id.is_some())
        .bind(self.series_id.flatten())
        .bind(self.episode.is_some())
        .bind(self.episode.flatten())
        .execute(&mut **tx)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn project_needs_object_with_known_version() {
        assert!(validate_project(&json!({ "version": 1, "video": [] })).is_ok());
        assert!(validate_project(&json!({ "version": 2 })).is_err());
        assert!(validate_project(&json!({ "video": [] })).is_err());
        assert!(validate_project(&json!([1])).is_err());
        let big = "x".repeat(MAX_PROJECT_BYTES);
        assert!(validate_project(&json!({ "version": 1, "pad": big })).is_err());
    }

    #[test]
    fn absent_and_null_differ() {
        let i: PostCollabInput = serde_json::from_value(json!({ "series_id": null })).unwrap();
        assert_eq!(i.series_id, Some(None));
        assert!(i.project.is_none());
    }
}
