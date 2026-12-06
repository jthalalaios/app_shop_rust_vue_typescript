//! Who is online: signed-in people with at least one open WebSocket, on any API replica.
//!
//! Redis holds the cluster-wide view; each replica only ever writes about its own connections:
//!
//! * `shop:presence`              ZSET  user id -> last heartbeat (unix seconds, newest replica wins)
//! * `shop:presence:u:<id>`       HASH  replica id -> last heartbeat (which replicas hold the user)
//! * `shop:presence:p:<id>`       JSON  `{id, name, role}`, what the online list shows
//!
//! Every key expires on its own, so a replica that dies (no clean disconnect) drops out of the
//! list within `STALE_AFTER` without anyone cleaning up after it. A user is announced offline
//! only once no replica holds them, so closing one of two tabs on different replicas does not
//! flicker. Joins and leaves on different replicas can still race; clients re-read the snapshot
//! now and then, which heals any missed or reordered event.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use chrono::Utc;
use redis::aio::ConnectionManager;
use serde::{Deserialize, Serialize};

use crate::policies::Role;

const ONLINE_KEY: &str = "shop:presence";
/// How often a replica re-asserts its users
pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(20);
/// Not re-asserted for this long: gone (a replica crashed or lost Redis)
const STALE_AFTER_SECS: i64 = 60;
/// Per-user keys outlive a few missed heartbeats, then vanish by themselves
const KEY_TTL_SECS: i64 = 90;
/// Most people one snapshot reads (beyond it, only the count is exact)
const SNAPSHOT_SCAN: isize = 2_000;
/// Most regular members one snapshot lists; staff are always listed
const MAX_MEMBERS_LISTED: usize = 500;

/// One person on the online list: the public name only, never the email
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineUser {
    pub id: i64,
    pub name: String,
    pub role: Role,
}

/// The online list, grouped the way the chat shows it
#[derive(Debug, Default, Serialize)]
pub struct PresenceSnapshot {
    /// Everyone online, listed or not
    pub total: u64,
    pub administrators: Vec<OnlineUser>,
    pub operators: Vec<OnlineUser>,
    pub members: Vec<OnlineUser>,
    /// More members are online than listed
    pub members_truncated: bool,
}

impl PresenceSnapshot {
    fn from_users(total: u64, mut users: Vec<OnlineUser>) -> Self {
        users.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        users.dedup_by_key(|u| u.id);
        let mut snapshot = PresenceSnapshot { total: total.max(users.len() as u64), ..Default::default() };
        for user in users {
            match user.role {
                Role::Admin => snapshot.administrators.push(user),
                Role::Operator => snapshot.operators.push(user),
                Role::User if snapshot.members.len() < MAX_MEMBERS_LISTED => snapshot.members.push(user),
                Role::User => snapshot.members_truncated = true,
            }
        }
        snapshot
    }
}

struct Local {
    connections: usize,
    profile: OnlineUser,
}

#[derive(Clone)]
pub struct Presence {
    inner: Arc<Inner>,
}

struct Inner {
    /// This process, for the per-user replica hashes
    replica: String,
    conn: ConnectionManager,
    local: Mutex<HashMap<i64, Local>>,
}

fn user_key(id: i64) -> String {
    format!("{ONLINE_KEY}:u:{id}")
}

fn profile_key(id: i64) -> String {
    format!("{ONLINE_KEY}:p:{id}")
}

fn now() -> i64 {
    Utc::now().timestamp()
}

impl Presence {
    pub fn new(conn: ConnectionManager) -> Self {
        let mut bytes = [0u8; 8];
        // A clash would only merge two replicas' bookkeeping for a user; time is a fine fallback
        let replica = match getrandom::fill(&mut bytes) {
            Ok(()) => hex::encode(bytes),
            Err(_) => format!("{:x}", Utc::now().timestamp_nanos_opt().unwrap_or_default()),
        };
        Self { inner: Arc::new(Inner { replica, conn, local: Mutex::new(HashMap::new()) }) }
    }

