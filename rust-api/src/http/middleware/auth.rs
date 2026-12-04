//! `auth:api` and `can:<permission>` middleware.
//!
//! `authenticate` resolves the bearer token once and stores the user in the request
//! extensions; `require_permission` gates whole route groups; handlers take `AuthUser`.

use axum::{
    extract::{FromRequestParts, Request, State},
    http::{header, request::Parts},
    middleware::Next,
    response::Response,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    policies::{Permission, Role},
    services::auth,
    state::AppState,
    support::errors::{AppError, AppResult},
};

/// The authenticated caller. Also the cached identity, so it holds nothing secret.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthUser {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub role: Role,
    pub token_id: i64,
    pub expires_at: DateTime<Utc>,
}

impl AuthUser {
    pub fn authorize(&self, permission: Permission) -> AppResult<()> {
        if self.role.can(permission) { Ok(()) } else { Err(forbidden()) }
    }
}

fn forbidden() -> AppError {
    AppError::Forbidden("This action is unauthorized.")
}

/// Extracts `<token>` from `Authorization: Bearer <token>` (scheme is case-insensitive)
fn bearer_token(req: &Request) -> Option<&str> {
    let value = req.headers().get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim()).filter(|t| !t.is_empty())
}

pub async fn authenticate(State(state): State<AppState>, mut req: Request, next: Next) -> Result<Response, AppError> {
    let token = bearer_token(&req).ok_or(AppError::Unauthenticated)?;
    let user = auth::resolve(&state, token).await?;
    req.extensions_mut().insert(user);
    Ok(next.run(req).await)
}

pub async fn require_permission(State(permission): State<Permission>, req: Request, next: Next) -> Result<Response, AppError> {
    let user = req.extensions().get::<AuthUser>().ok_or(AppError::Unauthenticated)?;
    if !user.role.can(permission) {
        tracing::info!(user_id = user.id, ?permission, "permission denied");
        return Err(forbidden());
    }
    Ok(next.run(req).await)
}

impl<S: Send + Sync> FromRequestParts<S> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        // Only present behind `authenticate`; a handler outside it can never see a user
        parts.extensions.get::<AuthUser>().cloned().ok_or(AppError::Unauthenticated)
    }
}
