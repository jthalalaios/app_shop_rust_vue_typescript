//! Global chat over HTTP: history, the caller's chat status, and moderation.
//! Messages themselves are sent over the WebSocket (`chat.send`).

use axum::{Json, extract::State, http::StatusCode};
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{
    http::{
        controllers::Id,
        middleware::auth::AuthUser,
        requests::{ChatHistoryQuery, MuteRequest},
    },
    models::chat::{ChatMessage, Mute, MuteListItem},
    policies::Permission,
    services::{chat, realtime::presence::PresenceSnapshot},
    state::AppState,
    support::{
        errors::AppResult,
        validation::{ValidatedJson, ValidatedQuery},
    },
};

const DEFAULT_LIMIT: u32 = 50;

#[derive(Serialize)]
pub struct ChatStatus {
    pub muted: bool,
    pub mute_expires_at: Option<DateTime<Utc>>,
    pub mute_reason: Option<String>,
    pub cooldown_seconds: u64,
    pub can_moderate: bool,
}

#[derive(Serialize)]
pub struct ChatHistory {
    /// Chronological (oldest first)
    pub data: Vec<ChatMessage>,
    /// Whether older messages exist (pass the first id as `before`)
    pub has_more: bool,
    pub me: ChatStatus,
}

pub async fn history(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedQuery(q): ValidatedQuery<ChatHistoryQuery>,
) -> AppResult<Json<ChatHistory>> {
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
    // One extra row tells whether there is another page, without a count(*)
    let mut data = ChatMessage::history(&state.db, q.before, i64::from(limit) + 1).await?;
    let has_more = data.len() > limit as usize;
    if has_more {
        data.remove(0);
    }
    let mute = Mute::active_for(&state.db, user.id).await?;
    Ok(Json(ChatHistory {
        data,
        has_more,
        me: ChatStatus {
            muted: mute.is_some(),
            mute_expires_at: mute.as_ref().and_then(|m| m.expires_at),
            mute_reason: mute.and_then(|m| m.reason),
            cooldown_seconds: state.config.chat_cooldown_secs,
            can_moderate: user.role.can(Permission::ChatModerate),
        },
    }))
}

/// Who is online now, grouped into administrators, operators and members. Names and roles only.
pub async fn presence(State(state): State<AppState>, _user: AuthUser) -> AppResult<Json<PresenceSnapshot>> {
    Ok(Json(state.hub.presence().snapshot().await?))
}

pub async fn mutes(State(state): State<AppState>) -> AppResult<Json<Vec<MuteListItem>>> {
    Ok(Json(Mute::list_active(&state.db).await?))
}

pub async fn mute(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedJson(req): ValidatedJson<MuteRequest>,
) -> AppResult<(StatusCode, Json<Mute>)> {
    Ok((StatusCode::CREATED, Json(chat::mute(&state, &user, &req).await?)))
}

pub async fn unmute(State(state): State<AppState>, user: AuthUser, Id(target): Id) -> AppResult<StatusCode> {
    chat::unmute(&state, &user, target).await?;
    Ok(StatusCode::NO_CONTENT)
}
