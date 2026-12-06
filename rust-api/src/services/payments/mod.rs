//! Taking money for orders through the configured payment service provider (`Gateway`).
//!
//! Flow: the customer places an order (stock reserved, status `pending`), then `start` opens a
//! payment for its exact total and returns the provider's client secret; the browser completes
//! the payment with the provider (Stripe.js: card, 3-D Secure, wallets). The provider's webhook,
//! the customer coming back, or the reconciler then `reconcile` the payment: the order becomes
//! `paid` in the same transaction as the payment becomes `succeeded`.
//!
//! Guarantees:
//! * **No double charge.** One live payment per order (unique index); `start` takes the order's
//!   row lock; every provider write carries an idempotency key derived from the payment, so a
//!   retry after a timeout, a crash or a race between replicas returns the first result.
//! * **No HTTP inside a lock.** Provider calls happen between transactions; each local change
//!   re-reads and locks its rows (orders -> payments, the global lock order) and only moves the
//!   payment forward (`PaymentStatus::can_become`).
//! * **The provider is the source of truth.** Webhooks only say that something changed: the
//!   current state is read from the provider and applied, so events arriving late, twice or out
//!   of order are harmless, and a forged event cannot mark anything paid.
//! * **Money that cannot pay its order goes back.** A payment that succeeds for an order that
//!   was cancelled or paid another way meanwhile, or for a different amount, is flagged
//!   `refund_due` and refunded; open payments of orders that can no longer be paid are cancelled.
//! * **Nothing is lost.** The reconciler retries whatever a failed call left behind: missed
//!   webhooks, refunds owed, cancellations, payments whose creation timed out.

pub mod fake;
pub mod gateway;
pub mod stripe;

use std::time::Duration;

use axum::http::HeaderMap;
use sha2::{Digest, Sha256};

pub use gateway::Gateway;
use gateway::{CreateCustomer, CreatePayment, ProviderError, ProviderPayment};

use crate::{
    http::middleware::auth::AuthUser,
    models::{
        order::OrderStatus,
        payment::{NewPayment, Payment, PaymentState, PaymentStatus},
    },
    services::{
        orders,
        realtime::events::{Event, Topic},
    },
    state::AppState,
    support::{
        db,
        errors::{AppError, AppResult},
        i18n::Msg,
    },
};

/// How often one replica (elected through Redis) runs the reconciler
const RECONCILE_EVERY: Duration = Duration::from_secs(60);
const RECONCILE_LOCK: &str = "shop:lock:payments-reconcile";
/// An open payment nobody heard about for this long is read from the provider again
const STALE_AFTER: Duration = Duration::from_secs(10 * 60);
/// Settlement is left to the immediate attempt (`settle_in_background`) this long
const SETTLE_GRACE: Duration = Duration::from_secs(2 * 60);
/// Open payments older than this are left to their webhooks (abandoned checkouts)
const SYNC_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
const RECONCILE_BATCH: i64 = 50;
/// Cancel / refund steps one reconcile may take (cancel -> paid meanwhile -> refund needs two)
const MAX_STEPS: usize = 3;
/// Webhook audit trail retention
const KEEP_EVENTS_DAYS: i32 = 90;

/// The order fields a payment depends on
#[derive(sqlx::FromRow)]
struct PayableOrder {
    user_id: i64,
    status: String,
    currency: String,
    currency_minor_unit: i16,
    currency_total_minor: i64,
    /// Past its payment deadline: no new payment (the expiry sweep is about to cancel it)
    overdue: bool,
}

macro_rules! payable_order {
    () => {
        "SELECT user_id, status, currency::text AS currency, currency_minor_unit, currency_total_minor,
                COALESCE(payment_due_at < now(), FALSE) AS overdue
           FROM orders WHERE id = $1"
    };
}

impl PayableOrder {
    fn status(&self) -> AppResult<OrderStatus> {
        OrderStatus::parse(&self.status)
            .ok_or_else(|| AppError::Internal(anyhow::anyhow!("unknown order status {:?}", self.status)))
    }

