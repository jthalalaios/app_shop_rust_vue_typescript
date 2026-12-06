//! Payments: the customer pays an order, the provider calls back (webhook), staff look on.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::Serialize;

use crate::{
    http::{
        controllers::Id,
        middleware::auth::AuthUser,
        requests::{PaymentIndexQuery, is_provider_name},
        resources::PaymentResource,
    },
    models::{
        order::Order,
        payment::{Payment, PaymentFilter},
    },
    policies::{Permission, can_view_order},
    services::{payments, rate_limiter::OnError},
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        pagination::{Page, Paginated},
        validation::ValidatedQuery,
    },
};

/// Webhook bodies are bigger than API requests (a full PaymentIntent with its charge)
pub const WEBHOOK_MAX_BODY_BYTES: usize = 256 * 1024;

/// `POST /orders/{id}/payment`: start paying the order, or resume its payment. Idempotent:
/// 201 with a new payment, 200 with the existing one (refreshed from the provider).
pub async fn store(
    State(state): State<AppState>,
    user: AuthUser,
    Id(order_id): Id,
) -> AppResult<(StatusCode, Json<PaymentResource>)> {
    user.authorize(Permission::OrdersCreate)?;
    // Each call may reach the provider: bounded per account
    state.limiter.hit(&format!("payments:{}", user.id), 20, 60, OnError::Allow).await?;

    let started = payments::start(&state, &user, order_id).await?;
    let status = if started.created { StatusCode::CREATED } else { StatusCode::OK };
    tracing::info!(
        user_id = user.id,
        order_id,
        payment_id = started.payment.id,
        status = %started.payment.status,
        created = started.created,
        "payment started"
    );
    Ok((status, Json(PaymentResource { payment: started.payment, client_secret: started.client_secret })))
}

/// `GET /orders/{id}/payment`: the order's latest payment (owner or staff)
pub async fn show(State(state): State<AppState>, user: AuthUser, Id(order_id): Id) -> AppResult<Json<PaymentResource>> {
    let order = Order::find(&state.db, order_id).await?.ok_or(AppError::NotFound)?;
    can_view_order(&user, order.user_id)?;
    let payment = Payment::latest_for_order(&state.db, order_id).await?.ok_or(AppError::NotFound)?;
    Ok(Json(PaymentResource { payment, client_secret: None }))
}

#[derive(Serialize)]
pub struct Received {
    received: bool,
}

/// `POST /payments/webhooks/{provider}`: public, authenticated by the provider's signature over
/// the raw body (which is why it is taken as bytes, never re-serialised)
pub async fn webhook(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> AppResult<Json<Received>> {
    // Only the configured provider has an endpoint; anything else does not exist
    let gateway =
        state.payments.as_ref().filter(|g| is_provider_name(&provider) && g.name() == provider).ok_or(AppError::NotFound)?;
    payments::handle_webhook(&state, gateway, &headers, &body).await?;
    Ok(Json(Received { received: true }))
}

/// `GET /admin/payments`: every payment, newest first, filterable
pub async fn admin_index(
    State(state): State<AppState>,
    ValidatedQuery(q): ValidatedQuery<PaymentIndexQuery>,
) -> AppResult<Json<Paginated<PaymentResource>>> {
    let page = Page::new(q.page, q.per_page);
    let filter = PaymentFilter {
        status: q.status,
        provider: q.provider,
        order_id: q.order_id,
        user_id: q.user_id,
        refund_due: q.refund_due,
    };
    let (list, total) = Payment::paginate(&state.db, &filter, page).await?;
    Ok(Json(Paginated::new(list, page, total).map(|payment| PaymentResource { payment, client_secret: None })))
}

/// `POST /admin/payments/{id}/sync`: read the payment from the provider now and settle it
/// (refund owed, cancellation), instead of waiting for the webhook or the reconciler
pub async fn admin_sync(State(state): State<AppState>, user: AuthUser, Id(id): Id) -> AppResult<Json<PaymentResource>> {
    let gateway = payments::gateway(&state)?;
    let payment = Payment::find(&state.db, id).await?.ok_or(AppError::NotFound)?;
    let (payment, _) = payments::reconcile(&state, gateway, payment).await?;
    tracing::info!(user_id = user.id, payment_id = id, status = %payment.status, "payment synchronised by staff");
    Ok(Json(PaymentResource { payment, client_secret: None }))
}
