//! Token lifecycle: issue, resolve (Redis first, Postgres on a miss), revoke.
//!
//! Resolving a token on every request must be cheap at 100k users, so the resolved identity
//! is cached in Redis for at most `IDENTITY_CACHE_SECS`. Every event that changes what a token
//! may do (logout, password change, role change, deactivation) deletes the cached entries, so
//! revocation is immediate, not "within 5 minutes".

use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::{
    http::middleware::auth::AuthUser,
    policies::Role,
    state::AppState,
    support::errors::{AppError, AppResult},
};

use super::{
    cache,
    realtime::events::{Event, Topic},
    tokens,
};

const IDENTITY_CACHE_SECS: i64 = 300;
/// `last_used_at` is written at most once per token per minute (not on every request)
const TOUCH_INTERVAL_SECS: u64 = 60;

pub struct IssuedToken {
    pub plain: String,
    pub expires_at: DateTime<Utc>,
}

fn cache_key(hash: &[u8]) -> String {
    cache::key(format_args!("auth:token:{}", hex::encode(hash)))
}

pub async fn issue_token(
    state: &AppState,
    user_id: i64,
    name: &str,
    ip: &str,
    user_agent: Option<&str>,
) -> AppResult<IssuedToken> {
    let token = tokens::generate()?;
    let ttl = chrono::Duration::from_std(state.config.token_ttl).map_err(|e| AppError::Internal(e.into()))?;
    let expires_at = Utc::now() + ttl;
    let user_agent = user_agent.map(|ua| ua.chars().take(255).collect::<String>());

    let mut tx = state.db.begin().await?;
    // Serialises concurrent logins of the same user, so the cap below holds
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE").bind(user_id).execute(&mut *tx).await?;
    // Housekeeping: drop expired tokens, then the oldest beyond the per-user cap
    let mut pruned: Vec<Vec<u8>> =
        sqlx::query_scalar("DELETE FROM personal_access_tokens WHERE user_id = $1 AND expires_at <= now() RETURNING token_hash")
            .bind(user_id)
            .fetch_all(&mut *tx)
            .await?;
    let over_cap: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "DELETE FROM personal_access_tokens WHERE id IN (
             SELECT id FROM personal_access_tokens WHERE user_id = $1
             ORDER BY created_at DESC, id DESC OFFSET $2
         ) RETURNING id, token_hash",
    )
    .bind(user_id)
    .bind((state.config.max_tokens_per_user - 1).max(0))
    .fetch_all(&mut *tx)
    .await?;
    let evicted: Vec<i64> = over_cap.iter().map(|(id, _)| *id).collect();
    pruned.extend(over_cap.into_iter().map(|(_, hash)| hash));
    sqlx::query(
        "INSERT INTO personal_access_tokens (user_id, token_hash, name, ip_address, user_agent, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(user_id)
    .bind(&token.hash[..])
    .bind(name)
    .bind(ip)
    .bind(user_agent)
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    forget_hashes(state, &pruned).await;
    if !evicted.is_empty() {
        // The oldest sessions beyond the cap just ended: close their live connections too
        let event = Event::SessionRevoked { all: false, token_ids: evicted, except: None };
        state.hub.publish(&Topic::User(user_id), &event).await;
    }
    Ok(IssuedToken { plain: token.plain, expires_at })
}

#[derive(sqlx::FromRow)]
struct TokenIdentity {
    token_id: i64,
    expires_at: DateTime<Utc>,
    user_id: i64,
    name: String,
    email: String,
    role: String,
    is_active: bool,
}

/// Resolves a plain bearer token to the user it authenticates
pub async fn resolve(state: &AppState, plain: &str) -> AppResult<AuthUser> {
    if !tokens::is_well_formed(plain) {
        return Err(AppError::Unauthenticated);
    }
    let hash = tokens::hash(plain);
    let key = cache_key(&hash);

    let user = match state.cache.get_json::<AuthUser>(&key).await {
        Some(user) => user,
        None => {
            let row: Option<TokenIdentity> = sqlx::query_as(
                "SELECT t.id AS token_id, t.expires_at, u.id AS user_id, u.name, u.email, u.role, u.is_active
                 FROM personal_access_tokens t JOIN users u ON u.id = t.user_id
                 WHERE t.token_hash = $1",
            )
            .bind(&hash[..])
            .fetch_optional(&state.db)
            .await?;
            let row = row.ok_or(AppError::Unauthenticated)?;
            if !row.is_active {
                return Err(AppError::Unauthenticated);
            }
            let user = AuthUser {
                id: row.user_id,
                name: row.name,
                email: row.email,
                role: Role::parse(&row.role).unwrap_or(Role::User),
                token_id: row.token_id,
                expires_at: row.expires_at,
            };
            let ttl = (user.expires_at - Utc::now()).num_seconds().min(IDENTITY_CACHE_SECS);
            if ttl > 0 {
                state.cache.put_json(&key, &user, ttl as u64).await;
            }
            user
        }
    };

    // Checked on every request, cached or not: the cache entry may outlive the token by < 1s
    if user.expires_at <= Utc::now() {
        return Err(AppError::Unauthenticated);
    }

    touch(state, user.token_id).await;
    Ok(user)
}

