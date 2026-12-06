//! Checkout and order lifecycle. Each runs in one transaction with row locks:
//!
//! * a customer's checkouts are serialised by a transaction-scoped advisory lock on the user,
//!   and an `Idempotency-Key` is unique per user in `orders`: a retried checkout returns the
//!   first order even when Redis (the fast path in the controller) is down;
//! * products are locked `FOR UPDATE` in ascending id order, so two checkouts touching the
//!   same products queue instead of deadlocking, and stock can never be oversold (the
//!   `stock >= 0` CHECK is the backstop, reported as a stock conflict, never a 500);
//! * lock waits are bounded (`db::begin`) and a deadlock / lock timeout re-runs the whole
//!   transaction (`db::retry`) before the client ever sees an error;
//! * prices are read from the database, never trusted from the client, and converted to the
//!   checkout currency in SQL with exact NUMERIC arithmetic; the order snapshots the rate;
//! * cancelling puts the stock back, in the same transaction as the status change;
//! * the lock order is orders -> payments -> products everywhere (payments use the same), so
//!   a status change and a payment confirmation of one order queue instead of deadlocking. An
//!   order whose payment is being processed cannot leave `pending`; a cancelled order's
//!   successful payment is flagged for refund in the same transaction;
//! * every stock change bumps `products.version`, so a back-office edit made from a form
//!   loaded before the sale is refused instead of resurrecting sold stock.

use std::{collections::BTreeMap, time::Duration};

use sqlx::FromRow;

use crate::{
    models::{currency::Currency, order::OrderStatus, payment::PaymentStatus},
    services::{
        payments,
        realtime::events::{Event, Topic},
    },
    state::AppState,
    support::{
        db,
        errors::{AppError, AppResult, FieldErrors, sqlstate},
        i18n::Msg,
    },
};

/// The checkout currency and the rate the customer was shown
#[derive(Debug, Clone, Copy)]
pub struct Pricing<'a> {
    /// `None`: the base currency
    pub currency: Option<&'a str>,
    pub expected_rate: Option<&'a str>,
}

/// Canonical form of a decimal string ("1.08250" and "01.0825" -> "1.0825", "2.0" -> "2")
fn canonical_decimal(raw: &str) -> String {
    let (int, frac) = raw.trim().split_once('.').unwrap_or((raw.trim(), ""));
    let int = int.trim_start_matches('0');
    let frac = frac.trim_end_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    if frac.is_empty() { int.to_owned() } else { format!("{int}.{frac}") }
}

/// Whether two decimal strings denote the same number
fn same_decimal(a: &str, b: &str) -> bool {
    canonical_decimal(a) == canonical_decimal(b)
}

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
    /// Unit price in the checkout currency's minor unit
    currency_price_minor: i64,
}

fn total_too_large() -> AppError {
    AppError::BadRequest(Msg::new("orders.total_too_large"))
}

/// A checkout's result
pub struct Placed {
    pub order_id: i64,
    /// Products whose stock changed (their cached pages are stale)
    pub product_ids: Vec<i64>,
    /// The Idempotency-Key was seen before: this is the first checkout's order, nothing changed
    pub replayed: bool,
}

/// Places an order (or, for a repeated `idempotency_key`, returns the one placed first)
pub async fn place(
    state: &AppState,
    user_id: i64,
    lines: &[Line],
    shipping: &Shipping,
    pricing: Pricing<'_>,
    idempotency_key: Option<&str>,
) -> AppResult<Placed> {
    // Merge duplicate products (quantities add up); BTreeMap also sorts by id = lock order
    let mut merged: BTreeMap<i64, (usize, i32)> = BTreeMap::new();
    for line in lines {
        let entry = merged.entry(line.product_id).or_insert((line.index, 0));
        entry.1 = entry.1.saturating_add(line.quantity);
    }
    db::retry("orders.place", || place_once(state, user_id, &merged, shipping, pricing, idempotency_key)).await
}