    /// Why this order cannot take a new payment, if it cannot
    fn refuse_new_payment(&self) -> AppResult<()> {
        if self.status()? != OrderStatus::Pending {
            return Err(AppError::conflict("payments.order_not_payable"));
        }
        if self.currency_total_minor <= 0 {
            return Err(AppError::conflict("payments.nothing_to_pay"));
        }
        if self.overdue {
            return Err(AppError::conflict("payments.order_expired"));
        }
        Ok(())
    }
}

/// What the customer gets back from `start`
pub struct Started {
    pub payment: Payment,
    /// Only while the customer still has something to do (enter a card, authenticate)
    pub client_secret: Option<String>,
    pub created: bool,
}

/// The configured provider, or 409 when online payment is switched off
pub fn gateway(state: &AppState) -> AppResult<&Gateway> {
    state.payments.as_ref().ok_or_else(|| AppError::conflict("payments.disabled"))
}

/// Starts paying an order, or resumes its live payment (idempotent: a double click, a reload or
/// a second tab all get the same payment). The customer may only pay their own pending order.
pub async fn start(state: &AppState, user: &AuthUser, order_id: i64) -> AppResult<Started> {
    let gateway = gateway(state)?;
    let order: PayableOrder =
        sqlx::query_as(payable_order!()).bind(order_id).fetch_optional(&state.db).await?.ok_or(AppError::NotFound)?;
    if order.user_id != user.id {
        // 404, not 403: never confirm that someone else's order exists
        return Err(AppError::NotFound);
    }

    if let Some(live) = Payment::live_for_order(&state.db, order_id).await? {
        let (payment, client_secret) = reconcile(state, gateway, live).await?;
        return Ok(Started { payment, client_secret, created: false });
    }
    order.refuse_new_payment()?;

    // Outside any transaction: an HTTP call (first payment of this account only)
    let customer_id = ensure_customer(state, gateway, user).await?;
    let (payment, created) = db::retry("payments.open", || open_once(state, gateway, order_id, customer_id.as_deref())).await?;
    let (payment, client_secret) = reconcile(state, gateway, payment).await?;
    Ok(Started { payment, client_secret, created })
}

/// Opens the local payment under the order's lock. A concurrent request that got there first
/// wins; this one returns its payment.
async fn open_once(state: &AppState, gateway: &Gateway, order_id: i64, customer_id: Option<&str>) -> AppResult<(Payment, bool)> {
    let mut tx = db::begin(&state.db).await?;
    let order: PayableOrder = sqlx::query_as(concat!(payable_order!(), " FOR UPDATE"))
        .bind(order_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if let Some(live) = Payment::lock_live_for_order(&mut tx, order_id).await? {
        tx.commit().await?;
        return Ok((live, false));
    }
    order.refuse_new_payment()?;

    let idempotency_key = new_idempotency_key()?;
    let payment = Payment::insert(
        &mut tx,
        &NewPayment {
            order_id,
            user_id: order.user_id,
            provider: gateway.name(),
            provider_customer_id: customer_id,
            amount_minor: order.currency_total_minor,
            currency: &order.currency,
            currency_minor_unit: order.currency_minor_unit,
            idempotency_key: &idempotency_key,
        },
    )
    .await?;
    tx.commit().await?;
    tracing::info!(
        payment_id = payment.id,
        order_id,
        user_id = order.user_id,
        provider = gateway.name(),
        amount_minor = payment.amount_minor,
        currency = %payment.currency,
        "payment opened"
    );
    Ok((payment, true))
}

/// `pay_<32 hex>`: 128 random bits, the base of every provider idempotency key of a payment
fn new_idempotency_key() -> AppResult<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| AppError::Internal(anyhow::anyhow!("no randomness for an idempotency key: {e}")))?;
    Ok(format!("pay_{}", hex::encode(bytes)))
}

