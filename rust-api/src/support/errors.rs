//! One error type for every handler and WebSocket frame. Responses follow Laravel's JSON shape,
//! localised, plus a stable machine-readable `code`:
//!
//! ```json
//! {"message": "…", "code": "validation.failed", "errors": {"field": ["…"]}, "request_id": "…"}
//! ```
//!
//! Internal details are logged, never returned; 5xx bodies carry the request id so a user can
//! quote it to support and an operator can find the matching log line.

use std::collections::BTreeMap;

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;

use super::i18n::{self, Msg};

pub type FieldErrors = BTreeMap<String, Vec<Msg>>;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("validation failed")]
    Validation(FieldErrors),
    #[error("bad request: {0:?}")]
    BadRequest(Msg),
    #[error("unauthenticated")]
    Unauthenticated,
    #[error("invalid credentials")]
    InvalidCredentials,
    #[error("forbidden: {0:?}")]
    Forbidden(Msg),
    #[error("not found")]
    NotFound,
    #[error("conflict: {0:?}")]
    Conflict(Msg),
    #[error("too many requests")]
    TooManyRequests { retry_after: u64, message: Option<Msg> },
    /// Lock timeout, deadlock or serialization failure: safe to retry the whole operation
    #[error("transient database conflict")]
    Busy,
    /// A third party (Google, the exchange rate provider) failed
    #[error("upstream failure: {0:?}")]
    Upstream(Msg),
    #[error("service unavailable")]
    Unavailable,
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

/// Postgres SQLSTATEs the application reacts to
pub mod sqlstate {
    pub const SERIALIZATION_FAILURE: &str = "40001";
    pub const DEADLOCK_DETECTED: &str = "40P01";
    pub const LOCK_NOT_AVAILABLE: &str = "55P03";
    pub const QUERY_CANCELED: &str = "57014";
    pub const CHECK_VIOLATION: &str = "23514";
}

/// Rendered error, shared by HTTP responses and WebSocket error frames
#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub message: String,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

impl AppError {
    /// A single field error, e.g. `AppError::field("email", "auth.email_taken")`
    pub fn field(field: &str, message: impl Into<Msg>) -> Self {
        let mut errors = FieldErrors::new();
        errors.insert(field.to_owned(), vec![message.into()]);
        AppError::Validation(errors)
    }

    pub fn forbidden() -> Self {
        AppError::Forbidden(Msg::new("errors.forbidden"))
    }

    pub fn conflict(key: &'static str) -> Self {
        AppError::Conflict(Msg::new(key))
    }

    pub fn status(&self) -> StatusCode {
        match self {
            AppError::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
            AppError::Unauthenticated | AppError::InvalidCredentials => StatusCode::UNAUTHORIZED,
            AppError::Forbidden(_) => StatusCode::FORBIDDEN,
            AppError::NotFound => StatusCode::NOT_FOUND,
            AppError::Conflict(_) => StatusCode::CONFLICT,
            AppError::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
            AppError::Upstream(_) => StatusCode::BAD_GATEWAY,
            AppError::Busy | AppError::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn message(&self) -> Msg {
        match self {
            AppError::Validation(_) => Msg::new("validation.failed"),
            AppError::BadRequest(m) | AppError::Forbidden(m) | AppError::Conflict(m) | AppError::Upstream(m) => m.clone(),
            AppError::Unauthenticated => Msg::new("errors.unauthenticated"),
            AppError::InvalidCredentials => Msg::new("auth.failed"),
            AppError::NotFound => Msg::new("errors.not_found"),
            AppError::TooManyRequests { message, .. } => message.clone().unwrap_or_else(|| Msg::new("errors.too_many_requests")),
            AppError::Busy => Msg::new("errors.busy"),
            AppError::Unavailable => Msg::new("errors.unavailable"),
            AppError::Internal(_) => Msg::new("errors.server"),
        }
    }

    /// Localised body in the current request's language; logs internal errors once
    pub fn body(&self) -> ErrorBody {
        let locale = i18n::locale();
        if let AppError::Internal(err) = self {
            tracing::error!(error = ?err, "internal error");
        }
        let message = self.message();
        let errors = match self {
            AppError::Validation(fields) => Some(
                fields.iter().map(|(field, list)| (field.clone(), list.iter().map(|m| m.render(locale)).collect())).collect(),
            ),
            _ => None,
        };
        ErrorBody {
            message: message.render(locale),
            code: message.key.into_owned(),
            errors,
            retry_after: match self {
                AppError::TooManyRequests { retry_after, .. } => Some((*retry_after).max(1)),
                AppError::Busy => Some(1),
                _ => None,
            },
            request_id: if self.status().is_server_error() { i18n::request_id() } else { None },
        }
    }
}

impl From<sqlx::Error> for AppError {
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => AppError::NotFound,
            sqlx::Error::PoolTimedOut => {
                tracing::error!("database pool exhausted");
                AppError::Unavailable
            }
            sqlx::Error::Database(ref db)
                if matches!(
                    db.code().as_deref(),
                    Some(
                        sqlstate::SERIALIZATION_FAILURE
                            | sqlstate::DEADLOCK_DETECTED
                            | sqlstate::LOCK_NOT_AVAILABLE
                            | sqlstate::QUERY_CANCELED
                    )
                ) =>
            {
                tracing::warn!(code = ?db.code(), error = %db, "transient database conflict");
                AppError::Busy
            }
            other => AppError::Internal(other.into()),
        }
    }
}

impl From<redis::RedisError> for AppError {
    fn from(err: redis::RedisError) -> Self {
        AppError::Internal(err.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status();
        let body = self.body();
        let mut response = (status, Json(body)).into_response();
        match self {
            AppError::Unauthenticated | AppError::InvalidCredentials => {
                response.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
            }
            AppError::TooManyRequests { retry_after, .. } => {
                if let Ok(v) = HeaderValue::from_str(&retry_after.max(1).to_string()) {
                    response.headers_mut().insert(header::RETRY_AFTER, v);
                }
            }
            AppError::Busy => {
                response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
            }
            _ => {}
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::i18n::{Locale, RequestContext, scope};

    #[tokio::test]
    async fn bodies_are_localised_and_coded() {
        let ctx = RequestContext { locale: Locale::El, request_id: Some("abc".into()) };
        let body = scope(ctx, async { AppError::field("email", "auth.email_taken").body() }).await;
        assert_eq!(body.code, "validation.failed");
        assert_ne!(body.message, "validation.failed", "message must be translated");
        assert!(body.request_id.is_none(), "4xx bodies carry no request id");
        let errors = body.errors.unwrap();
        assert_ne!(errors["email"][0], "auth.email_taken");

        let ctx = RequestContext { locale: Locale::En, request_id: Some("abc".into()) };
        let body = scope(ctx, async { AppError::Internal(anyhow::anyhow!("boom")).body() }).await;
        assert_eq!(body.request_id.as_deref(), Some("abc"));
        assert!(!body.message.contains("boom"), "internals never leak");
    }
}