async fn place_once(
    state: &AppState,
    user_id: i64,
    merged: &BTreeMap<i64, (usize, i32)>,
    shipping: &Shipping,
    pricing: Pricing<'_>,
    idempotency_key: Option<&str>,
) -> AppResult<Placed> {
    let ids: Vec<i64> = merged.keys().copied().collect();
    let mut tx = db::begin(&state.db).await?;

    // One checkout per customer at a time (released at commit / rollback). Other customers are
    // never blocked; double clicks and retries of this one queue here.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('checkout:' || $1::text, 0))")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    if let Some(key) = idempotency_key {
        let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM orders WHERE user_id = $1 AND idempotency_key = $2")
            .bind(user_id)
            .bind(key)
            .fetch_optional(&mut *tx)
            .await?;
        if let Some(order_id) = existing {
            tracing::info!(user_id, order_id, "checkout replayed by idempotency key");
            return Ok(Placed { order_id, product_ids: Vec::new(), replayed: true });
        }
    }

    let rate = Currency::checkout_rate(&mut tx, pricing.currency, state.config.exchange_rates.max_age)
        .await?
        .ok_or_else(|| AppError::field("currency", "currency.unavailable"))?;
    // The hourly job may have moved the rate since the customer looked at the prices
    if let Some(expected) = pricing.expected_rate
        && !same_decimal(expected, &rate.rate)
    {
        return Err(AppError::Conflict(Msg::new("currency.rate_changed").arg("code", &rate.code)));
    }

    // round() on NUMERIC rounds half away from zero, the usual rule for money.
    // price_cents is in the base currency's minor unit (10^-base_minor_unit); the target is
    // the checkout currency's minor unit (10^-minor_unit): 2 for USD, 0 for JPY, 3 for KWD.
    let locked: Vec<LockedProduct> = sqlx::query_as(
        "SELECT id, name, price_cents, stock, is_active,
                round(price_cents::numeric * $2::numeric * power(10::numeric, $3::int - $4::int))::bigint AS currency_price_minor
         FROM products WHERE id = ANY($1) ORDER BY id FOR UPDATE",
    )
    .bind(&ids)
    .bind(&rate.rate)
    .bind(i32::from(rate.minor_unit))
    .bind(i32::from(rate.base_minor_unit))
    .fetch_all(&mut *tx)
    .await?;
    let by_id: BTreeMap<i64, &LockedProduct> = locked.iter().map(|p| (p.id, p)).collect();

    let mut errors = FieldErrors::new();
    let mut total: i64 = 0;
    let mut currency_total: i64 = 0;
    let (mut names, mut prices, mut currency_prices, mut quantities) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (product_id, (index, quantity)) in merged {
        match by_id.get(product_id) {
            Some(p) if p.is_active => {
                if p.stock < *quantity {
                    let msg = if p.stock == 0 {
                        Msg::new("orders.out_of_stock").arg("name", &p.name)
                    } else {
                        Msg::new("orders.only_left").arg("count", p.stock).arg("name", &p.name)
                    };
                    errors.entry(format!("items.{index}.quantity")).or_default().push(msg);
                    continue;
                }
                let qty = i64::from(*quantity);
                total = p.price_cents.checked_mul(qty).and_then(|line| total.checked_add(line)).ok_or_else(total_too_large)?;
                currency_total = p
                    .currency_price_minor
                    .checked_mul(qty)
                    .and_then(|line| currency_total.checked_add(line))
                    .ok_or_else(total_too_large)?;
                names.push(p.name.clone());
                prices.push(p.price_cents);
                currency_prices.push(p.currency_price_minor);
                quantities.push(*quantity);
            }
            _ => {
                errors.entry(format!("items.{index}.product_id")).or_default().push(Msg::new("orders.unavailable"));
            }
        }
    }
    if !errors.is_empty() {
        return Err(AppError::Validation(errors)); // dropping `tx` rolls back and releases the locks
    }

    sqlx::query(
        "UPDATE products SET stock = products.stock - q.qty, version = products.version + 1, updated_at = now()
         FROM UNNEST($1::bigint[], $2::int[]) AS q(id, qty)
         WHERE products.id = q.id",
    )
    .bind(&ids)
    .bind(&quantities)
    .execute(&mut *tx)
    .await
    .map_err(|e| match &e {
        // Unreachable while the rows are locked above; kept as the last line of defence
        sqlx::Error::Database(d) if d.code().as_deref() == Some(sqlstate::CHECK_VIOLATION) => {
            AppError::Conflict(Msg::new("orders.stock_changed"))
        }
        _ => e.into(),
    })?;

    let order_id: i64 = sqlx::query_scalar(
        "INSERT INTO orders (user_id, total_cents, shipping_name, shipping_address, shipping_city, shipping_postal_code, notes,
                             currency, exchange_rate, currency_minor_unit, currency_total_minor, idempotency_key,
                             payment_due_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9::numeric, $10, $11, $12, now() + make_interval(secs => $13))
         RETURNING id",
    )
    .bind(user_id)
    .bind(total)
    .bind(&shipping.name)
    .bind(&shipping.address)
    .bind(&shipping.city)
    .bind(&shipping.postal_code)
    .bind(&shipping.notes)
    .bind(&rate.code)
    .bind(&rate.rate)
    .bind(rate.minor_unit)
    .bind(currency_total)
    .bind(idempotency_key)
    .bind(state.config.payments.unpaid_order_timeout.map(|d| d.as_secs_f64()))
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO order_items (order_id, product_id, product_name, unit_price_cents, quantity, currency_unit_price_minor)
         SELECT $1, * FROM UNNEST($2::bigint[], $3::text[], $4::bigint[], $5::int[], $6::bigint[])",
    )
    .bind(order_id)
    .bind(&ids)
    .bind(&names)
    .bind(&prices)
    .bind(&quantities)
    .bind(&currency_prices)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Placed { order_id, product_ids: ids, replayed: false })
}

/// An unpaid order past its deadline is still spared while its payment was opened this recently
/// (the customer is on the card form or in 3-D Secure). `created_at`, not `updated_at`: syncs
/// with the provider touch the latter, and must not keep an abandoned order alive.
pub const ACTIVE_PAYMENT_GRACE: Duration = Duration::from_secs(15 * 60);