/// The provider customer of this account, created on its first payment. Only Stripe keeps
/// customers today, on `users.stripe_customer_id`.
async fn ensure_customer(state: &AppState, gateway: &Gateway, user: &AuthUser) -> AppResult<Option<String>> {
    let Gateway::Stripe(_) = gateway else { return Ok(None) };
    let existing: Option<String> =
        sqlx::query_scalar("SELECT stripe_customer_id FROM users WHERE id = $1").bind(user.id).fetch_one(&state.db).await?;
    if existing.is_some() {
        return Ok(existing);
    }

    // Same key for the same account of this shop: concurrent first payments get one customer
    let digest = Sha256::digest(format!("{}:{}", state.config.app_url, user.id).as_bytes());
    let idempotency_key = format!("customer_{}", &hex::encode(digest)[..32]);
    let created = gateway
        .create_customer(&CreateCustomer {
            user_id: user.id,
            email: &user.email,
            name: &user.name,
            idempotency_key: &idempotency_key,
        })
        .await
        .map_err(|e| provider_failure("customers.create", e))?;
    // The first id stored wins (a concurrent request may have stored the same one already)
    let stored: Option<String> = sqlx::query_scalar(
        "UPDATE users SET stripe_customer_id = COALESCE(stripe_customer_id, $2), updated_at = now()
          WHERE id = $1 RETURNING stripe_customer_id",
    )
    .bind(user.id)
    .bind(&created)
    .fetch_one(&state.db)
    .await?;
    Ok(stored)
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Cancel,
    Refund,
}

/// Brings one payment in line with the provider and with its order: reads (or, if its creation
/// never completed, creates) the provider's payment and applies it, then refunds money that
/// cannot stay and cancels payments whose order can no longer be paid. Idempotent and safe to
/// run concurrently (customer, webhook, reconciler). Returns the client secret while the
/// customer still has something to do.
pub async fn reconcile(state: &AppState, gateway: &Gateway, mut payment: Payment) -> AppResult<(Payment, Option<String>)> {
    if payment.provider != gateway.name() {
        // Taken with a provider that is no longer configured: settled in that provider's dashboard
        tracing::warn!(payment_id = payment.id, provider = %payment.provider, "payment of another provider not synchronised");
        Payment::touch_synced(&state.db, payment.id).await?;
        return Ok((payment, None));
    }
    let mut client_secret = None;
    let mut order_status = None;

    // 1. What does the provider say?
    if payment.status().is_open() || payment.refund_due {
        let snapshot = match payment.provider_payment_id.clone() {
            Some(id) => gateway.retrieve_payment(&id).await,
            None => {
                // Never reached the provider (its create call failed). If the order can no longer
                // be paid, do not create it now just to cancel it (an instant provider would
                // even charge it): void it here.
                if let Some(voided) = void_if_unpayable(state, &payment).await? {
                    return Ok((voided, None));
                }
                create_at_provider(state, gateway, &payment).await
            }
        };
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            // The provider refused to create it: nothing exists there, the payment failed for good
            Err(ProviderError::Rejected { code, param, message }) if payment.provider_payment_id.is_none() => {
                mark_failed(state, &payment, &code, &message).await?;
                if code == "resource_missing" && param.as_deref() == Some("customer") {
                    forget_customer(state, &payment).await?;
                }
                return Err(rejected(&code));
            }
            Err(e) => return Err(provider_failure("payments.read", e)),
        };
        client_secret = snapshot.client_secret.clone();
        let (applied, order) = apply(state, payment.id, &snapshot).await?;
        payment = applied;
        order_status = Some(order);
    }

    // 2. Refund what cannot stay, cancel what can no longer be paid
    for _ in 0..MAX_STEPS {
        let Some(provider_id) = payment.provider_payment_id.clone() else { break };
        let status = payment.status();
        let step = if payment.refund_due {
            Step::Refund
        } else if matches!(status, PaymentStatus::Pending | PaymentStatus::RequiresAction)
            && order_status.is_some_and(|s| s != OrderStatus::Pending)
        {
            // `processing` cannot be cancelled: it settles first, then is refunded if it succeeds
            Step::Cancel
        } else {
            break;
        };

        tracing::info!(payment_id = payment.id, order_id = payment.order_id, ?step, "settling payment at the provider");
        let result = match step {
            Step::Refund => {
                let remaining = payment.amount_minor - payment.amount_refunded_minor;
                gateway.refund_payment(&provider_id, remaining, &payment.operation_key("refund")).await
            }
            Step::Cancel => gateway.cancel_payment(&provider_id, &payment.operation_key("cancel")).await,
        };
        let snapshot = match result {
            Ok(snapshot) => snapshot,
            // It moved on meanwhile (paid just before the cancel, refunded from the dashboard):
            // read it again and act on what it is now
            Err(ProviderError::Rejected { code, .. }) => {
                tracing::info!(payment_id = payment.id, ?step, %code, "provider refused the step; re-reading the payment");
                gateway.retrieve_payment(&provider_id).await.map_err(|e| provider_failure("payments.read", e))?
            }
            Err(e) => return Err(provider_failure("payments.settle", e)),
        };
        client_secret = None;
        let (applied, order) = apply(state, payment.id, &snapshot).await?;
        let progressed = applied.status != payment.status || applied.refund_due != payment.refund_due;
        payment = applied;
        order_status = Some(order);
        if !progressed {
            break;
        }
    }
    if payment.refund_due {
        tracing::error!(
            payment_id = payment.id,
            order_id = payment.order_id,
            "refund still owed after this attempt: the reconciler retries; check the provider dashboard if this persists"
        );
    }

    let client_secret =
        client_secret.filter(|_| matches!(payment.status(), PaymentStatus::Pending | PaymentStatus::RequiresAction));
    Ok((payment, client_secret))
}

