use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Every error a handler can return. The message is German and safe to show to users; internal details are only logged.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Validation(String),
    #[error("Nicht angemeldet")]
    Unauthenticated,
    #[error("E-Mail oder Passwort ist falsch")]
    InvalidCredentials,
    #[error("Dafür fehlt dir die Berechtigung")]
    Forbidden,
    #[error("Nicht gefunden")]
    NotFound,
    #[error("{0}")]
    Conflict(String),
    #[error("Zu viele Fehlversuche – bitte in 15 Minuten erneut versuchen")]
    TooManyAttempts,
    #[error("{0}")]
    Platform(String),
    #[error("Interner Fehler")]
    Internal(String),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn internal(err: impl std::fmt::Display) -> Self {
        AppError::Internal(err.to_string())
    }

    fn parts(&self) -> (StatusCode, &'static str) {
        match self {
            AppError::Validation(_) => (StatusCode::BAD_REQUEST, "validation"),
            AppError::Unauthenticated | AppError::InvalidCredentials => (StatusCode::UNAUTHORIZED, "unauthenticated"),
            AppError::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            AppError::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            AppError::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
            AppError::TooManyAttempts => (StatusCode::TOO_MANY_REQUESTS, "too_many_attempts"),
            AppError::Platform(_) => (StatusCode::BAD_GATEWAY, "platform"),
            AppError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code) = self.parts();
        if let AppError::Internal(detail) = &self {
            tracing::error!(%detail, "internal error");
        }
        (status, Json(json!({ "error": { "code": code, "message": self.to_string() } }))).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(err: sqlx::Error) -> Self {
        match &err {
            sqlx::Error::RowNotFound => AppError::NotFound,
            sqlx::Error::Database(db) if db.is_unique_violation() => AppError::Conflict("Existiert bereits".into()),
            sqlx::Error::Database(db) if db.is_foreign_key_violation() => {
                AppError::Conflict("Wird noch verwendet oder verweist auf etwas, das es nicht gibt".into())
            }
            _ => AppError::Internal(err.to_string()),
        }
    }
}

impl From<object_store::Error> for AppError {
    fn from(err: object_store::Error) -> Self {
        match err {
            object_store::Error::NotFound { .. } => AppError::NotFound,
            other => AppError::Internal(other.to_string()),
        }
    }
}
