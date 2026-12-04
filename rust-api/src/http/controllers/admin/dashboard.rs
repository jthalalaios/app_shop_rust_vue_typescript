//! Back office dashboard (`dashboard.view`). Aggregates over large tables: cached briefly.

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::{services::cache, state::AppState, support::errors::AppResult};

const TTL: u64 = 30;

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct Stats {
    pub users_total: i64,
    pub users_new_7d: i64,
    pub products_total: i64,
    pub products_active: i64,
    pub products_low_stock: i64,
    pub orders_total: i64,
    pub orders_pending: i64,
    pub orders_paid: i64,
    pub orders_shipped: i64,
    pub orders_delivered: i64,
    pub orders_cancelled: i64,
    pub revenue_cents: i64,
}

pub async fn stats(State(state): State<AppState>) -> AppResult<Json<Stats>> {
    let key = cache::key(format_args!("dashboard:stats"));
    if let Some(hit) = state.cache.get_json::<Stats>(&key).await {
        return Ok(Json(hit));
    }
    let stats: Stats = sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM users) AS users_total,
            (SELECT count(*) FROM users WHERE created_at > now() - interval '7 days') AS users_new_7d,
            (SELECT count(*) FROM products) AS products_total,
            (SELECT count(*) FROM products WHERE is_active) AS products_active,
            (SELECT count(*) FROM products WHERE is_active AND stock < 10) AS products_low_stock,
            o.total AS orders_total, o.pending AS orders_pending, o.paid AS orders_paid,
            o.shipped AS orders_shipped, o.delivered AS orders_delivered, o.cancelled AS orders_cancelled,
            o.revenue AS revenue_cents
         FROM (
            SELECT count(*) AS total,
                   count(*) FILTER (WHERE status = 'pending') AS pending,
                   count(*) FILTER (WHERE status = 'paid') AS paid,
                   count(*) FILTER (WHERE status = 'shipped') AS shipped,
                   count(*) FILTER (WHERE status = 'delivered') AS delivered,
                   count(*) FILTER (WHERE status = 'cancelled') AS cancelled,
                   COALESCE(sum(total_cents) FILTER (WHERE status IN ('paid', 'shipped', 'delivered')), 0)::bigint AS revenue
            FROM orders
         ) o",
    )
    .fetch_one(&state.db)
    .await?;
    state.cache.put_json(&key, &stats, TTL).await;
    Ok(Json(stats))
}
