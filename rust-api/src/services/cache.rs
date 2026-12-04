//! Redis cache (Laravel's Cache facade). The cache is an optimisation, never a dependency:
//! a Redis failure is logged and treated as a miss, so the API keeps serving from Postgres.
//!
//! Collections (product listings) are invalidated with a version number in the key: bumping
//! `ver:products` orphans every cached page at once and the old entries expire by TTL.

use redis::{AsyncCommands, aio::ConnectionManager};
use serde::{Serialize, de::DeserializeOwned};

pub const PREFIX: &str = "shop:";

pub fn key(parts: std::fmt::Arguments<'_>) -> String {
    format!("{PREFIX}{parts}")
}

#[derive(Clone)]
pub struct Cache {
    conn: ConnectionManager,
}

impl Cache {
    pub fn new(conn: ConnectionManager) -> Self {
        Self { conn }
    }

    /// A clone of the multiplexed connection (cheap; it is shared, not a new socket)
    pub fn conn(&self) -> ConnectionManager {
        self.conn.clone()
    }

    pub async fn get_json<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let mut conn = self.conn.clone();
        match conn.get::<_, Option<String>>(key).await {
            Ok(Some(raw)) => match serde_json::from_str(&raw) {
                Ok(v) => Some(v),
                Err(e) => {
                    tracing::warn!(key, error = %e, "dropping undecodable cache entry");
                    let _: Result<(), _> = conn.del(key).await;
                    None
                }
            },
            Ok(None) => None,
            Err(e) => {
                tracing::warn!(key, error = %e, "cache read failed");
                None
            }
        }
    }

    pub async fn put_json<T: Serialize>(&self, key: &str, value: &T, ttl_secs: u64) {
        if ttl_secs == 0 {
            return;
        }
        let Ok(raw) = serde_json::to_string(value) else { return };
        let mut conn = self.conn.clone();
        let res: redis::RedisResult<()> =
            redis::cmd("SET").arg(key).arg(raw).arg("EX").arg(ttl_secs).query_async(&mut conn).await;
        if let Err(e) = res {
            tracing::warn!(key, error = %e, "cache write failed");
        }
    }

    pub async fn forget(&self, keys: &[String]) {
        if keys.is_empty() {
            return;
        }
        let mut conn = self.conn.clone();
        if let Err(e) = redis::cmd("DEL").arg(keys).query_async::<()>(&mut conn).await {
            tracing::warn!(error = %e, "cache delete failed");
        }
    }

    /// Current version of a collection namespace; `None` when Redis is unavailable, in
    /// which case callers must bypass the cache (a stale version could serve stale data)
    pub async fn version(&self, namespace: &str) -> Option<u64> {
        // Bound first: a format_args! temporary held across .await makes the future !Send
        let version_key = key(format_args!("ver:{namespace}"));
        let mut conn = self.conn.clone();
        match conn.get::<_, Option<u64>>(&version_key).await {
            Ok(v) => Some(v.unwrap_or(0)),
            Err(e) => {
                tracing::warn!(namespace, error = %e, "cache version read failed");
                None
            }
        }
    }

    pub async fn bump(&self, namespace: &str) {
        let version_key = key(format_args!("ver:{namespace}"));
        let mut conn = self.conn.clone();
        if let Err(e) = conn.incr::<_, _, u64>(&version_key, 1).await {
            tracing::warn!(namespace, error = %e, "cache version bump failed");
        }
    }

    pub async fn ping(&self) -> bool {
        let mut conn = self.conn.clone();
        redis::cmd("PING").query_async::<String>(&mut conn).await.is_ok()
    }
}