/// Creates the provider's payment. Parameters derive from the stored row only, so a retry with
/// the same idempotency key is accepted by the provider and returns the first result.
async fn create_at_provider(state: &AppState, gateway: &Gateway, payment: &Payment) -> Result<ProviderPayment, ProviderError> {
    let description = format!("{} order #{}", state.config.app_name, payment.order_id);
    let idempotency_key = payment.operation_key("create");
    gateway
        .create_payment(&CreatePayment {
            amount_minor: payment.amount_minor,
            currency: &payment.currency,
            currency_minor_unit: payment.currency_minor_unit,
            customer_id: payment.provider_customer_id.as_deref(),
            description: &description,
            idempotency_key: &idempotency_key,
            order_id: payment.order_id,
            payment_id: payment.id,
            user_id: payment.user_id,
        })
        .await
}

/// Applies a provider snapshot under the order and payment locks; returns the payment and its
/// order's status. Marks the order paid when the money arrived for it, in the same transaction.
async fn apply(state: &AppState, payment_id: i64, snapshot: &ProviderPayment) -> AppResult<(Payment, OrderStatus)> {
    let (payment, order_status, changed) = db::retry("payments.apply", || apply_once(state, payment_id, snapshot)).await?;
    if changed {
        let event =
            Event::PaymentUpdated { order_id: payment.order_id, payment_id: payment.id, status: payment.status(), order_status };
        state.hub.publish(&Topic::User(payment.user_id), &event).await;
    }
    Ok((payment, order_status))
}

