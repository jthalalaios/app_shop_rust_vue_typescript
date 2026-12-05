//! Order support conversations over HTTP: open, list, read, accept, close.
//! Messages are sent over the WebSocket (`support.send`).

use axum::{Json, extract::State, http::StatusCode};
use serde::Serialize;

use crate::{
    http::{
        controllers::Id,
        middleware::auth::AuthUser,
        requests::{OpenSupportRequest, SupportIndexQuery},
    },
    models::support::{Conversation, ConversationFilter, ConversationStatus, SupportMessage, SupportScope},
    policies::Permission,
    services::support::{self, HISTORY_LIMIT},
    state::AppState,
    support::{
        errors::AppResult,
        pagination::{Page, Paginated},
        validation::{ValidatedJson, ValidatedQuery},
    },
};

#[derive(Serialize)]
pub struct ConversationResource {
    #[serde(flatten)]
    pub conversation: Conversation,
    pub messages: Vec<SupportMessage>,
}

async fn with_messages(state: &AppState, conversation: Conversation) -> AppResult<ConversationResource> {
    let messages = SupportMessage::list(&state.db, conversation.id, HISTORY_LIMIT).await?;
    Ok(ConversationResource { conversation, messages })
}

pub async fn store(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedJson(req): ValidatedJson<OpenSupportRequest>,
) -> AppResult<(StatusCode, Json<ConversationResource>)> {
    let (conversation, created) = support::open(&state, &user, &req).await?;
    let status = if created { StatusCode::CREATED } else { StatusCode::OK };
    Ok((status, Json(with_messages(&state, conversation).await?)))
}

pub async fn index(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedQuery(q): ValidatedQuery<SupportIndexQuery>,
) -> AppResult<Json<Paginated<Conversation>>> {
    let page = Page::new(q.page, q.per_page);
    let staff = user.role.can(Permission::SupportManage);
    // Customers only ever see their own conversations, whatever they ask for
    let scope = if staff { q.scope.unwrap_or(SupportScope::All) } else { SupportScope::Own };
    let filter = match scope {
        SupportScope::Own => ConversationFilter { customer_id: Some(user.id), status: q.status, ..Default::default() },
        SupportScope::Queue => ConversationFilter { status: Some(ConversationStatus::Waiting), ..Default::default() },
        SupportScope::Mine => ConversationFilter { operator_id: Some(user.id), status: q.status, ..Default::default() },
        SupportScope::All => ConversationFilter { status: q.status, ..Default::default() },
    };
    let (rows, total) = Conversation::paginate(&state.db, &filter, page).await?;
    Ok(Json(Paginated::new(rows, page, total)))
}

pub async fn show(State(state): State<AppState>, user: AuthUser, Id(id): Id) -> AppResult<Json<ConversationResource>> {
    let conversation = support::find_visible(&state, &user, id).await?;
    Ok(Json(with_messages(&state, conversation).await?))
}

pub async fn accept(State(state): State<AppState>, user: AuthUser, Id(id): Id) -> AppResult<Json<ConversationResource>> {
    let conversation = support::accept(&state, &user, id).await?;
    Ok(Json(with_messages(&state, conversation).await?))
}

pub async fn close(State(state): State<AppState>, user: AuthUser, Id(id): Id) -> AppResult<Json<Conversation>> {
    Ok(Json(support::close(&state, &user, id).await?))
}