    fn local(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Local>> {
        // Single inserts / removes: a poisoned lock cannot hold a half-updated map
        self.inner.local.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A connection of `user` opened on this replica. True when it is the user's first one here:
    /// the caller announces them (clients treat a repeated announcement as an update).
    pub async fn connected(&self, user: OnlineUser) -> bool {
        let first = {
            let mut local = self.local();
            let entry = local.entry(user.id).or_insert_with(|| Local { connections: 0, profile: user.clone() });
            entry.connections += 1;
            // A rename or role change shows up with the next connection
            entry.profile = user.clone();
            entry.connections == 1
        };
        if let Err(e) = self.assert_online(&[user]).await {
            // The next heartbeat retries; until then this user is missing from snapshots only
            tracing::warn!(error = %e, "presence store unavailable");
        }
        first
    }

    /// A connection of `user_id` closed on this replica. True when the user is now offline
    /// everywhere: the caller announces it.
    pub async fn disconnected(&self, user_id: i64) -> bool {
        {
            let mut local = self.local();
            let Some(entry) = local.get_mut(&user_id) else { return false };
            entry.connections = entry.connections.saturating_sub(1);
            if entry.connections > 0 {
                return false;
            }
            local.remove(&user_id);
        }
        let offline = match self.forget(user_id).await {
            Ok(offline) => offline,
            Err(e) => {
                // Cannot tell: say nothing, the keys expire and snapshots drop the user
                tracing::warn!(error = %e, user_id, "presence store unavailable");
                false
            }
        };
        // Reconnected here while Redis was answering (a page reload): still online
        offline && !self.local().contains_key(&user_id)
    }

    /// Removes this replica's claim on the user; true when no other replica holds them
    async fn forget(&self, user_id: i64) -> redis::RedisResult<bool> {
        let mut conn = self.inner.conn.clone();
        let key = user_key(user_id);
        let (_, holders): ((), HashMap<String, i64>) =
            redis::pipe().hdel(&key, &self.inner.replica).hgetall(&key).query_async(&mut conn).await?;
        let cutoff = now() - STALE_AFTER_SECS;
        if holders.values().any(|&seen| seen >= cutoff) {
            return Ok(false);
        }
        let _: () = redis::pipe().zrem(ONLINE_KEY, user_id).del(&key).query_async(&mut conn).await?;
        Ok(true)
    }

    /// Writes (or refreshes) these users as held by this replica
    async fn assert_online(&self, users: &[OnlineUser]) -> redis::RedisResult<()> {
        if users.is_empty() {
            return Ok(());
        }
        let seen = now();
        let mut pipe = redis::pipe();
        for user in users {
            let key = user_key(user.id);
            let profile = serde_json::to_string(user).unwrap_or_default();
            pipe.hset(&key, &self.inner.replica, seen)
                .ignore()
                .expire(&key, KEY_TTL_SECS)
                .ignore()
                .set_ex(profile_key(user.id), profile, KEY_TTL_SECS as u64)
                .ignore()
                .cmd("ZADD")
                .arg(ONLINE_KEY)
                .arg("GT")
                .arg(seen)
                .arg(user.id)
                .ignore();
        }
        // Users of crashed replicas, never disconnected cleanly
        pipe.cmd("ZREMRANGEBYSCORE").arg(ONLINE_KEY).arg("-inf").arg(seen - STALE_AFTER_SECS).ignore();
        let mut conn = self.inner.conn.clone();
        pipe.query_async(&mut conn).await
    }

    /// Re-asserts this replica's users for the life of the process
    pub fn spawn_heartbeat(&self) {
        let presence = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(HEARTBEAT_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let users: Vec<OnlineUser> = presence.local().values().map(|l| l.profile.clone()).collect();
                for chunk in users.chunks(200) {
                    if let Err(e) = presence.assert_online(chunk).await {
                        tracing::warn!(error = %e, "presence heartbeat failed");
                        break;
                    }
                }
            }
        });
    }

    /// Everyone online right now, on every replica
    pub async fn snapshot(&self) -> redis::RedisResult<PresenceSnapshot> {
        let mut conn = self.inner.conn.clone();
        let cutoff = now() - STALE_AFTER_SECS;
        let (total, ids): (u64, Vec<i64>) = redis::pipe()
            .zcount(ONLINE_KEY, cutoff, "+inf")
            .cmd("ZRANGE")
            .arg(ONLINE_KEY)
            .arg("+inf")
            .arg(cutoff)
            .arg("BYSCORE")
            .arg("REV")
            .arg("LIMIT")
            .arg(0)
            .arg(SNAPSHOT_SCAN)
            .query_async(&mut conn)
            .await?;
        if ids.is_empty() {
            return Ok(PresenceSnapshot::default());
        }
        let keys: Vec<String> = ids.iter().map(|&id| profile_key(id)).collect();
        let profiles: Vec<Option<String>> = redis::cmd("MGET").arg(&keys).query_async(&mut conn).await?;
        let users = profiles.into_iter().flatten().filter_map(|json| serde_json::from_str::<OnlineUser>(&json).ok()).collect();
        Ok(PresenceSnapshot::from_users(total, users))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: i64, name: &str, role: Role) -> OnlineUser {
        OnlineUser { id, name: name.into(), role }
    }

    #[test]
    fn snapshot_groups_sorts_and_dedupes() {
        let snapshot = PresenceSnapshot::from_users(
            5,
            vec![
                user(3, "zoe", Role::User),
                user(1, "Admin", Role::Admin),
                user(2, "Olga", Role::Operator),
                user(4, "anna", Role::User),
                user(3, "zoe", Role::User),
            ],
        );
        assert_eq!(snapshot.total, 5);
        assert_eq!(snapshot.administrators, vec![user(1, "Admin", Role::Admin)]);
        assert_eq!(snapshot.operators, vec![user(2, "Olga", Role::Operator)]);
        // Case-insensitive by name, each person once
        assert_eq!(snapshot.members, vec![user(4, "anna", Role::User), user(3, "zoe", Role::User)]);
        assert!(!snapshot.members_truncated);
    }

    #[test]
    fn members_are_capped_staff_never() {
        let mut users: Vec<OnlineUser> =
            (0..MAX_MEMBERS_LISTED as i64 + 10).map(|i| user(i + 100, &format!("m{i:04}"), Role::User)).collect();
        users.push(user(1, "boss", Role::Admin));
        let snapshot = PresenceSnapshot::from_users(0, users);
        assert_eq!(snapshot.members.len(), MAX_MEMBERS_LISTED);
        assert!(snapshot.members_truncated);
        assert_eq!(snapshot.administrators.len(), 1);
        // The count never claims fewer people than are listed
        assert_eq!(snapshot.total, MAX_MEMBERS_LISTED as u64 + 11);
    }
}