async fn apply_once(state: &AppState, payment_id: i64, snapshot: &ProviderPayment) -> AppResult<(Payment, OrderStatus, bool)> {
    let mut tx = db::begin(&state.db).await?;
    // `order_id` never changes: read it unlocked, then lock in the global order
    let order_id: i64 = sqlx::query_scalar("SELECT order_id FROM payments WHERE id = $1")
        .bind(payment_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let order: PayableOrder = sqlx::query_as(concat!(payable_order!(), " FOR UPDATE")).bind(order_id).fetch_one(&mut *tx).await?;
    let payment = Payment::lock(&mut tx, payment_id).await?.ok_or(AppError::NotFound)?;

    if payment.provider_payment_id.as_deref().is_some_and(|known| known != snapshot.id) {
        return Err(AppError::Internal(anyhow::anyhow!(
            "provider payment {} does not belong to payment {} ({:?})",
            snapshot.id,
            payment.id,
            payment.provider_payment_id
        )));
    }

    let current = payment.status();
    let mut order_status = order.status()?;
    let mut refund_due = payment.refund_due;

    if !current.can_become(snapshot.status) {
        if current != snapshot.status {
            // Settled payments only move to a refund: an older read lost a race with a newer one
            tracing::info!(
                payment_id,
                current = current.as_str(),
                provider = snapshot.status.as_str(),
                "out-of-date provider state ignored"
            );
        }
        // Same status: refresh what may still change (refunded amount, latest decline)
        let same = current == snapshot.status;
        let saved = Payment::save_state(
            &mut tx,
            payment_id,
            &PaymentState {
                status: current,
                provider_payment_id: Some(&snapshot.id),
                amount_refunded_minor: if same { snapshot.amount_refunded_minor } else { payment.amount_refunded_minor },
                refund_due,
                failure_code: if same { snapshot.failure_code.as_deref() } else { payment.failure_code.as_deref() },
                failure_message: if same { snapshot.failure_message.as_deref() } else { payment.failure_message.as_deref() },
            },
        )
        .await?;
        tx.commit().await?;
        return Ok((saved, order_status, false));
    }

    let next = snapshot.status;
    if next == PaymentStatus::Succeeded {
        let amount_matches = snapshot.amount_minor == payment.amount_minor && snapshot.currency == payment.currency;
        if !amount_matches {
            tracing::error!(
                payment_id,
                order_id,
                expected_minor = payment.amount_minor,
                expected_currency = %payment.currency,
                received_minor = snapshot.amount_minor,
                received_currency = %snapshot.currency,
                "payment amount differs from the order: refunding it"
            );
            refund_due = true;
        } else if order_status == OrderStatus::Pending {
            sqlx::query("UPDATE orders SET status = 'paid', updated_at = now() WHERE id = $1")
                .bind(order_id)
                .execute(&mut *tx)
                .await?;
            order_status = OrderStatus::Paid;
            tracing::info!(payment_id, order_id, user_id = order.user_id, "order paid");
        } else {
            tracing::warn!(
                payment_id,
                order_id,
                order_status = order_status.as_str(),
                "payment succeeded for an order that can no longer take it: refunding it"
            );
            refund_due = true;
        }
    }
    if next == PaymentStatus::Refunded {
        refund_due = false;
    }
    let keeps_failure = next == PaymentStatus::Pending;
    let saved = Payment::save_state(
        &mut tx,
        payment_id,
        &PaymentState {
            status: next,
            provider_payment_id: Some(&snapshot.id),
            amount_refunded_minor: snapshot.amount_refunded_minor,
            refund_due,
            failure_code: snapshot.failure_code.as_deref().filter(|_| keeps_failure),
            failure_message: snapshot.failure_message.as_deref().filter(|_| keeps_failure),
        },
    )
    .await?;
    tx.commit().await?;
    tracing::info!(payment_id, order_id, from = current.as_str(), to = next.as_str(), refund_due, "payment status changed");
    Ok((saved, order_status, true))
}

/// The provider refused to create the payment: it failed for good (a new one may be started)
/// `failure_code` of a payment voided before it reached the provider
const VOIDED_CODE: &str = "order_closed";

/// Fails, locally, a payment that never reached the provider when its order is no longer
/// pending; `None` when it may still go ahead. A create whose answer was lost may have left an
/// unconfirmed intent at the provider: harmless, as only the client secret nobody received could
/// confirm it. Should the order be cancelled right after this check, the create goes ahead and
/// the settlement steps cancel (or refund) it: the outcome stays right, just less cheaply.
async fn void_if_unpayable(state: &AppState, payment: &Payment) -> AppResult<Option<Payment>> {
    let voided = db::retry("payments.void", || async {
        let mut tx = db::begin(&state.db).await?;
        // Lock order: orders -> payments
        let order_status: String = sqlx::query_scalar("SELECT status FROM orders WHERE id = $1 FOR UPDATE")
            .bind(payment.order_id)
            .fetch_one(&mut *tx)
            .await?;
        let Some(locked) = Payment::lock(&mut tx, payment.id).await? else { return Ok(None) };
        if order_status == OrderStatus::Pending.as_str()
            || locked.provider_payment_id.is_some()
            || locked.status() != PaymentStatus::Pending
        {
            return Ok(None);
        }
        let saved = Payment::save_state(
            &mut tx,
            payment.id,
            // `failed`, not `cancelled`: the database keeps `cancelled` for payments that existed
            // at the provider (`payments_provider_id_present`)
            &PaymentState {
                status: PaymentStatus::Failed,
                provider_payment_id: None,
                amount_refunded_minor: 0,
                refund_due: false,
                failure_code: Some(VOIDED_CODE),
                failure_message: Some("The order was closed before the payment reached the provider."),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(Some((saved, order_status)))
    })
    .await?;
    let Some((payment, order_status)) = voided else { return Ok(None) };
    tracing::info!(payment_id = payment.id, order_id = payment.order_id, "payment voided before reaching the provider");
    if let Some(order_status) = OrderStatus::parse(&order_status) {
        let event =
            Event::PaymentUpdated { order_id: payment.order_id, payment_id: payment.id, status: payment.status(), order_status };
        state.hub.publish(&Topic::User(payment.user_id), &event).await;
    }
    Ok(Some(payment))
}

async fn mark_failed(state: &AppState, payment: &Payment, code: &str, message: &str) -> AppResult<()> {
    let mut tx = db::begin(&state.db).await?;
    // One row lock and nothing else: cannot deadlock with the orders -> payments order
    let Some(locked) = Payment::lock(&mut tx, payment.id).await? else { return Ok(()) };
    if locked.status() != PaymentStatus::Pending || locked.provider_payment_id.is_some() {
        // Someone else got an answer from the provider meanwhile: theirs stands
        return Ok(());
    }
    let code: String = code.chars().take(100).collect();
    let message: String = message.chars().take(1000).collect();
    Payment::save_state(
        &mut tx,
        payment.id,
        &PaymentState {
            status: PaymentStatus::Failed,
            provider_payment_id: None,
            amount_refunded_minor: 0,
            refund_due: false,
            failure_code: Some(&code),
            failure_message: Some(&message),
        },
    )
    .await?;
    tx.commit().await?;
    tracing::warn!(payment_id = payment.id, order_id = payment.order_id, %code, "payment failed: the provider refused to create it");
    Ok(())
}

/// The stored provider customer no longer exists (deleted in the dashboard): forget it, so the
/// next payment creates a new one
async fn forget_customer(state: &AppState, payment: &Payment) -> AppResult<()> {
    let Some(customer) = &payment.provider_customer_id else { return Ok(()) };
    sqlx::query("UPDATE users SET stripe_customer_id = NULL, updated_at = now() WHERE id = $1 AND stripe_customer_id = $2")
        .bind(payment.user_id)
        .bind(customer)
        .execute(&state.db)
        .await?;
    tracing::warn!(user_id = payment.user_id, %customer, "provider customer missing: forgotten, a new one is created next time");
    Ok(())
}

/// A refusal shown to the customer: a stable code for the SPA, a localised message
fn rejected(code: &str) -> AppError {
    let key = match code {
        "amount_too_small" => "payments.amount_too_small",
        "amount_too_large" => "payments.amount_too_large",
        "currency_unsupported" => "payments.currency_unsupported",
        _ => "payments.rejected",
    };
    AppError::Conflict(Msg::new(key))
}

fn provider_failure(operation: &'static str, error: ProviderError) -> AppError {
    match error {
        ProviderError::Unavailable(detail) => {
            tracing::warn!(operation, %detail, "payment provider unavailable");
            AppError::Upstream(Msg::new("payments.provider_unavailable"))
        }
        ProviderError::Rejected { code, .. } => {
            tracing::warn!(operation, %code, "payment provider refused the request");
            rejected(&code)
        }
        ProviderError::InvalidWebhook(reason) => {
            tracing::warn!(operation, reason, "invalid webhook");
            AppError::BadRequest(Msg::new("payments.webhook_invalid"))
        }
    }
}

/// A provider webhook: authenticated, recorded (with its redeliveries), then the payment it is
/// about is reconciled. Returns an error only when a later delivery could succeed, so the
/// provider retries exactly then.
pub async fn handle_webhook(state: &AppState, gateway: &Gateway, headers: &HeaderMap, body: &[u8]) -> AppResult<()> {
    let provider = gateway.name();
    let event = gateway.parse_webhook(headers, body).map_err(|e| provider_failure("webhook.verify", e))?;
    if event.livemode != gateway.livemode() {
        // A test-mode event at a live endpoint (or the reverse): never mix test and real money
        tracing::warn!(provider, event_id = %event.id, livemode = event.livemode, "webhook of the other mode ignored");
        return Ok(());
    }

    let payment = match &event.payment_ref {
        Some(reference) => Payment::find_by_provider_id(&state.db, provider, reference).await?,
        None => None,
    };
    // The verified body is JSON (parse_webhook checked); jsonb stores it for audits
    let payload =
        std::str::from_utf8(body).map_err(|_| provider_failure("webhook.verify", ProviderError::InvalidWebhook("not UTF-8")))?;
    let deliveries: i32 = sqlx::query_scalar(
        "INSERT INTO payment_events (provider, event_id, event_type, payment_id, livemode, payload)
         VALUES ($1, $2, $3, $4, $5, $6::jsonb)
         ON CONFLICT (provider, event_id)
         DO UPDATE SET deliveries = payment_events.deliveries + 1, last_received_at = now()
         RETURNING deliveries",
    )
    .bind(provider)
    .bind(&event.id)
    .bind(&event.event_type)
    .bind(payment.as_ref().map(|p| p.id))
    .bind(event.livemode)
    .bind(payload)
    .fetch_one(&state.db)
    .await?;
    tracing::info!(
        provider,
        event_id = %event.id,
        event_type = %event.event_type,
        deliveries,
        payment_id = payment.as_ref().map(|p| p.id),
        "payment webhook received"
    );

    let Some(payment) = payment else { return Ok(()) };
    let payment_id = payment.id;
    match reconcile(state, gateway, payment).await {
        Ok(_) => Ok(()),
        // Transient: a non-2xx answer makes the provider deliver again later
        Err(e @ (AppError::Upstream(_) | AppError::Busy | AppError::Unavailable | AppError::Internal(_))) => Err(e),
        // Retrying the delivery cannot change the outcome; the reconciler keeps at it
        Err(e) => {
            tracing::warn!(provider, event_id = %event.id, payment_id, error = %e, "webhook handled with a non-retryable error");
            Ok(())
        }
    }
}

/// After an order left `pending` (cancelled, or paid by staff): cancel or refund its payment
/// now, without making the request wait for the provider. A failure is retried by the reconciler.
pub fn settle_in_background(state: &AppState, payment_id: i64) {
    let Some(gateway) = state.payments.clone() else { return };
    let state = state.clone();
    tokio::spawn(async move {
        let result = async {
            let payment = Payment::find(&state.db, payment_id).await?.ok_or(AppError::NotFound)?;
            reconcile(&state, &gateway, payment).await
        }
        .await;
        if let Err(e) = result {
            tracing::warn!(payment_id, error = %e, "payment settlement deferred to the reconciler");
        }
    });
}

/// One replica per minute catches up on what failed calls and missed webhooks left behind
pub fn spawn_reconciler(state: &AppState) {
    let Some(gateway) = state.payments.clone() else { return };
    let state = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(RECONCILE_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            // The lock expires before the next round, so a crashed replica never blocks it
            let mut conn = state.cache.conn();
            let elected: redis::RedisResult<Option<String>> =
                redis::cmd("SET").arg(RECONCILE_LOCK).arg(1).arg("NX").arg("EX").arg(50).query_async(&mut conn).await;
            if !matches!(elected, Ok(Some(_))) {
                continue;
            }
            if let Err(e) = reconcile_round(&state, &gateway).await {
                tracing::warn!(error = %e, "payment reconciliation round failed");
            }
        }
    });
}

async fn reconcile_round(state: &AppState, gateway: &Gateway) -> AppResult<()> {
    if let Err(e) = expire_unpaid_orders(state, gateway).await {
        tracing::warn!(error = %e, "unpaid order expiry failed; retried next round");
    }
    let provider = gateway.name();
    let mut ids = Payment::needing_settlement(&state.db, provider, SETTLE_GRACE.as_secs_f64(), RECONCILE_BATCH).await?;
    ids.extend(
        Payment::stale_open(&state.db, provider, STALE_AFTER.as_secs_f64(), SYNC_MAX_AGE.as_secs_f64(), RECONCILE_BATCH).await?,
    );
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(());
    }

    let (mut settled, mut failed) = (0u32, 0u32);
    for id in ids {
        let Some(payment) = Payment::find(&state.db, id).await? else { continue };
        match reconcile(state, gateway, payment).await {
            Ok(_) => settled += 1,
            Err(e) => {
                failed += 1;
                tracing::warn!(payment_id = id, error = %e, "payment reconciliation failed; retried next round");
                // Back of the staleness queue, so one stuck payment cannot starve the others
                Payment::touch_synced(&state.db, id).await?;
            }
        }
    }
    tracing::info!(settled, failed, "payment reconciliation round");
    Ok(())
}