async fn touch(state: &AppState, token_id: i64) {
    let mut conn = state.cache.conn();
    let key = cache::key(format_args!("auth:touch:{token_id}"));
    let first: redis::RedisResult<Option<String>> =
        redis::cmd("SET").arg(&key).arg(1).arg("NX").arg("EX").arg(TOUCH_INTERVAL_SECS).query_async(&mut conn).await;
    if matches!(first, Ok(Some(_))) {
        let db = state.db.clone();
        tokio::spawn(async move {
            if let Err(e) = sqlx::query("UPDATE personal_access_tokens SET last_used_at = now() WHERE id = $1")
                .bind(token_id)
                .execute(&db)
                .await
            {
                tracing::warn!(error = %e, "could not record token use");
            }
        });
    }
}

async fn forget_hashes(state: &AppState, hashes: &[Vec<u8>]) {
    let keys: Vec<String> = hashes.iter().map(|h| cache_key(h)).collect();
    state.cache.forget(&keys).await;
}

/// Revokes one token (logout) and closes the WebSockets opened with it
pub async fn revoke_token(state: &AppState, token_id: i64) -> AppResult<()> {
    let revoked: Option<(i64, Vec<u8>)> =
        sqlx::query_as("DELETE FROM personal_access_tokens WHERE id = $1 RETURNING user_id, token_hash")
            .bind(token_id)
            .fetch_optional(&state.db)
            .await?;
    if let Some((user_id, hash)) = revoked {
        forget_hashes(state, &[hash]).await;
        let event = Event::SessionRevoked { all: false, token_ids: vec![token_id], except: None };
        state.hub.publish(&Topic::User(user_id), &event).await;
    }
    Ok(())
}

/// Revokes every token of a user, optionally keeping one (the caller's current session)
pub async fn revoke_user_tokens(state: &AppState, user_id: i64, keep_token_id: Option<i64>) -> AppResult<()> {
    let hashes: Vec<Vec<u8>> = sqlx::query_scalar(
        "DELETE FROM personal_access_tokens WHERE user_id = $1 AND id IS DISTINCT FROM $2 RETURNING token_hash",
    )
    .bind(user_id)
    .bind(keep_token_id)
    .fetch_all(&state.db)
    .await?;
    forget_hashes(state, &hashes).await;
    let event = Event::SessionRevoked { all: true, token_ids: Vec::new(), except: keep_token_id };
    state.hub.publish(&Topic::User(user_id), &event).await;
    Ok(())
}

/// Drops cached identities of a user without revoking (role / profile changed): the next
/// request re-reads the user from Postgres and gets the new permissions immediately
pub async fn forget_user_identities(state: &AppState, user_id: i64) -> AppResult<()> {
    let hashes: Vec<Vec<u8>> = sqlx::query_scalar("SELECT token_hash FROM personal_access_tokens WHERE user_id = $1")
        .bind(user_id)
        .fetch_all(&state.db)
        .await?;
    forget_hashes(state, &hashes).await;
    // Live connections reconnect and pick up the new permissions (or are refused)
    state.hub.publish(&Topic::User(user_id), &Event::SessionChanged {}).await;
    Ok(())
}

/// Deletes expired tokens in batches (run hourly by one replica, see bootstrap)
pub async fn prune_expired(db: &PgPool) -> anyhow::Result<u64> {
    let mut total = 0;
    loop {
        let deleted = sqlx::query(
            "DELETE FROM personal_access_tokens WHERE id IN (
                 SELECT id FROM personal_access_tokens WHERE expires_at <= now() LIMIT 5000
             )",
        )
        .execute(db)
        .await?
        .rows_affected();
        total += deleted;
        if deleted < 5000 {
            return Ok(total);
        }
    }
}
