//! The customer's own orders: checkout, history, detail, cancellation.

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};

use crate::{
    http::{
        controllers::{Id, catalog::product_key},
        middleware::auth::AuthUser,
        requests::{CreateOrderRequest, OrderIndexQuery},
        resources::OrderResource,
    },
    models::order::{Order, OrderFilter, OrderStatus},
    policies::{Permission, can_view_order},
    services::{
        cache,
        orders::{self, Actor, Line, Shipping},
        rate_limiter::OnError,
    },
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        pagination::{Page, Paginated},
        validation::{ValidatedJson, ValidatedQuery},
    },
};

const IDEMPOTENCY_TTL: u64 = 24 * 3600;
const PENDING: &str = "pending";

/// Loads an order with its line items
pub async fn load(state: &AppState, id: i64) -> AppResult<OrderResource> {
    let order = Order::find(&state.db, id).await?.ok_or(AppError::NotFound)?;
    let items = Order::items(&state.db, id).await?;
    Ok(OrderResource { order, items: Some(items) })
}

pub async fn forget_products(state: &AppState, ids: &[i64]) {
    let keys: Vec<String> = ids.iter().map(|id| product_key(*id)).collect();
    state.cache.forget(&keys).await;
}

/// `Idempotency-Key` header: 8..64 chars of [A-Za-z0-9_-]
fn idempotency_key(headers: &HeaderMap) -> AppResult<Option<String>> {
    let Some(raw) = headers.get("idempotency-key") else { return Ok(None) };
    let value = raw.to_str().unwrap_or_default();
    let valid = (8..=64).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !valid {
        return Err(AppError::BadRequest("orders.idempotency_key_invalid".into()));
    }
    Ok(Some(value.to_owned()))
}

pub async fn store(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    ValidatedJson(req): ValidatedJson<CreateOrderRequest>,
) -> AppResult<(StatusCode, Json<OrderResource>)> {
    user.authorize(Permission::OrdersCreate)?;
    state.limiter.hit(&format!("orders:{}", user.id), 10, 60, OnError::Allow).await?;

    // A retried checkout (double click, flaky network) returns the first order, never a second.
    // Redis answers repeats fast; the database (unique key per user) is the guarantee.
    let raw_key = idempotency_key(&headers)?;
    let idem_key = raw_key.as_deref().map(|k| cache::key(format_args!("idem:order:{}:{k}", user.id)));
    if let Some(key) = &idem_key {
        let mut conn = state.cache.conn();
        let claimed: redis::RedisResult<Option<String>> =
            redis::cmd("SET").arg(key).arg(PENDING).arg("NX").arg("EX").arg(IDEMPOTENCY_TTL).query_async(&mut conn).await;
        match claimed {
            Ok(Some(_)) => {}
            Ok(None) => {
                let existing: Option<String> = redis::cmd("GET").arg(key).query_async(&mut conn).await.unwrap_or(None);
                return match existing.and_then(|v| v.parse::<i64>().ok()) {
                    Some(order_id) => Ok((StatusCode::OK, Json(load(&state, order_id).await?))),
                    None => Err(AppError::conflict("orders.in_progress")),
                };
            }
            // Redis down: checkout still works, just without replay protection
            Err(e) => tracing::warn!(error = %e, "idempotency store unavailable"),
        }
    }

    let lines: Vec<Line> = req
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| Line { index, product_id: item.product_id, quantity: item.quantity })
        .collect();
    let shipping = Shipping {
        name: req.shipping_name,
        address: req.shipping_address,
        city: req.shipping_city,
        postal_code: req.shipping_postal_code,
        notes: req.notes,
    };

    let pricing = orders::Pricing { currency: req.currency.as_deref(), expected_rate: req.expected_rate.as_deref() };
    let placed = orders::place(&state, user.id, &lines, &shipping, pricing, raw_key.as_deref()).await;
    let mut conn = state.cache.conn();
    let orders::Placed { order_id, product_ids, replayed } = match placed {
        Ok(v) => v,
        Err(e) => {
            if let Some(key) = &idem_key {
                let _: redis::RedisResult<()> = redis::cmd("DEL").arg(key).query_async(&mut conn).await;
            }
            return Err(e);
        }
    };
    if let Some(key) = &idem_key {
        let _: redis::RedisResult<()> =
            redis::cmd("SET").arg(key).arg(order_id).arg("EX").arg(IDEMPOTENCY_TTL).query_async(&mut conn).await;
    }
    if replayed {
        return Ok((StatusCode::OK, Json(load(&state, order_id).await?)));
    }
    forget_products(&state, &product_ids).await;
    tracing::info!(user_id = user.id, order_id, "order placed");

    Ok((StatusCode::CREATED, Json(load(&state, order_id).await?)))
}

pub async fn index(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedQuery(q): ValidatedQuery<OrderIndexQuery>,
) -> AppResult<Json<Paginated<OrderResource>>> {
    user.authorize(Permission::OrdersViewOwn)?;
    let page = Page::new(q.page, q.per_page);
    let filter = OrderFilter { user_id: Some(user.id), status: q.status, email: None };
    let (orders, total) = Order::paginate(&state.db, &filter, page).await?;
    Ok(Json(Paginated::new(orders, page, total).map(|order| OrderResource { order, items: None })))
}

pub async fn show(State(state): State<AppState>, user: AuthUser, Id(id): Id) -> AppResult<Json<OrderResource>> {
    let resource = load(&state, id).await?;
    can_view_order(&user, resource.order.user_id)?;
    Ok(Json(resource))
}

pub async fn cancel(State(state): State<AppState>, user: AuthUser, Id(id): Id) -> AppResult<Json<OrderResource>> {
    let done = orders::transition(&state, id, OrderStatus::Cancelled, Actor::Customer(user.id)).await?;
    forget_products(&state, &done.restored).await;
    tracing::info!(user_id = user.id, order_id = id, "order cancelled by customer");
    Ok(Json(load(&state, id).await?))
}
