//! Checkout and order lifecycle. Each runs in one transaction with row locks:
//!
//! * products are locked `FOR UPDATE` in ascending id order, so two checkouts touching the
//!   same products queue instead of deadlocking, and stock can never be oversold (the
//!   `stock >= 0` CHECK is the backstop);
//! * prices are read from the database, never trusted from the client;
//! * cancelling puts the stock back, in the same transaction as the status change.

use std::collections::BTreeMap;

use sqlx::FromRow;

use crate::{
    models::order::OrderStatus,
    state::AppState,
    support::errors::{AppError, AppResult, FieldErrors},
};

pub struct Shipping {
    pub name: String,
    pub address: String,
    pub city: String,
    pub postal_code: String,
    pub notes: Option<String>,
}

pub struct Line {
    /// Position in the request, for field errors ("items.2.quantity")
    pub index: usize,
    pub product_id: i64,
    pub quantity: i32,
}

#[derive(FromRow)]
struct LockedProduct {
    id: i64,
    name: String,
    price_cents: i64,
    stock: i32,
    is_active: bool,
}

/// Places an order; returns its id and the products whose stock changed
pub async fn place(state: &AppState, user_id: i64, lines: Vec<Line>, shipping: Shipping) -> AppResult<(i64, Vec<i64>)> {
    // Merge duplicate products (quantities add up); BTreeMap also sorts by id = lock order
    let mut merged: BTreeMap<i64, (usize, i32)> = BTreeMap::new();
    for line in lines {
        let entry = merged.entry(line.product_id).or_insert((line.index, 0));
        entry.1 = entry.1.saturating_add(line.quantity);
    }
    let ids: Vec<i64> = merged.keys().copied().collect();

    let mut tx = state.db.begin().await?;
    let locked: Vec<LockedProduct> =
        sqlx::query_as("SELECT id, name, price_cents, stock, is_active FROM products WHERE id = ANY($1) ORDER BY id FOR UPDATE")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await?;
    let by_id: BTreeMap<i64, &LockedProduct> = locked.iter().map(|p| (p.id, p)).collect();

    let mut errors = FieldErrors::new();
    let mut total: i64 = 0;
    let (mut names, mut prices, mut quantities) = (Vec::new(), Vec::new(), Vec::new());
    for (product_id, (index, quantity)) in &merged {
        match by_id.get(product_id) {
            Some(p) if p.is_active => {
                if p.stock < *quantity {
                    let msg = if p.stock == 0 {
                        format!("{} is out of stock.", p.name)
                    } else {
                        format!("Only {} of {} left in stock.", p.stock, p.name)
                    };
                    errors.entry(format!("items.{index}.quantity")).or_default().push(msg);
                    continue;
                }
                let line_total = p
                    .price_cents
                    .checked_mul(i64::from(*quantity))
                    .ok_or_else(|| AppError::BadRequest("Order total is too large.".into()))?;
                total = total.checked_add(line_total).ok_or_else(|| AppError::BadRequest("Order total is too large.".into()))?;
                names.push(p.name.clone());
                prices.push(p.price_cents);
                quantities.push(*quantity);
            }
            _ => {
                errors
                    .entry(format!("items.{index}.product_id"))
                    .or_default()
                    .push("This product is no longer available.".to_owned());
            }
        }
    }
    if !errors.is_empty() {
        return Err(AppError::Validation(errors)); // dropping `tx` rolls back and releases the locks
    }

    sqlx::query(
        "UPDATE products SET stock = products.stock - q.qty, updated_at = now()
         FROM UNNEST($1::bigint[], $2::int[]) AS q(id, qty)
         WHERE products.id = q.id",
    )
    .bind(&ids)
    .bind(&quantities)
    .execute(&mut *tx)
    .await?;

    let order_id: i64 = sqlx::query_scalar(
        "INSERT INTO orders (user_id, total_cents, shipping_name, shipping_address, shipping_city, shipping_postal_code, notes)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(user_id)
    .bind(total)
    .bind(&shipping.name)
    .bind(&shipping.address)
    .bind(&shipping.city)
    .bind(&shipping.postal_code)
    .bind(&shipping.notes)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO order_items (order_id, product_id, product_name, unit_price_cents, quantity)
         SELECT $1, * FROM UNNEST($2::bigint[], $3::text[], $4::bigint[], $5::int[])",
    )
    .bind(order_id)
    .bind(&ids)
    .bind(&names)
    .bind(&prices)
    .bind(&quantities)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok((order_id, ids))
}

/// Who asks for a status change
pub enum Actor {
    /// The customer: may only cancel their own pending order
    Customer(i64),
    /// Operator / admin (route already gated by `orders.update_status`)
    Staff,
}

/// Moves an order through its lifecycle; returns products whose stock was restored
pub async fn transition(state: &AppState, order_id: i64, next: OrderStatus, actor: Actor) -> AppResult<Vec<i64>> {
    let mut tx = state.db.begin().await?;
    let row: Option<(i64, String)> = sqlx::query_as("SELECT user_id, status FROM orders WHERE id = $1 FOR UPDATE")
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await?;
    let (owner_id, status) = row.ok_or(AppError::NotFound)?;
    let current =
        OrderStatus::parse(&status).ok_or_else(|| AppError::Internal(anyhow::anyhow!("unknown order status {status:?}")))?;

    if let Actor::Customer(user_id) = actor {
        if user_id != owner_id {
            return Err(AppError::NotFound);
        }
        if !(current == OrderStatus::Pending && next == OrderStatus::Cancelled) {
            return Err(AppError::Conflict("Only pending orders can be cancelled.".into()));
        }
    }
    if !current.can_become(next) {
        return Err(AppError::Conflict(format!("An order cannot go from {} to {}.", current.as_str(), next.as_str())));
    }

    let mut restored = Vec::new();
    if next == OrderStatus::Cancelled {
        // Same lock order as checkout (ascending id), so the two can never deadlock
        sqlx::query(
            "SELECT id FROM products WHERE id IN (SELECT product_id FROM order_items WHERE order_id = $1)
             ORDER BY id FOR UPDATE",
        )
        .bind(order_id)
        .execute(&mut *tx)
        .await?;
        restored = sqlx::query_scalar(
            "UPDATE products p SET stock = p.stock + i.quantity, updated_at = now()
             FROM order_items i WHERE i.order_id = $1 AND p.id = i.product_id
             RETURNING p.id",
        )
        .bind(order_id)
        .fetch_all(&mut *tx)
        .await?;
    }

    sqlx::query("UPDATE orders SET status = $2, updated_at = now() WHERE id = $1")
        .bind(order_id)
        .bind(next.as_str())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(restored)
}
