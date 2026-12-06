use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder};

use crate::support::{pagination::Page, validation::escape_like};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrderStatus {
    Pending,
    Paid,
    Shipped,
    Delivered,
    Cancelled,
}

impl OrderStatus {
    pub const ALL: [OrderStatus; 5] =
        [OrderStatus::Pending, OrderStatus::Paid, OrderStatus::Shipped, OrderStatus::Delivered, OrderStatus::Cancelled];

    pub fn as_str(self) -> &'static str {
        match self {
            OrderStatus::Pending => "pending",
            OrderStatus::Paid => "paid",
            OrderStatus::Shipped => "shipped",
            OrderStatus::Delivered => "delivered",
            OrderStatus::Cancelled => "cancelled",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }

    /// The order lifecycle. Anything not listed is rejected (no skipping, no resurrection).
    pub fn can_become(self, next: OrderStatus) -> bool {
        use OrderStatus::*;
        matches!(
            (self, next),
            (Pending, Paid) | (Pending, Cancelled) | (Paid, Shipped) | (Paid, Cancelled) | (Shipped, Delivered)
        )
    }
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Order {
    pub id: i64,
    pub user_id: i64,
    pub user_name: String,
    pub user_email: String,
    pub status: String,
    /// Base currency (EUR) total, in cents: what revenue reports add up
    pub total_cents: i64,
    /// The currency the customer chose, the exact rate used and the total they were charged
    pub currency: String,
    pub exchange_rate: String,
    pub currency_minor_unit: i16,
    pub currency_total_minor: i64,
    pub item_count: i64,
    pub shipping_name: String,
    pub shipping_address: String,
    pub shipping_city: String,
    pub shipping_postal_code: String,
    pub notes: Option<String>,
    /// Unpaid past this, the order is cancelled and its stock released (`None`: no deadline)
    pub payment_due_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct OrderItem {
    pub id: i64,
    pub product_id: Option<i64>,
    pub product_name: String,
    pub unit_price_cents: i64,
    pub quantity: i32,
    pub line_total_cents: i64,
    pub currency_unit_price_minor: i64,
    pub currency_line_total_minor: i64,
}

const SELECT: &str = "SELECT o.id, o.user_id, u.name AS user_name, u.email AS user_email, o.status, o.total_cents,
        o.currency::text AS currency, trim_scale(o.exchange_rate)::text AS exchange_rate, o.currency_minor_unit,
        o.currency_total_minor,
        (SELECT COALESCE(sum(i.quantity), 0)::bigint FROM order_items i WHERE i.order_id = o.id) AS item_count,
        o.shipping_name, o.shipping_address, o.shipping_city, o.shipping_postal_code, o.notes, o.payment_due_at, o.created_at, o.updated_at
     FROM orders o JOIN users u ON u.id = o.user_id";

#[derive(Debug, Default)]
pub struct OrderFilter {
    pub user_id: Option<i64>,
    pub status: Option<OrderStatus>,
    /// Customer email (staff search)
    pub email: Option<String>,
}

impl OrderFilter {
    fn push_where(&self, qb: &mut QueryBuilder<Postgres>) {
        qb.push(" WHERE TRUE");
        if let Some(user_id) = self.user_id {
            qb.push(" AND o.user_id = ").push_bind(user_id);
        }
        if let Some(status) = self.status {
            qb.push(" AND o.status = ").push_bind(status.as_str());
        }
        if let Some(email) = &self.email {
            qb.push(" AND u.email ILIKE ").push_bind(format!("%{}%", escape_like(email)));
        }
    }
}

impl Order {
    pub async fn paginate(db: &PgPool, filter: &OrderFilter, page: Page) -> sqlx::Result<(Vec<Order>, i64)> {
        let mut count = QueryBuilder::<Postgres>::new("SELECT count(*) FROM orders o JOIN users u ON u.id = o.user_id");
        filter.push_where(&mut count);
        let total: i64 = count.build_query_scalar().fetch_one(db).await?;

        let mut list = QueryBuilder::<Postgres>::new(SELECT);
        filter.push_where(&mut list);
        list.push(" ORDER BY o.created_at DESC, o.id DESC LIMIT ")
            .push_bind(page.limit())
            .push(" OFFSET ")
            .push_bind(page.offset());
        let orders = list.build_query_as().fetch_all(db).await?;
        Ok((orders, total))
    }

    pub async fn find(db: &PgPool, id: i64) -> sqlx::Result<Option<Order>> {
        let mut qb = QueryBuilder::<Postgres>::new(SELECT);
        qb.push(" WHERE o.id = ").push_bind(id);
        qb.build_query_as().fetch_optional(db).await
    }

    pub async fn items(db: &PgPool, order_id: i64) -> sqlx::Result<Vec<OrderItem>> {
        sqlx::query_as(
            "SELECT id, product_id, product_name, unit_price_cents, quantity, unit_price_cents * quantity AS line_total_cents,
                 currency_unit_price_minor, currency_unit_price_minor * quantity AS currency_line_total_minor
             FROM order_items WHERE order_id = $1 ORDER BY id",
        )
        .bind(order_id)
        .fetch_all(db)
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::OrderStatus::*;

    #[test]
    fn lifecycle() {
        assert!(Pending.can_become(Paid));
        assert!(Paid.can_become(Cancelled));
        assert!(Shipped.can_become(Delivered));
        assert!(!Shipped.can_become(Cancelled));
        assert!(!Delivered.can_become(Pending));
        assert!(!Cancelled.can_become(Paid));
        assert!(!Pending.can_become(Pending));
    }
}
