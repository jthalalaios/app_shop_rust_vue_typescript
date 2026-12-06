//! Payments: the local ledger of what each provider was asked to charge and what it answered.
//! Provider-agnostic; `services::payments` drives it, the provider modules talk to the outside.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgExecutor, PgPool, Postgres, QueryBuilder, Transaction};

use crate::support::pagination::Page;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentStatus {
    /// Created; waiting for the customer to enter a payment method (or to retry after a decline)
    Pending,
    /// The customer must authenticate (3-D Secure) or complete a redirect
    RequiresAction,
    /// The provider is settling it (bank debits take days)
    Processing,
    Succeeded,
    /// The provider refused to create it at all (a local-only, terminal state)
    Failed,
    Cancelled,
    /// Fully refunded
    Refunded,
}

impl PaymentStatus {
    pub const ALL: [PaymentStatus; 7] = [
        PaymentStatus::Pending,
        PaymentStatus::RequiresAction,
        PaymentStatus::Processing,
        PaymentStatus::Succeeded,
        PaymentStatus::Failed,
        PaymentStatus::Cancelled,
        PaymentStatus::Refunded,
    ];
    /// Statuses in which money may still move towards the shop
    pub const OPEN: [PaymentStatus; 3] = [PaymentStatus::Pending, PaymentStatus::RequiresAction, PaymentStatus::Processing];

    pub fn as_str(self) -> &'static str {
        match self {
            PaymentStatus::Pending => "pending",
            PaymentStatus::RequiresAction => "requires_action",
            PaymentStatus::Processing => "processing",
            PaymentStatus::Succeeded => "succeeded",
            PaymentStatus::Failed => "failed",
            PaymentStatus::Cancelled => "cancelled",
            PaymentStatus::Refunded => "refunded",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }

    pub fn is_open(self) -> bool {
        Self::OPEN.contains(&self)
    }

    /// Whether a provider snapshot in status `next` may replace this one.
    ///
    /// While a payment is open the provider is the source of truth and may move it anywhere
    /// (a declined card goes from `requires_action` back to `pending`). Once it settled, only a
    /// refund may follow: a late or out-of-order event can never resurrect a cancelled payment
    /// or "un-succeed" a paid one.
    pub fn can_become(self, next: PaymentStatus) -> bool {
        use PaymentStatus::*;
        if self == next {
            return false;
        }
        match self {
            Pending | RequiresAction | Processing => true,
            Succeeded => next == Refunded,
            Failed | Cancelled | Refunded => false,
        }
    }
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Payment {
    pub id: i64,
    pub order_id: i64,
    pub user_id: i64,
    pub provider: String,
    pub provider_payment_id: Option<String>,
    /// Internal: never sent to clients
    #[serde(skip)]
    pub provider_customer_id: Option<String>,
    pub status: String,
    pub amount_minor: i64,
    pub currency: String,
    pub currency_minor_unit: i16,
    pub amount_refunded_minor: i64,
    /// Internal: the base of every provider idempotency key
    #[serde(skip)]
    pub idempotency_key: String,
    pub refund_due: bool,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub succeeded_at: Option<DateTime<Utc>>,
    pub failed_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub refunded_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Every column of `Payment` (bpchar `currency` is trimmed to text for decoding)
macro_rules! payment_columns {
    () => {
        "id, order_id, user_id, provider, provider_payment_id, provider_customer_id, status, amount_minor,
         currency::text AS currency, currency_minor_unit, amount_refunded_minor, idempotency_key, refund_due,
         failure_code, failure_message, last_synced_at, succeeded_at, failed_at, cancelled_at, refunded_at,
         created_at, updated_at"
    };
}

impl Payment {
    pub fn status(&self) -> PaymentStatus {
        // The CHECK constraint guarantees a known value; `failed` (terminal, inert) if it ever were not
        PaymentStatus::parse(&self.status).unwrap_or(PaymentStatus::Failed)
    }

    /// Idempotency key of one provider operation on this payment
    pub fn operation_key(&self, operation: &str) -> String {
        format!("{}:{operation}", self.idempotency_key)
    }

    pub async fn find<'c>(db: impl PgExecutor<'c>, id: i64) -> sqlx::Result<Option<Payment>> {
        sqlx::query_as(concat!("SELECT ", payment_columns!(), " FROM payments WHERE id = $1")).bind(id).fetch_optional(db).await
    }

    pub async fn find_by_provider_id(db: &PgPool, provider: &str, provider_payment_id: &str) -> sqlx::Result<Option<Payment>> {
        sqlx::query_as(concat!("SELECT ", payment_columns!(), " FROM payments WHERE provider = $1 AND provider_payment_id = $2"))
            .bind(provider)
            .bind(provider_payment_id)
            .fetch_optional(db)
            .await
    }

    /// The newest payment of an order (what the order page shows)
    pub async fn latest_for_order(db: &PgPool, order_id: i64) -> sqlx::Result<Option<Payment>> {
        sqlx::query_as(concat!("SELECT ", payment_columns!(), " FROM payments WHERE order_id = $1 ORDER BY id DESC LIMIT 1"))
            .bind(order_id)
            .fetch_optional(db)
            .await
    }

    /// The order's live or successful payment (at most one: unique index), unlocked
    pub async fn live_for_order(db: &PgPool, order_id: i64) -> sqlx::Result<Option<Payment>> {
        sqlx::query_as(concat!(
            "SELECT ",
            payment_columns!(),
            " FROM payments WHERE order_id = $1 AND status IN ('pending', 'requires_action', 'processing', 'succeeded')"
        ))
        .bind(order_id)
        .fetch_optional(db)
        .await
    }

    /// The order's live or successful payment, locked. Callers hold the order's lock first.
    pub async fn lock_live_for_order(tx: &mut Transaction<'_, Postgres>, order_id: i64) -> sqlx::Result<Option<Payment>> {
        sqlx::query_as(concat!(
            "SELECT ",
            payment_columns!(),
            " FROM payments
             WHERE order_id = $1 AND status IN ('pending', 'requires_action', 'processing', 'succeeded')
             FOR UPDATE"
        ))
        .bind(order_id)
        .fetch_optional(&mut **tx)
        .await
    }

    pub async fn lock(tx: &mut Transaction<'_, Postgres>, id: i64) -> sqlx::Result<Option<Payment>> {
        sqlx::query_as(concat!("SELECT ", payment_columns!(), " FROM payments WHERE id = $1 FOR UPDATE"))
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
    }

    pub async fn insert(tx: &mut Transaction<'_, Postgres>, new: &NewPayment<'_>) -> sqlx::Result<Payment> {
        sqlx::query_as(concat!(
            "INSERT INTO payments (order_id, user_id, provider, provider_customer_id, amount_minor, currency,
                                   currency_minor_unit, idempotency_key)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             RETURNING ",
            payment_columns!()
        ))
        .bind(new.order_id)
        .bind(new.user_id)
        .bind(new.provider)
        .bind(new.provider_customer_id)
        .bind(new.amount_minor)
        .bind(new.currency)
        .bind(new.currency_minor_unit)
        .bind(new.idempotency_key)
        .fetch_one(&mut **tx)
        .await
    }

