//! The WebSocket hub: which local connection listens to which topic, and the Redis pub/sub
//! bus that carries events between API replicas.
//!
//! publish(topic, event) ──PUBLISH shop:ws:<topic>──▶ Redis ──▶ every replica's subscriber
//!                                                            └──▶ local connections on <topic>
//!
//! * Each connection has a bounded queue. A client too slow to drain it is disconnected
//!   (it reconnects and refetches) instead of growing server memory without limit.
//! * The registry lock is a std `Mutex` held only for map operations, never across `.await`.
//! * If Redis cannot be reached, events still reach this replica's connections.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use futures_util::StreamExt;
use redis::aio::ConnectionManager;
use tokio::sync::{Notify, mpsc};

use super::{
    events::{Control, Event, Topic},
    presence::Presence,
};

const CHANNEL_PREFIX: &str = "shop:ws:";
/// Frames queued per connection before it counts as too slow
const QUEUE_CAPACITY: usize = 256;

/// A frame for one or more connections, serialised once
#[derive(Debug)]
pub struct Delivery {
    pub json: Arc<str>,
    pub control: Control,
}

#[derive(Clone)]
pub struct ConnHandle {
    tx: mpsc::Sender<Arc<Delivery>>,
    /// Signalled when the connection must be dropped (slow consumer)
    kick: Arc<Notify>,
}

pub struct Registration {
    pub id: u64,
    pub handle: ConnHandle,
    pub rx: mpsc::Receiver<Arc<Delivery>>,
    pub kicked: Arc<Notify>,
}

struct Inner {
    topics: Mutex<HashMap<String, HashMap<u64, ConnHandle>>>,
    next_id: AtomicU64,
    connections: AtomicUsize,
    client: redis::Client,
    publisher: ConnectionManager,
    presence: Presence,
}

#[derive(Clone)]
pub struct Hub {
    inner: Arc<Inner>,
}

impl Hub {
    pub fn new(client: redis::Client, publisher: ConnectionManager) -> Self {
        Self {
            inner: Arc::new(Inner {
                topics: Mutex::new(HashMap::new()),
                next_id: AtomicU64::new(1),
                connections: AtomicUsize::new(0),
                client,
                presence: Presence::new(publisher.clone()),
                publisher,
            }),
        }
    }

    fn topics(&self) -> std::sync::MutexGuard<'_, HashMap<String, HashMap<u64, ConnHandle>>> {
        // A panic while holding the lock cannot leave the maps half-updated (single inserts /
        // removes), so a poisoned lock is safe to keep using
        self.inner.topics.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn register(&self) -> Registration {
        let (tx, rx) = mpsc::channel(QUEUE_CAPACITY);
        let kick = Arc::new(Notify::new());
        self.inner.connections.fetch_add(1, Ordering::Relaxed);
        Registration {
            id: self.inner.next_id.fetch_add(1, Ordering::Relaxed),
            handle: ConnHandle { tx, kick: kick.clone() },
            rx,
            kicked: kick,
        }
    }

    pub fn subscribe(&self, conn_id: u64, handle: &ConnHandle, topic: &Topic) {
        self.topics().entry(topic.key()).or_default().insert(conn_id, handle.clone());
    }

    pub fn unsubscribe(&self, conn_id: u64, topic: &Topic) {
        let key = topic.key();
        let mut topics = self.topics();
        if let Some(members) = topics.get_mut(&key) {
            members.remove(&conn_id);
            if members.is_empty() {
                topics.remove(&key);
            }
        }
    }

    /// Removes a connection from every topic it joined
    pub fn disconnect<'a>(&self, conn_id: u64, joined: impl IntoIterator<Item = &'a Topic>) {
        {
            let mut topics = self.topics();
            for topic in joined {
                let key = topic.key();
                if let Some(members) = topics.get_mut(&key) {
                    members.remove(&conn_id);
                    if members.is_empty() {
                        topics.remove(&key);
                    }
                }
            }
        }
        self.inner.connections.fetch_sub(1, Ordering::Relaxed);
    }

    /// Who is online, across replicas
    pub fn presence(&self) -> &Presence {
        &self.inner.presence
    }

    pub fn connection_count(&self) -> usize {
        self.inner.connections.load(Ordering::Relaxed)
    }

    fn deliver_local(&self, topic: &str, json: Arc<str>) {
        let delivery = Arc::new(Delivery { control: Control::of(&json), json });
        let topics = self.topics();
        let Some(members) = topics.get(topic) else { return };
        for handle in members.values() {
            match handle.tx.try_send(delivery.clone()) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => handle.kick.notify_one(),
                // The connection is shutting down and will unsubscribe itself
                Err(mpsc::error::TrySendError::Closed(_)) => {}
            }
        }
    }

    /// Sends an event to every connection on `topic`, on every replica
    pub async fn publish(&self, topic: &Topic, event: &Event) {
        let json: Arc<str> = match serde_json::to_string(event) {
            Ok(json) => json.into(),
            Err(e) => {
                tracing::error!(error = %e, "cannot serialise realtime event");
                return;
            }
        };
        let channel = format!("{CHANNEL_PREFIX}{}", topic.key());
        let mut conn = self.inner.publisher.clone();
        let published: redis::RedisResult<i64> =
            redis::cmd("PUBLISH").arg(&channel).arg(json.as_ref()).query_async(&mut conn).await;
        if let Err(e) = published {
            // Degraded: this replica's clients still get it (they dedupe by id if Redis did too)
            tracing::warn!(error = %e, topic = %topic.key(), "realtime bus unavailable, delivering locally only");
            self.deliver_local(&topic.key(), json);
        }
    }

    /// The replica's single bus subscriber, reconnecting with backoff for the life of the process
    pub fn spawn_subscriber(&self) {
        let hub = self.clone();
        tokio::spawn(async move {
            let mut backoff = Duration::from_millis(500);
            let mut connected_before = false;
            loop {
                match hub.listen(connected_before).await {
                    Ok(()) => tracing::warn!("realtime bus subscription ended, reconnecting"),
                    Err(e) => tracing::warn!(error = %e, ?backoff, "realtime bus unavailable, retrying"),
                }
                connected_before = true;
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(10));
            }
        });
    }

    async fn listen(&self, resync: bool) -> redis::RedisResult<()> {
        let mut pubsub = self.inner.client.get_async_pubsub().await?;
        pubsub.psubscribe(format!("{CHANNEL_PREFIX}*")).await?;
        tracing::info!("realtime bus subscribed");
        if resync {
            // Anything published while we were away is lost: tell clients to refetch
            if let Ok(json) = serde_json::to_string(&Event::Resync {}) {
                self.deliver_local(&Topic::Global.key(), json.into());
            }
        }
        let mut messages = pubsub.on_message();
        while let Some(message) = messages.next().await {
            let channel = message.get_channel_name();
            let Some(topic) = channel.strip_prefix(CHANNEL_PREFIX) else { continue };
            match message.get_payload::<String>() {
                Ok(payload) => self.deliver_local(topic, payload.into()),
                Err(e) => tracing::warn!(error = %e, "undecodable realtime payload"),
            }
        }
        Ok(())
    }
}
