//! Order support conversations and their messages.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder, Transaction};

use crate::support::pagination::Page;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConversationStatus {
    Waiting,
    Active,
    Closed,
}

impl ConversationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ConversationStatus::Waiting => "waiting",
            ConversationStatus::Active => "active",
            ConversationStatus::Closed => "closed",
        }
    }
}

/// Which conversations a staff member lists
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SupportScope {
    /// Conversations I opened as a customer (the only scope customers have)
    Own,
    /// Waiting for an operator, oldest first
    Queue,
    /// Accepted by me
    Mine,
    All,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Conversation {
    pub id: i64,
    pub order_id: i64,
    pub customer_id: i64,
    pub customer_name: String,
    pub operator_id: Option<i64>,
    pub operator_name: Option<String>,
    pub status: String,
    pub subject: String,
    pub created_at: DateTime<Utc>,
    pub accepted_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

impl Conversation {
    pub fn is_closed(&self) -> bool {
        self.status == ConversationStatus::Closed.as_str()
    }
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct SupportMessage {
    pub id: i64,
    pub conversation_id: i64,
    pub sender_id: Option<i64>,
    pub sender_name: Option<String>,
    pub sender_role: Option<String>,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

macro_rules! conversation_select {
    () => {
        "SELECT c.id, c.order_id, c.customer_id, cu.name AS customer_name, c.operator_id, op.name AS operator_name,
        c.status, c.subject, c.created_at, c.accepted_at, c.closed_at, c.updated_at
     FROM support_conversations c
     JOIN users cu ON cu.id = c.customer_id
     LEFT JOIN users op ON op.id = c.operator_id"
    };
}
const SELECT: &str = conversation_select!();

#[derive(Debug, Default)]
pub struct ConversationFilter {
    pub customer_id: Option<i64>,
    pub operator_id: Option<i64>,
    pub status: Option<ConversationStatus>,
}

impl ConversationFilter {
    fn push_where(&self, qb: &mut QueryBuilder<Postgres>) {
        qb.push(" WHERE TRUE");
        if let Some(id) = self.customer_id {
            qb.push(" AND c.customer_id = ").push_bind(id);
        }
        if let Some(id) = self.operator_id {
            qb.push(" AND c.operator_id = ").push_bind(id);
        }
        if let Some(status) = self.status {
            qb.push(" AND c.status = ").push_bind(status.as_str());
        }
    }
}

/// What `open` did
pub enum Opened {
    Created(Conversation),
    /// The order already had an open conversation: the client continues that one
    Existing(Conversation),
}

impl Conversation {
    pub async fn find(db: &PgPool, id: i64) -> sqlx::Result<Option<Conversation>> {
        sqlx::query_as(concat!(conversation_select!(), " WHERE c.id = $1")).bind(id).fetch_optional(db).await
    }

    /// Waiting: oldest first (fair queue). Otherwise most recent first.
    pub async fn paginate(db: &PgPool, filter: &ConversationFilter, page: Page) -> sqlx::Result<(Vec<Conversation>, i64)> {
        let mut count = QueryBuilder::<Postgres>::new("SELECT count(*) FROM support_conversations c");
        filter.push_where(&mut count);
        let total: i64 = count.build_query_scalar().fetch_one(db).await?;

        let mut list = QueryBuilder::<Postgres>::new(SELECT);
        filter.push_where(&mut list);
        list.push(if filter.status == Some(ConversationStatus::Waiting) {
            " ORDER BY c.created_at ASC, c.id ASC"
        } else {
            " ORDER BY c.updated_at DESC, c.id DESC"
        });
        list.push(" LIMIT ").push_bind(page.limit()).push(" OFFSET ").push_bind(page.offset());
        Ok((list.build_query_as().fetch_all(db).await?, total))
    }

    /// Opens a conversation for an order with its first message, or returns the open one.
    /// The partial unique index makes this race free: two concurrent opens yield one row.
    pub async fn open(
        tx: &mut Transaction<'_, Postgres>,
        order_id: i64,
        customer_id: i64,
        subject: &str,
    ) -> sqlx::Result<Opened> {
        let created: Option<i64> = sqlx::query_scalar(
            "INSERT INTO support_conversations (order_id, customer_id, subject) VALUES ($1, $2, $3)
             ON CONFLICT (order_id) WHERE status <> 'closed' DO NOTHING
             RETURNING id",
        )
        .bind(order_id)
        .bind(customer_id)
        .bind(subject)
        .fetch_optional(&mut **tx)
        .await?;

        match created {
            Some(id) => {
                sqlx::query("INSERT INTO support_messages (conversation_id, sender_id, body) VALUES ($1, $2, $3)")
                    .bind(id)
                    .bind(customer_id)
                    .bind(subject)
                    .execute(&mut **tx)
                    .await?;
                let conversation =
                    sqlx::query_as(concat!(conversation_select!(), " WHERE c.id = $1")).bind(id).fetch_one(&mut **tx).await?;
                Ok(Opened::Created(conversation))
            }
            None => {
                let conversation =
                    sqlx::query_as(concat!(conversation_select!(), " WHERE c.order_id = $1 AND c.status <> 'closed'"))
                        .bind(order_id)
                        .fetch_one(&mut **tx)
                        .await?;
                Ok(Opened::Existing(conversation))
            }
        }
    }

    /// Claims a waiting conversation. A single conditional UPDATE: of N operators clicking
    /// "accept" at once exactly one gets `Some`, the others `None`.
    pub async fn accept(db: &PgPool, id: i64, operator_id: i64) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar(
            "UPDATE support_conversations
             SET status = 'active', operator_id = $2, accepted_at = now(), updated_at = now()
             WHERE id = $1 AND status = 'waiting' AND customer_id <> $2
             RETURNING id",
        )
        .bind(id)
        .bind(operator_id)
        .fetch_optional(db)
        .await
    }

    /// `None` when it was already closed
    pub async fn close(db: &PgPool, id: i64, closed_by: i64) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar(
            "UPDATE support_conversations SET status = 'closed', closed_by = $2, closed_at = now(), updated_at = now()
             WHERE id = $1 AND status <> 'closed'
             RETURNING id",
        )
        .bind(id)
        .bind(closed_by)
        .fetch_optional(db)
        .await
    }

    /// Ids of the open conversations a user takes part in (rejoined after a reconnect)
    pub async fn open_ids_for(db: &PgPool, user_id: i64) -> sqlx::Result<Vec<i64>> {
        sqlx::query_scalar(
            "SELECT id FROM support_conversations
             WHERE status <> 'closed' AND (customer_id = $1 OR operator_id = $1)
             ORDER BY id DESC LIMIT 50",
        )
        .bind(user_id)
        .fetch_all(db)
        .await
    }
}

macro_rules! support_message_select {
    () => {
        "SELECT m.id, m.conversation_id, m.sender_id, u.name AS sender_name, u.role AS sender_role,
        m.body, m.created_at
     FROM support_messages m LEFT JOIN users u ON u.id = m.sender_id"
    };
}

impl SupportMessage {
    /// The latest `limit` messages, chronological
    pub async fn list(db: &PgPool, conversation_id: i64, limit: i64) -> sqlx::Result<Vec<SupportMessage>> {
        let mut rows: Vec<SupportMessage> =
            sqlx::query_as(concat!(support_message_select!(), " WHERE m.conversation_id = $1 ORDER BY m.id DESC LIMIT $2"))
                .bind(conversation_id)
                .bind(limit)
                .fetch_all(db)
                .await?;
        rows.reverse();
        Ok(rows)
    }

    /// Appends a message if `sender_id` may still write to the conversation: the customer
    /// while it is open, the accepting operator while it is active. The conversation row is
    /// locked, so a concurrent close cannot slip in between the check and the insert.
    /// `FOR NO KEY UPDATE`, not `FOR SHARE`: the row is updated below, and two senders that
    /// both held a share lock would deadlock upgrading it; this way they simply queue.
    /// `Ok(None)`: not allowed (closed, not a participant, or no longer assigned).
    pub async fn create(
        tx: &mut Transaction<'_, Postgres>,
        conversation_id: i64,
        sender_id: i64,
        body: &str,
    ) -> sqlx::Result<Option<SupportMessage>> {
        let allowed: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM support_conversations
             WHERE id = $1 AND status <> 'closed'
               AND (customer_id = $2 OR (status = 'active' AND operator_id = $2))
             FOR NO KEY UPDATE",
        )
        .bind(conversation_id)
        .bind(sender_id)
        .fetch_optional(&mut **tx)
        .await?;
        if allowed.is_none() {
            return Ok(None);
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO support_messages (conversation_id, sender_id, body) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(conversation_id)
        .bind(sender_id)
        .bind(body)
        .fetch_one(&mut **tx)
        .await?;
        sqlx::query("UPDATE support_conversations SET updated_at = now() WHERE id = $1")
            .bind(conversation_id)
            .execute(&mut **tx)
            .await?;
        let message =
            sqlx::query_as(concat!(support_message_select!(), " WHERE m.id = $1")).bind(id).fetch_one(&mut **tx).await?;
        Ok(Some(message))
    }
}