    /// Writes a new state. Status timestamps are kept consistent here, in one place (the CHECK
    /// constraints refuse anything else).
    pub async fn save_state(tx: &mut Transaction<'_, Postgres>, id: i64, state: &PaymentState<'_>) -> sqlx::Result<Payment> {
        sqlx::query_as(concat!(
            "UPDATE payments SET
                status = $2,
                provider_payment_id = COALESCE(provider_payment_id, $3),
                amount_refunded_minor = GREATEST(amount_refunded_minor, $4),
                refund_due = $5,
                failure_code = $6,
                failure_message = $7,
                last_synced_at = now(),
                succeeded_at = CASE WHEN $2 IN ('succeeded', 'refunded') THEN COALESCE(succeeded_at, now()) ELSE succeeded_at END,
                failed_at    = CASE WHEN $2 = 'failed'    THEN COALESCE(failed_at, now())    ELSE NULL END,
                cancelled_at = CASE WHEN $2 = 'cancelled' THEN COALESCE(cancelled_at, now()) ELSE NULL END,
                refunded_at  = CASE WHEN $2 = 'refunded'  THEN COALESCE(refunded_at, now())  ELSE NULL END,
                updated_at = now()
             WHERE id = $1
             RETURNING ",
            payment_columns!()
        ))
        .bind(id)
        .bind(state.status.as_str())
        .bind(state.provider_payment_id)
        .bind(state.amount_refunded_minor)
        .bind(state.refund_due)
        .bind(state.failure_code)
        .bind(state.failure_message)
        .fetch_one(&mut **tx)
        .await
    }

    /// Records that the provider was consulted without anything changing
    pub async fn touch_synced(db: &PgPool, id: i64) -> sqlx::Result<()> {
        sqlx::query("UPDATE payments SET last_synced_at = now() WHERE id = $1").bind(id).execute(db).await?;
        Ok(())
    }

    /// Reconciler queue: open payments nobody heard about for `stale_secs` (missed webhooks,
    /// abandoned checkouts of cancelled orders), younger than `max_age_secs`, oldest first.
    /// The interval grows with age (a sixth of it: 10 minutes, then 4 hours for a day-old
    /// payment), so abandoned checkouts cost a few dozen provider reads, not a thousand.
    pub async fn stale_open(
        db: &PgPool,
        provider: &str,
        stale_secs: f64,
        max_age_secs: f64,
        limit: i64,
    ) -> sqlx::Result<Vec<i64>> {
        sqlx::query_scalar(
            "SELECT id FROM payments
              WHERE status IN ('pending', 'requires_action', 'processing')
                AND COALESCE(last_synced_at, created_at) < now() - GREATEST(make_interval(secs => $1), (now() - created_at) / 6)
                AND created_at > now() - make_interval(secs => $2)
                AND provider = $4
              ORDER BY COALESCE(last_synced_at, created_at)
              LIMIT $3",
        )
        .bind(stale_secs)
        .bind(max_age_secs)
        .bind(limit)
        .bind(provider)
        .fetch_all(db)
        .await
    }

