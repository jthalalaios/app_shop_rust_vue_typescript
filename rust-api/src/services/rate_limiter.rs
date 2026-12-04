//! Fixed-window rate limiting in Redis, shared by every API replica.
//! INCR + EXPIRE NX run in one MULTI, so a key can never be left without a TTL.

use redis::aio::ConnectionManager;

use crate::support::errors::{AppError, AppResult};

use super::cache;

#[derive(Debug, Clone, Copy)]
pub struct Decision {
    pub allowed: bool,
    pub limit: u64,
    pub remaining: u64,
    pub retry_after: u64,
}

/// What to do when Redis cannot be reached
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnError {
    /// General traffic: keep serving (availability over strictness)
    Allow,
    /// Credential endpoints: refuse, so an outage can never disable brute-force protection
    Deny,
}

#[derive(Clone)]
pub struct RateLimiter {
    conn: ConnectionManager,
}

impl RateLimiter {
    pub fn new(conn: ConnectionManager) -> Self {
        Self { conn }
    }

    pub async fn check(&self, name: &str, max: u64, window_secs: u64) -> redis::RedisResult<Decision> {
        let key = cache::key(format_args!("rl:{name}"));
        let mut conn = self.conn.clone();
        let (count, ttl): (u64, i64) = redis::pipe()
            .atomic()
            .cmd("INCR")
            .arg(&key)
            .cmd("EXPIRE")
            .arg(&key)
            .arg(window_secs)
            .arg("NX")
            .ignore()
            .cmd("TTL")
            .arg(&key)
            .query_async(&mut conn)
            .await?;
        let retry_after = u64::try_from(ttl).unwrap_or(window_secs).max(1);
        Ok(Decision { allowed: count <= max, limit: max, remaining: max.saturating_sub(count), retry_after })
    }

    /// `check`, turned into a 429 (or 503 under `OnError::Deny` when Redis is down)
    pub async fn hit(&self, name: &str, max: u64, window_secs: u64, on_error: OnError) -> AppResult<()> {
        match self.check(name, max, window_secs).await {
            Ok(d) if d.allowed => Ok(()),
            Ok(d) => Err(AppError::TooManyRequests { retry_after: d.retry_after, message: None }),
            Err(e) => {
                tracing::error!(limiter = name, error = %e, "rate limiter unavailable");
                match on_error {
                    OnError::Allow => Ok(()),
                    OnError::Deny => Err(AppError::Unavailable),
                }
            }
        }
    }
}