/// Cancels pending orders left unpaid past their deadline, releasing their stock. An order
/// whose payment is processing, or was opened in the last few minutes, is left alone; an open
/// payment is first read back from the provider, so one that succeeded without us hearing of it
/// pays the order instead of being voided. Each cancellation re-checks all of this under the
/// order's lock (`Actor::System`), so a payment landing meanwhile always wins.
async fn expire_unpaid_orders(state: &AppState, gateway: &Gateway) -> AppResult<()> {
    let due: Vec<(i64, Option<i64>, Option<String>)> = sqlx::query_as(
        "SELECT o.id, p.id, p.provider
           FROM orders o
           LEFT JOIN payments p
                  ON p.order_id = o.id AND p.status IN ('pending', 'requires_action', 'processing')
          WHERE o.status = 'pending' AND o.payment_due_at IS NOT NULL AND o.payment_due_at < now()
            AND (p.id IS NULL OR (p.status <> 'processing' AND p.created_at < now() - make_interval(secs => $1)))
          ORDER BY o.payment_due_at
          LIMIT $2",
    )
    .bind(orders::ACTIVE_PAYMENT_GRACE.as_secs_f64())
    .bind(RECONCILE_BATCH)
    .fetch_all(&state.db)
    .await?;
    if due.is_empty() {
        return Ok(());
    }

    let (mut cancelled, mut spared) = (0u32, 0u32);
    for (order_id, payment_id, provider) in due {
        if let (Some(payment_id), Some(provider)) = (payment_id, provider)
            && provider == gateway.name()
        {
            let synced = async {
                let payment = Payment::find(&state.db, payment_id).await?.ok_or(AppError::NotFound)?;
                reconcile(state, gateway, payment).await
            }
            .await;
            if let Err(e) = synced {
                // Unknown outcome: never cancel an order whose payment might have gone through
                tracing::warn!(order_id, payment_id, error = %e, "unpaid order kept: its payment could not be checked");
                spared += 1;
                continue;
            }
        }
        match orders::transition(state, order_id, OrderStatus::Cancelled, orders::Actor::System).await {
            Ok(done) => {
                crate::http::controllers::orders::forget_products(state, &done.restored).await;
                tracing::info!(order_id, user_id = done.owner_id, "unpaid order cancelled after its payment deadline");
                cancelled += 1;
            }
            // Paid, cancelled or being paid since it was picked: nothing to do
            Err(AppError::Conflict(_)) => spared += 1,
            Err(e) => {
                tracing::warn!(order_id, error = %e, "unpaid order expiry failed; retried next round");
                spared += 1;
            }
        }
    }
    tracing::info!(cancelled, spared, "unpaid order expiry round");
    Ok(())
}