/// Who asks for a status change
#[derive(Clone, Copy)]
pub enum Actor {
    /// The customer: may only cancel their own pending order
    Customer(i64),
    /// Operator / admin (route already gated by `orders.update_status`)
    Staff,
    /// The shop itself: cancels orders left unpaid past the payment timeout
    System,
}

/// A status change's side effects for the caller to finish
pub struct Transitioned {
    pub owner_id: i64,
    /// Products whose stock was restored (their cached pages are stale)
    pub restored: Vec<i64>,
    /// The order's live payment, which must now be cancelled or refunded at the provider
    pub settle_payment: Option<i64>,
}

/// Moves an order through its lifecycle
pub async fn transition(state: &AppState, order_id: i64, next: OrderStatus, actor: Actor) -> AppResult<Transitioned> {
    let done = db::retry("orders.transition", || transition_once(state, order_id, next, actor)).await?;
    if let Some(payment_id) = done.settle_payment {
        payments::settle_in_background(state, payment_id);
    }
    state.hub.publish(&Topic::User(done.owner_id), &Event::OrderUpdated { order_id, status: next }).await;
    Ok(done)
}

async fn transition_once(state: &AppState, order_id: i64, next: OrderStatus, actor: Actor) -> AppResult<Transitioned> {
    let mut tx = db::begin(&state.db).await?;
    let row: Option<(i64, String, bool)> =
        sqlx::query_as("SELECT user_id, status, COALESCE(payment_due_at < now(), FALSE) FROM orders WHERE id = $1 FOR UPDATE")
            .bind(order_id)
            .fetch_optional(&mut *tx)
            .await?;
    let (owner_id, status, overdue) = row.ok_or(AppError::NotFound)?;
    let current =
        OrderStatus::parse(&status).ok_or_else(|| AppError::Internal(anyhow::anyhow!("unknown order status {status:?}")))?;

    if let Actor::Customer(user_id) = actor {
        if user_id != owner_id {
            return Err(AppError::NotFound);
        }
        if !(current == OrderStatus::Pending && next == OrderStatus::Cancelled) {
            return Err(AppError::conflict("orders.only_pending_cancellable"));
        }
    }
    // Re-checked under the lock: the order may have been paid since the sweep picked it
    if matches!(actor, Actor::System) && !(current == OrderStatus::Pending && next == OrderStatus::Cancelled && overdue) {
        return Err(AppError::conflict("orders.only_pending_cancellable"));
    }
    if !current.can_become(next) {
        return Err(AppError::Conflict(
            Msg::new("orders.invalid_transition").arg("from", current.as_str()).arg("to", next.as_str()),
        ));
    }

    // Same lock order as payments: orders -> payments -> products
    let live: Option<(i64, String, bool)> = sqlx::query_as(
        "SELECT id, status, created_at > now() - make_interval(secs => $2) FROM payments
          WHERE order_id = $1 AND status IN ('pending', 'requires_action', 'processing', 'succeeded')
          FOR UPDATE",
    )
    .bind(order_id)
    .bind(ACTIVE_PAYMENT_GRACE.as_secs_f64())
    .fetch_optional(&mut *tx)
    .await?;
    let live = live.map(|(id, status, recent)| (id, PaymentStatus::parse(&status).unwrap_or(PaymentStatus::Failed), recent));
    let mut settle_payment = None;
    if let Some((payment_id, payment_status, recent)) = live {
        if matches!(actor, Actor::System) && payment_status.is_open() && recent {
            // The customer just started paying (card form, 3-D Secure): give them the time
            return Err(AppError::conflict("payments.processing"));
        }
        if payment_status == PaymentStatus::Processing {
            // The bank has not answered yet: wait for the outcome rather than guess it
            return Err(AppError::conflict("payments.processing"));
        }
        if next == OrderStatus::Cancelled && payment_status == PaymentStatus::Succeeded {
            sqlx::query("UPDATE payments SET refund_due = TRUE, updated_at = now() WHERE id = $1")
                .bind(payment_id)
                .execute(&mut *tx)
                .await?;
            tracing::info!(order_id, payment_id, "order cancelled after payment: refund due");
            settle_payment = Some(payment_id);
        } else if payment_status.is_open() {
            // Leaving `pending` some other way than by this payment: it must not complete anymore
            settle_payment = Some(payment_id);
        }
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
            "UPDATE products p SET stock = p.stock + i.quantity, version = p.version + 1, updated_at = now()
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
    Ok(Transitioned { owner_id, restored, settle_payment })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_compare_by_value() {
        assert!(same_decimal("1.0825", "1.0825"));
        assert!(same_decimal("1.08250", "1.0825"));
        assert!(same_decimal("01.0825", "1.0825"));
        assert!(same_decimal("174", "174.000"));
        assert!(same_decimal("0.8342", ".8342"));
        assert!(!same_decimal("1.0825", "1.0826"));
        assert!(!same_decimal("17.4", "174"));
    }
}
