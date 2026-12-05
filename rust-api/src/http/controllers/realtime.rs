//! WebSocket entry points: ticket issuance (authenticated HTTP) and the upgrade itself.

use axum::{
    Json,
    extract::{State, WebSocketUpgrade},
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{
    http::{middleware::auth::AuthUser, requests::WebSocketQuery},
    services::{
        rate_limiter::OnError,
        realtime::{self, TICKET_TTL_SECS, connection},
    },
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        i18n::{self, Locale, RequestContext},
        validation::ValidatedQuery,
    },
};

/// Frames are small JSON documents; anything larger is refused by the protocol layer
const MAX_MESSAGE_BYTES: usize = 16 * 1024;

#[derive(Serialize)]
pub struct Ticket {
    pub ticket: String,
    pub expires_in: u64,
}

/// `POST /realtime/ticket`: a single-use, 30-second ticket to open the WebSocket
pub async fn ticket(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<Ticket>> {
    state.limiter.hit(&format!("ws:ticket:{}", user.id), 30, 60, OnError::Allow).await?;
    Ok(Json(Ticket { ticket: realtime::issue_ticket(&state, &user).await?, expires_in: TICKET_TTL_SECS }))
}

/// `GET /ws?ticket=...`: upgrades to a WebSocket for the ticket's user
pub async fn connect(
    State(state): State<AppState>,
    headers: HeaderMap,
    ValidatedQuery(q): ValidatedQuery<WebSocketQuery>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, AppError> {
    // Cross-site WebSocket hijacking guard. Browsers always send Origin on a WebSocket
    // handshake; a missing one is a non-browser client, which still needs a valid ticket.
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
        && !state.config.is_allowed_origin(origin)
    {
        tracing::warn!(%origin, "websocket from a foreign origin refused");
        return Err(AppError::forbidden());
    }

    let (user, stored_locale) = realtime::redeem_ticket(&state, &q.ticket).await?;
    // The SPA's current language (`?lang=`) wins over the stored preference, which may lag.
    // Not Accept-Language: on a WebSocket handshake that is the browser's, not the app's.
    let locale = q.lang.as_deref().and_then(Locale::parse).unwrap_or(stored_locale);

    Ok(upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_failed_upgrade(|e| tracing::debug!(error = %e, "websocket upgrade failed"))
        .on_upgrade(move |socket| {
            let ctx = RequestContext { locale, request_id: None };
            i18n::scope(ctx, connection::run(state, socket, user))
        })
        .into_response())
}