/// Drops webhook records past their retention (the hourly maintenance job)
pub async fn prune_events(db: &sqlx::PgPool) -> sqlx::Result<u64> {
    Ok(sqlx::query("DELETE FROM payment_events WHERE received_at < now() - make_interval(days => $1)")
        .bind(KEEP_EVENTS_DAYS)
        .execute(db)
        .await?
        .rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idempotency_keys_fit_the_column() {
        let key = new_idempotency_key().unwrap();
        assert_eq!(key.len(), 36);
        assert!(key.starts_with("pay_") && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        assert_ne!(key, new_idempotency_key().unwrap());
    }

    #[test]
    fn refusals_map_to_stable_codes() {
        let code = |e: AppError| match e {
            AppError::Conflict(msg) => msg.key.into_owned(),
            other => panic!("{other:?}"),
        };
        assert_eq!(code(rejected("amount_too_small")), "payments.amount_too_small");
        assert_eq!(code(rejected("currency_unsupported")), "payments.currency_unsupported");
        assert_eq!(code(rejected("card_declined")), "payments.rejected");
        assert!(matches!(provider_failure("t", ProviderError::Unavailable("timeout".into())), AppError::Upstream(_)));
        assert!(matches!(provider_failure("t", ProviderError::InvalidWebhook("x")), AppError::BadRequest(_)));
    }
}
