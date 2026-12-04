//! Global chat: messages, mutes and the moderation audit log.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Postgres, Transaction};

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: i64,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub user_id: i64,
    pub user_name: String,
    pub user_role: String,
}

macro_rules! chat_message_select {
    () => {
        "SELECT m.id, m.body, m.created_at, u.id AS user_id, u.name AS user_name, u.role AS user_role
     FROM chat_messages m JOIN users u ON u.id = m.user_id"
    };
}

impl ChatMessage {
    /// Newest `limit` messages older than `before` (all when `None`), in chronological order
    pub async fn history(db: &PgPool, before: Option<i64>, limit: i64) -> sqlx::Result<Vec<ChatMessage>> {
        let mut rows: Vec<ChatMessage> = sqlx::query_as(concat!(
            chat_message_select!(),
            " WHERE ($1::bigint IS NULL OR m.id < $1) ORDER BY m.id DESC LIMIT $2"
        ))
        .bind(before)
        .bind(limit)
        .fetch_all(db)
        .await?;
        rows.reverse();
        Ok(rows)
    }

    pub async fn create(db: &PgPool, user_id: i64, body: &str) -> sqlx::Result<ChatMessage> {
        sqlx::query_as(
            "WITH m AS (INSERT INTO chat_messages (user_id, body) VALUES ($1, $2) RETURNING id, body, created_at, user_id)
             SELECT m.id, m.body, m.created_at, u.id AS user_id, u.name AS user_name, u.role AS user_role
             FROM m JOIN users u ON u.id = m.user_id",
        )
        .bind(user_id)
        .bind(body)
        .fetch_one(db)
        .await
    }
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Mute {
    pub user_id: i64,
    pub reason: Option<String>,
    /// `None`: until a moderator unmutes
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// A mute as moderators see it in the back office
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct MuteListItem {
    pub user_id: i64,
    pub user_name: String,
    pub user_email: String,
    pub user_role: String,
    pub muted_by: Option<i64>,
    pub muted_by_name: Option<String>,
    pub reason: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// An expired mute is simply ignored; no job has to delete it
macro_rules! mute_active {
    () => {
        "(expires_at IS NULL OR expires_at > now())"
    };
}

impl Mute {
    pub async fn active_for(db: &PgPool, user_id: i64) -> sqlx::Result<Option<Mute>> {
        sqlx::query_as(concat!(
            "SELECT user_id, reason, expires_at, created_at FROM chat_mutes WHERE user_id = $1 AND ",
            mute_active!()
        ))
        .bind(user_id)
        .fetch_optional(db)
        .await
    }

    pub async fn list_active(db: &PgPool) -> sqlx::Result<Vec<MuteListItem>> {
        sqlx::query_as(concat!(
            "SELECT m.user_id, u.name AS user_name, u.email AS user_email, u.role AS user_role, m.muted_by,
                    a.name AS muted_by_name, m.reason, m.expires_at, m.created_at
             FROM chat_mutes m
             JOIN users u ON u.id = m.user_id
             LEFT JOIN users a ON a.id = m.muted_by
             WHERE ",
            mute_active!(),
            "
             ORDER BY m.created_at DESC
             LIMIT 500"
        ))
        .fetch_all(db)
        .await
    }

    /// Mutes (or re-mutes with new terms) and writes the audit entry, in the caller's transaction
    pub async fn upsert(
        tx: &mut Transaction<'_, Postgres>,
        target_id: i64,
        actor_id: i64,
        reason: Option<&str>,
        expires_at: Option<DateTime<Utc>>,
    ) -> sqlx::Result<Mute> {
        let mute: Mute = sqlx::query_as(
            "INSERT INTO chat_mutes (user_id, muted_by, reason, expires_at) VALUES ($1, $2, $3, $4)
             ON CONFLICT (user_id) DO UPDATE
                 SET muted_by = EXCLUDED.muted_by, reason = EXCLUDED.reason, expires_at = EXCLUDED.expires_at, created_at = now()
             RETURNING user_id, reason, expires_at, created_at",
        )
        .bind(target_id)
        .bind(actor_id)
        .bind(reason)
        .bind(expires_at)
        .fetch_one(&mut **tx)
        .await?;
        log(tx, actor_id, target_id, "mute", reason, expires_at).await?;
        Ok(mute)
    }

    /// `false` when the user was not (or no longer) muted
    pub async fn remove(tx: &mut Transaction<'_, Postgres>, target_id: i64, actor_id: i64) -> sqlx::Result<bool> {
        let removed: Option<i64> = sqlx::query_scalar(concat!(
            "DELETE FROM chat_mutes WHERE user_id = $1 RETURNING (",
            mute_active!(),
            ")::int::bigint"
        ))
        .bind(target_id)
        .fetch_optional(&mut **tx)
        .await?;
        let was_active = removed == Some(1);
        if was_active {
            log(tx, actor_id, target_id, "unmute", None, None).await?;
        }
        Ok(was_active)
    }
}

async fn log(
    tx: &mut Transaction<'_, Postgres>,
    actor_id: i64,
    target_id: i64,
    action: &str,
    reason: Option<&str>,
    expires_at: Option<DateTime<Utc>>,
) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO chat_moderation_log (actor_id, target_id, action, reason, expires_at) VALUES ($1, $2, $3, $4, $5)")
        .bind(actor_id)
        .bind(target_id)
        .bind(action)
        .bind(reason)
        .bind(expires_at)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
