//! Order support conversations: a customer opens one about their order, it waits in the staff
//! queue (every online operator is notified live), one operator accepts it, and both talk over
//! the WebSocket until either closes it.

use crate::{
    http::{middleware::auth::AuthUser, requests::OpenSupportRequest},
    models::support::{Conversation, Opened, SupportMessage},
    policies::{Permission, Role},
    services::{
        rate_limiter::OnError,
        realtime::events::{Event, Topic},
    },
    state::AppState,
    support::{
        db,
        errors::{AppError, AppResult},
    },
};

/// Messages returned with a conversation (older ones are rarely needed in a support chat)
pub const HISTORY_LIMIT: i64 = 200;

fn is_staff(user: &AuthUser) -> bool {
    user.role.can(Permission::SupportManage)
}

/// Customers see their own conversations, staff see all. 404 otherwise (never confirm ids).
pub fn authorize_view(user: &AuthUser, conversation: &Conversation) -> AppResult<()> {
    if conversation.customer_id == user.id || is_staff(user) { Ok(()) } else { Err(AppError::NotFound) }
}

pub async fn find_visible(state: &AppState, user: &AuthUser, id: i64) -> AppResult<Conversation> {
    let conversation = Conversation::find(&state.db, id).await?.ok_or(AppError::NotFound)?;
    authorize_view(user, &conversation)?;
    Ok(conversation)
}

/// Opens a conversation about one of the caller's orders. Returns it and whether it is new
/// (an order with an open conversation continues that one).
pub async fn open(state: &AppState, user: &AuthUser, req: &OpenSupportRequest) -> AppResult<(Conversation, bool)> {
    user.authorize(Permission::SupportCreate)?;
    state.limiter.hit(&format!("support:open:{}", user.id), 10, 3600, OnError::Allow).await?;

    // Only the order's owner may ask about it; any other id reads as "no such order"
    let owner: Option<i64> =
        sqlx::query_scalar("SELECT user_id FROM orders WHERE id = $1").bind(req.order_id).fetch_optional(&state.db).await?;
    if owner != Some(user.id) {
        return Err(AppError::field("order_id", "support.order_not_found"));
    }

    let mut tx = db::begin(&state.db).await?;
    let opened = Conversation::open(&mut tx, req.order_id, user.id, &req.message).await?;
    tx.commit().await?;

    match opened {
        Opened::Created(conversation) => {
            state.hub.publish(&Topic::Staff, &Event::SupportRequested(conversation.clone())).await;
            tracing::info!(user_id = user.id, conversation_id = conversation.id, order_id = req.order_id, "support requested");
            Ok((conversation, true))
        }
        Opened::Existing(conversation) => Ok((conversation, false)),
    }
}

/// An operator takes a waiting conversation. Exactly one of several concurrent accepts wins.
pub async fn accept(state: &AppState, user: &AuthUser, id: i64) -> AppResult<Conversation> {
    user.authorize(Permission::SupportManage)?;
    if Conversation::accept(&state.db, id, user.id).await?.is_none() {
        let current = Conversation::find(&state.db, id).await?.ok_or(AppError::NotFound)?;
        return Err(if current.customer_id == user.id {
            AppError::conflict("support.own_conversation")
        } else if current.is_closed() {
            AppError::conflict("support.closed")
        } else {
            AppError::conflict("support.already_accepted")
        });
    }
    let conversation = Conversation::find(&state.db, id).await?.ok_or(AppError::NotFound)?;
    let event = Event::SupportAccepted(conversation.clone());
    // The queue (other operators drop it) and the conversation (the waiting customer)
    state.hub.publish(&Topic::Staff, &event).await;
    state.hub.publish(&Topic::Support(id), &event).await;
    tracing::info!(operator_id = user.id, conversation_id = id, "support accepted");
    Ok(conversation)
}

/// The customer, the accepting operator or an administrator may close it
pub async fn close(state: &AppState, user: &AuthUser, id: i64) -> AppResult<Conversation> {
    let conversation = find_visible(state, user, id).await?;
    let may_close = conversation.customer_id == user.id || conversation.operator_id == Some(user.id) || user.role == Role::Admin;
    if !may_close {
        return Err(AppError::forbidden());
    }
    if Conversation::close(&state.db, id, user.id).await?.is_none() {
        return Err(AppError::conflict("support.closed"));
    }
    let conversation = Conversation::find(&state.db, id).await?.ok_or(AppError::NotFound)?;
    let event = Event::SupportClosed(conversation.clone());
    state.hub.publish(&Topic::Support(id), &event).await;
    state.hub.publish(&Topic::Staff, &event).await;
    tracing::info!(user_id = user.id, conversation_id = id, "support closed");
    Ok(conversation)
}

/// Sends a message in a conversation the caller takes part in, and broadcasts it
pub async fn send(state: &AppState, user: &AuthUser, conversation_id: i64, body: &str) -> AppResult<SupportMessage> {
    state.limiter.hit(&format!("support:send:{}", user.id), 30, 60, OnError::Allow).await?;

    let mut tx = db::begin(&state.db).await?;
    let created = SupportMessage::create(&mut tx, conversation_id, user.id, body).await?;
    let Some(message) = created else {
        drop(tx);
        // Explain why: unknown / not mine (404), closed, or waiting for an operator
        let conversation = find_visible(state, user, conversation_id).await?;
        return Err(if conversation.is_closed() {
            AppError::conflict("support.closed")
        } else if conversation.customer_id != user.id && conversation.operator_id != Some(user.id) {
            AppError::Forbidden("support.not_assigned".into())
        } else {
            AppError::conflict("support.not_active")
        });
    };
    tx.commit().await?;

    state.hub.publish(&Topic::Support(conversation_id), &Event::SupportMessage(message.clone())).await;
    Ok(message)
}
