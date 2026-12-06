//! Back office: every order (`orders.view_all`) and status changes (`orders.update_status`).

use axum::{Json, extract::State};

use crate::{
    http::{
        controllers::{
            Id,
            orders::{forget_products, load},
        },
        middleware::auth::AuthUser,
        requests::{OrderIndexQuery, UpdateOrderStatusRequest},
        resources::OrderResource,
    },
    models::order::{Order, OrderFilter},
    services::orders::{self, Actor},
    state::AppState,
    support::{
        errors::AppResult,
        pagination::{Page, Paginated},
        validation::{ValidatedJson, ValidatedQuery},
    },
};

pub async fn index(
    State(state): State<AppState>,
    ValidatedQuery(q): ValidatedQuery<OrderIndexQuery>,
) -> AppResult<Json<Paginated<OrderResource>>> {
    let page = Page::new(q.page, q.per_page);
    let filter = OrderFilter { user_id: None, status: q.status, email: q.email };
    let (orders, total) = Order::paginate(&state.db, &filter, page).await?;
    Ok(Json(Paginated::new(orders, page, total).map(|order| OrderResource { order, items: None })))
}

pub async fn show(State(state): State<AppState>, Id(id): Id) -> AppResult<Json<OrderResource>> {
    Ok(Json(load(&state, id).await?))
}

pub async fn update_status(
    State(state): State<AppState>,
    user: AuthUser,
    Id(id): Id,
    ValidatedJson(req): ValidatedJson<UpdateOrderStatusRequest>,
) -> AppResult<Json<OrderResource>> {
    let done = orders::transition(&state, id, req.status, Actor::Staff).await?;
    forget_products(&state, &done.restored).await;
    tracing::info!(user_id = user.id, order_id = id, status = req.status.as_str(), "order status changed");
    Ok(Json(load(&state, id).await?))
}
