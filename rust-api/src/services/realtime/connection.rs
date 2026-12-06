//! One WebSocket connection: subscriptions, the client protocol, heartbeats and shutdown.
//!
//! Client -> server frames (JSON):
//!   {"type": "chat.send",     "ref": "c1", "body": "hi"}
//!   {"type": "support.send",  "ref": "c2", "conversation_id": 7, "body": "..."}
//!   {"type": "support.join",  "ref": "c3", "conversation_id": 7}
//!   {"type": "support.leave", "conversation_id": 7}
//!   {"type": "ping",          "ref": "c4"}
//! Server -> client: events (`events::Event`), plus
//!   {"type": "hello", "data": {...}}
//!   {"type": "ack",   "ref": "c1", "data": {...}}
//!   {"type": "error", "ref": "c1", "status": 429, "error": {"message", "code", "retry_after"?, "errors"?}}
//!
//! Close codes: 4001 session ended (sign in again), 4002 session changed (reconnect),
//! 1008 protocol abuse, 1013 too slow (reconnect), 1001 server shutting down.

use std::{collections::HashSet, sync::Arc, time::Duration};

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use chrono::Utc;
use futures_util::{
    SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::{
    sync::{Notify, mpsc},
    time::{Instant, MissedTickBehavior},
};

use super::{
    events::{Control, Event, Topic},
    hub::{ConnHandle, Delivery, Hub, Registration},
    presence::OnlineUser,
};
use crate::{
    http::{
        middleware::auth::AuthUser,
        requests::{ChatMessageRequest, SupportMessageRequest},
    },
    models::support::Conversation,
    policies::Permission,
    services::{chat, support},
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        validation::{FormRequest, into_app_error},
    },
};

const PING_EVERY: Duration = Duration::from_secs(25);
/// No frame at all (pongs included) for this long: the peer is gone
const IDLE_LIMIT: Duration = Duration::from_secs(70);
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Inbound budget: bursts of 20 frames, 2 per second sustained
const BUDGET_CAPACITY: f64 = 20.0;
const BUDGET_REFILL_PER_SEC: f64 = 2.0;
/// Over-budget frames tolerated before the connection is dropped
const MAX_VIOLATIONS: u32 = 30;
const MAX_JOINED_CONVERSATIONS: usize = 60;

pub const CLOSE_SESSION_ENDED: u16 = 4001;
pub const CLOSE_SESSION_CHANGED: u16 = 4002;
const CLOSE_POLICY: u16 = 1008;
const CLOSE_TRY_AGAIN: u16 = 1013;
const CLOSE_NORMAL: u16 = 1000;

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
enum ClientFrame {
    #[serde(rename = "chat.send")]
    ChatSend {
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        body: String,
    },
    #[serde(rename = "support.send")]
    SupportSend {
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        conversation_id: i64,
        body: String,
    },
    #[serde(rename = "support.join")]
    SupportJoin {
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        conversation_id: i64,
    },
    #[serde(rename = "support.leave")]
    SupportLeave {
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        conversation_id: i64,
    },
    #[serde(rename = "ping")]
    Ping {
        #[serde(rename = "ref", default)]
        reference: Option<String>,
    },
}

#[derive(Serialize)]
struct Hello<'a> {
    user: HelloUser<'a>,
    permissions: &'static [Permission],
    chat_cooldown_seconds: u64,
    conversations: Vec<i64>,
    server_time: chrono::DateTime<Utc>,
}

#[derive(Serialize)]
struct HelloUser<'a> {
    id: i64,
    name: &'a str,
    role: crate::policies::Role,
}

/// Token bucket for inbound frames
struct Budget {
    tokens: f64,
    last: Instant,
    violations: u32,
}

impl Budget {
    fn new() -> Self {
        Self { tokens: BUDGET_CAPACITY, last: Instant::now(), violations: 0 }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.last).as_secs_f64() * BUDGET_REFILL_PER_SEC).min(BUDGET_CAPACITY);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            self.violations += 1;
            false
        }
    }
}

fn validated<T: FormRequest>(mut value: T) -> AppResult<T> {
    value.prepare();
    value.validate().map_err(into_app_error)?;
    Ok(value)
}

/// A client correlation id is echoed back verbatim: keep it short and printable
fn clean_ref(reference: Option<String>) -> Option<String> {
    reference.filter(|r| r.len() <= 64 && r.bytes().all(|b| b.is_ascii_graphic()))
}

