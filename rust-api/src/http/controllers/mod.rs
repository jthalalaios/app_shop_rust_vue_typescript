pub mod admin;
pub mod auth;
pub mod catalog;
pub mod chat;
pub mod currencies;
pub mod health;
pub mod meta;
pub mod oauth;
pub mod orders;
pub mod payments;
pub mod realtime;
pub mod support;

use axum::{
    extract::{FromRequestParts, Path},
    http::request::Parts,
};

use crate::support::errors::AppError;

/// A positive `{id}` route parameter; anything else is a JSON 404 (not axum's plain-text 400)
pub struct Id(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for Id {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Path::<i64>::from_request_parts(parts, state).await {
            Ok(Path(id)) if id > 0 => Ok(Id(id)),
            _ => Err(AppError::NotFound),
        }
    }
}