    /// Reconciler queue: refunds still owed, plus open payments of orders that can no longer be
    /// paid (cancelled, or paid another way) and must be cancelled at the provider. Rows touched
    /// in the last `grace_secs` are skipped: the immediate attempt after the change is still on it.
    pub async fn needing_settlement(db: &PgPool, provider: &str, grace_secs: f64, limit: i64) -> sqlx::Result<Vec<i64>> {
        sqlx::query_scalar(
            "(SELECT p.id FROM payments p
               WHERE p.refund_due AND p.provider = $2 AND p.updated_at < now() - make_interval(secs => $3)
               ORDER BY p.updated_at LIMIT $1)
             UNION
             (SELECT p.id FROM payments p JOIN orders o ON o.id = p.order_id
               WHERE p.status IN ('pending', 'requires_action', 'processing') AND o.status <> 'pending' AND p.provider = $2
                 AND o.updated_at < now() - make_interval(secs => $3)
               ORDER BY p.created_at LIMIT $1)",
        )
        .bind(limit)
        .bind(provider)
        .bind(grace_secs)
        .fetch_all(db)
        .await
    }

    pub async fn paginate(db: &PgPool, filter: &PaymentFilter, page: Page) -> sqlx::Result<(Vec<Payment>, i64)> {
        let mut count = QueryBuilder::<Postgres>::new("SELECT count(*) FROM payments");
        filter.push_where(&mut count);
        let total: i64 = count.build_query_scalar().fetch_one(db).await?;

        let mut list = QueryBuilder::<Postgres>::new(concat!("SELECT ", payment_columns!(), " FROM payments"));
        filter.push_where(&mut list);
        list.push(" ORDER BY created_at DESC, id DESC LIMIT ").push_bind(page.limit()).push(" OFFSET ").push_bind(page.offset());
        let payments = list.build_query_as().fetch_all(db).await?;
        Ok((payments, total))
    }
}

pub struct NewPayment<'a> {
    pub order_id: i64,
    pub user_id: i64,
    pub provider: &'a str,
    pub provider_customer_id: Option<&'a str>,
    pub amount_minor: i64,
    pub currency: &'a str,
    pub currency_minor_unit: i16,
    pub idempotency_key: &'a str,
}

/// A payment's state after hearing from the provider
pub struct PaymentState<'a> {
    pub status: PaymentStatus,
    pub provider_payment_id: Option<&'a str>,
    pub amount_refunded_minor: i64,
    pub refund_due: bool,
    pub failure_code: Option<&'a str>,
    pub failure_message: Option<&'a str>,
}

#[derive(Debug, Default)]
pub struct PaymentFilter {
    pub status: Option<PaymentStatus>,
    pub provider: Option<String>,
    pub order_id: Option<i64>,
    pub user_id: Option<i64>,
    pub refund_due: Option<bool>,
}

impl PaymentFilter {
    fn push_where(&self, qb: &mut QueryBuilder<Postgres>) {
        qb.push(" WHERE TRUE");
        if let Some(status) = self.status {
            qb.push(" AND status = ").push_bind(status.as_str());
        }
        if let Some(provider) = &self.provider {
            qb.push(" AND provider = ").push_bind(provider.clone());
        }
        if let Some(order_id) = self.order_id {
            qb.push(" AND order_id = ").push_bind(order_id);
        }
        if let Some(user_id) = self.user_id {
            qb.push(" AND user_id = ").push_bind(user_id);
        }
        if let Some(refund_due) = self.refund_due {
            qb.push(" AND refund_due = ").push_bind(refund_due);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PaymentStatus::{self, *};

    #[test]
    fn statuses_round_trip() {
        for status in PaymentStatus::ALL {
            assert_eq!(PaymentStatus::parse(status.as_str()), Some(status));
            assert_eq!(serde_json::to_string(&status).unwrap(), format!("\"{}\"", status.as_str()));
        }
        assert_eq!(PaymentStatus::parse("paid"), None);
    }

    #[test]
    fn open_payments_follow_the_provider() {
        for from in PaymentStatus::OPEN {
            for to in PaymentStatus::ALL {
                assert_eq!(from.can_become(to), from != to, "{from:?} -> {to:?}");
            }
        }
        // A decline after 3-D Secure sends the customer back to entering a card
        assert!(RequiresAction.can_become(Pending));
    }

    #[test]
    fn settled_payments_only_move_to_a_refund() {
        assert!(Succeeded.can_become(Refunded));
        for to in [Pending, RequiresAction, Processing, Failed, Cancelled, Succeeded] {
            assert!(!Succeeded.can_become(to), "succeeded -> {to:?}");
        }
        for from in [Failed, Cancelled, Refunded] {
            for to in PaymentStatus::ALL {
                assert!(!from.can_become(to), "{from:?} -> {to:?}");
            }
        }
    }
}
