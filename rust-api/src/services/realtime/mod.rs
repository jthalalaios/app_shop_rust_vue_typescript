//! Realtime: WebSocket connections, the cross-replica event bus and connection tickets.
//!
//! Browsers cannot set an `Authorization` header on a WebSocket, and a bearer token in the
//! URL would end up in proxy logs. So the SPA first trades its bearer token for a ticket
//! (`POST /realtime/ticket`): random, single use, valid for 30 seconds, stored only as a hash.

pub mod connection;
pub mod events;
pub mod hub;
pub mod presence;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    http::middleware::auth::AuthUser,
    policies::Role,
    services::{cache, tokens},
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        i18n::{Locale, Msg},
    },
};

pub const TICKET_TTL_SECS: u64 = 30;

#[derive(Serialize, Deserialize)]
struct TicketClaims {
    user_id: i64,
    token_id: i64,
}

fn ticket_key(ticket: &str) -> String {
    cache::key(format_args!("ws:ticket:{}", hex::encode(Sha256::digest(ticket.as_bytes()))))
}

pub async fn issue_ticket(state: &AppState, user: &AuthUser) -> AppResult<String> {
    let ticket = tokens::generate()?.plain;
    let claims = serde_json::to_string(&TicketClaims { user_id: user.id, token_id: user.token_id })
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut conn = state.cache.conn();
    redis::cmd("SET")
        .arg(ticket_key(&ticket))
        .arg(claims)
        .arg("EX")
        .arg(TICKET_TTL_SECS)
        .query_async::<()>(&mut conn)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "websocket ticket store unavailable");
            AppError::Unavailable
        })?;
    Ok(ticket)
}

#[derive(sqlx::FromRow)]
struct TicketIdentity {
    token_id: i64,
    expires_at: DateTime<Utc>,
    user_id: i64,
    name: String,
    email: String,
    role: String,
    locale: String,
}

/// Redeems a ticket (once) and re-checks the session behind it against the database:
/// a ticket outlives neither its token nor the account's active status.
pub async fn redeem_ticket(state: &AppState, ticket: &str) -> AppResult<(AuthUser, Locale)> {
    let invalid = || AppError::BadRequest(Msg::new("realtime.ticket_invalid"));
    let mut conn = state.cache.conn();
    let claims: Option<String> = redis::cmd("GETDEL").arg(ticket_key(ticket)).query_async(&mut conn).await.map_err(|e| {
        tracing::error!(error = %e, "websocket ticket store unavailable");
        AppError::Unavailable
    })?;
    let claims: TicketClaims = claims.and_then(|c| serde_json::from_str(&c).ok()).ok_or_else(invalid)?;

    let row: Option<TicketIdentity> = sqlx::query_as(
        "SELECT t.id AS token_id, t.expires_at, u.id AS user_id, u.name, u.email, u.role, u.locale
         FROM personal_access_tokens t JOIN users u ON u.id = t.user_id
         WHERE t.id = $1 AND t.user_id = $2 AND t.expires_at > now() AND u.is_active",
    )
    .bind(claims.token_id)
    .bind(claims.user_id)
    .fetch_optional(&state.db)
    .await?;
    let row = row.ok_or(AppError::Unauthenticated)?;
    Ok((
        AuthUser {
            id: row.user_id,
            name: row.name,
            email: row.email,
            role: Role::parse(&row.role).unwrap_or(Role::User),
            token_id: row.token_id,
            expires_at: row.expires_at,
        },
        Locale::parse(&row.locale).unwrap_or_default(),
    ))
}