struct Session {
    state: AppState,
    hub: Hub,
    user: AuthUser,
    conn_id: u64,
    handle: ConnHandle,
    joined: HashSet<Topic>,
    sink: SplitSink<WebSocket, Message>,
    budget: Budget,
}

/// Why the loop ended, and what to tell the client
struct Exit(u16, &'static str);

pub async fn run(state: AppState, socket: WebSocket, user: AuthUser) {
    let hub = state.hub.clone();
    let Registration { id, handle, rx, kicked } = hub.register();
    let (sink, stream) = socket.split();
    let mut session =
        Session { state, hub: hub.clone(), user, conn_id: id, handle, joined: HashSet::new(), sink, budget: Budget::new() };

    let me = OnlineUser { id: session.user.id, name: session.user.name.clone(), role: session.user.role };
    if hub.presence().connected(me.clone()).await {
        hub.publish(&Topic::Global, &Event::PresenceJoined { id: me.id, name: me.name, role: me.role }).await;
    }

    let exit = session.serve(stream, rx, kicked).await;
    hub.disconnect(session.conn_id, session.joined.iter());
    if hub.presence().disconnected(session.user.id).await {
        hub.publish(&Topic::Global, &Event::PresenceLeft { id: session.user.id }).await;
    }
    tracing::debug!(user_id = session.user.id, code = exit.0, reason = exit.1, "websocket closed");
    let close = Message::Close(Some(CloseFrame { code: exit.0, reason: Utf8Bytes::from_static(exit.1) }));
    let _ = tokio::time::timeout(SEND_TIMEOUT, session.sink.send(close)).await;
}

impl Session {
    fn join(&mut self, topic: Topic) {
        self.hub.subscribe(self.conn_id, &self.handle, &topic);
        self.joined.insert(topic);
    }

    async fn send_text(&mut self, json: &str) -> bool {
        matches!(tokio::time::timeout(SEND_TIMEOUT, self.sink.send(Message::Text(json.into()))).await, Ok(Ok(())))
    }

    async fn send_value(&mut self, value: serde_json::Value) -> bool {
        self.send_text(&value.to_string()).await
    }

    async fn send_error(&mut self, reference: Option<String>, err: AppError) -> bool {
        let status = err.status().as_u16();
        let body = err.body();
        self.send_value(json!({ "type": "error", "ref": reference, "status": status, "error": body })).await
    }

    async fn serve(
        &mut self,
        mut stream: SplitStream<WebSocket>,
        mut rx: mpsc::Receiver<Arc<Delivery>>,
        kicked: Arc<Notify>,
    ) -> Exit {
        // Base subscriptions, then the support conversations this user is part of
        self.join(Topic::Global);
        self.join(Topic::User(self.user.id));
        if self.user.role.can(Permission::SupportManage) {
            self.join(Topic::Staff);
        }
        let conversations = Conversation::open_ids_for(&self.state.db, self.user.id).await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not load open conversations for a websocket");
            Vec::new()
        });
        for id in &conversations {
            self.join(Topic::Support(*id));
        }

        let hello = Hello {
            user: HelloUser { id: self.user.id, name: &self.user.name, role: self.user.role },
            permissions: self.user.role.permissions(),
            chat_cooldown_seconds: self.state.config.chat_cooldown_secs,
            conversations,
            server_time: Utc::now(),
        };
        if !self.send_value(json!({ "type": "hello", "data": hello })).await {
            return Exit(CLOSE_NORMAL, "");
        }

        let mut ping = tokio::time::interval_at(Instant::now() + PING_EVERY, PING_EVERY);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last_seen = Instant::now();
        let remaining = (self.user.expires_at - Utc::now()).to_std().unwrap_or(Duration::ZERO);
        let expiry = tokio::time::sleep(remaining);
        tokio::pin!(expiry);

        loop {
            tokio::select! {
                delivery = rx.recv() => {
                    let Some(delivery) = delivery else { return Exit(CLOSE_TRY_AGAIN, "server busy") };
                    if delivery.control.ends_session(self.user.token_id) {
                        let _ = self.send_text(&delivery.json).await;
                        return match delivery.control {
                            Control::Changed => Exit(CLOSE_SESSION_CHANGED, "session changed"),
                            _ => Exit(CLOSE_SESSION_ENDED, "session ended"),
                        };
                    }
                    if !self.send_text(&delivery.json).await {
                        return Exit(CLOSE_NORMAL, "");
                    }
                }
                inbound = stream.next() => {
                    last_seen = Instant::now();
                    match inbound {
                        None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return Exit(CLOSE_NORMAL, ""),
                        Some(Ok(Message::Text(text))) => {
                            if let Some(exit) = self.on_text(text.as_str()).await {
                                return exit;
                            }
                        }
                        Some(Ok(Message::Binary(_))) => return Exit(CLOSE_POLICY, "text frames only"),
                        // Pings are answered by the protocol layer; pongs only prove liveness
                        Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    }
                }
                _ = ping.tick() => {
                    if last_seen.elapsed() > IDLE_LIMIT {
                        return Exit(CLOSE_NORMAL, "idle");
                    }
                    let ping_sent = tokio::time::timeout(SEND_TIMEOUT, self.sink.send(Message::Ping(Default::default()))).await;
                    if !matches!(ping_sent, Ok(Ok(()))) {
                        return Exit(CLOSE_NORMAL, "");
                    }
                }
                () = &mut expiry => return Exit(CLOSE_SESSION_ENDED, "session expired"),
                () = kicked.notified() => return Exit(CLOSE_TRY_AGAIN, "too slow"),
            }
        }
    }

    /// Handles one client frame; `Some` ends the connection
    async fn on_text(&mut self, text: &str) -> Option<Exit> {
        if !self.budget.take() {
            if self.budget.violations > MAX_VIOLATIONS {
                return Some(Exit(CLOSE_POLICY, "rate limit"));
            }
            let err = AppError::TooManyRequests { retry_after: 1, message: None };
            return (!self.send_error(None, err).await).then_some(Exit(CLOSE_NORMAL, ""));
        }

        let frame: ClientFrame = match serde_json::from_str(text) {
            Ok(frame) => frame,
            Err(_) => {
                let err = AppError::BadRequest("realtime.frame_invalid".into());
                return (!self.send_error(None, err).await).then_some(Exit(CLOSE_NORMAL, ""));
            }
        };

        let sent = match frame {
            ClientFrame::ChatSend { reference, body } => {
                let reference = clean_ref(reference);
                let result = match validated(ChatMessageRequest { body }) {
                    Ok(req) => chat::post(&self.state, &self.user, &req.body).await,
                    Err(e) => Err(e),
                };
                match result {
                    Ok(message) => self.send_value(json!({ "type": "ack", "ref": reference, "data": message })).await,
                    Err(e) => self.send_error(reference, e).await,
                }
            }
            ClientFrame::SupportSend { reference, conversation_id, body } => {
                let reference = clean_ref(reference);
                let result = match validated(SupportMessageRequest { conversation_id, body }) {
                    Ok(req) => support::send(&self.state, &self.user, req.conversation_id, &req.body).await,
                    Err(e) => Err(e),
                };
                match result {
                    Ok(message) => self.send_value(json!({ "type": "ack", "ref": reference, "data": message })).await,
                    Err(e) => self.send_error(reference, e).await,
                }
            }
            ClientFrame::SupportJoin { reference, conversation_id } => {
                let reference = clean_ref(reference);
                let topic = Topic::Support(conversation_id);
                let result = if self.joined.contains(&topic) {
                    Ok(())
                } else if self.joined.iter().filter(|t| matches!(t, Topic::Support(_))).count() >= MAX_JOINED_CONVERSATIONS {
                    Err(AppError::conflict("realtime.too_many_conversations"))
                } else {
                    support::find_visible(&self.state, &self.user, conversation_id).await.map(|_| ())
                };
                match result {
                    Ok(()) => {
                        self.join(topic);
                        self.send_value(
                            json!({ "type": "ack", "ref": reference, "data": { "conversation_id": conversation_id } }),
                        )
                        .await
                    }
                    Err(e) => self.send_error(reference, e).await,
                }
            }
            ClientFrame::SupportLeave { reference, conversation_id } => {
                let topic = Topic::Support(conversation_id);
                self.hub.unsubscribe(self.conn_id, &topic);
                self.joined.remove(&topic);
                self.send_value(
                    json!({ "type": "ack", "ref": clean_ref(reference), "data": { "conversation_id": conversation_id } }),
                )
                .await
            }
            ClientFrame::Ping { reference } => {
                self.send_value(json!({ "type": "pong", "ref": clean_ref(reference), "data": { "server_time": Utc::now() } }))
                    .await
            }
        };
        (!sent).then_some(Exit(CLOSE_NORMAL, ""))
    }
}
