//! Everything the server pushes over WebSockets: `{"type": "...", "data": {...}}`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    models::{
        chat::ChatMessage,
        order::OrderStatus,
        payment::PaymentStatus,
        support::{Conversation, SupportMessage},
    },
    policies::Role,
};

/// Where an event goes. Each connection subscribes to a handful of topics.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Topic {
    /// The global chat room: every connection
    Global,
    /// Operators and administrators (support queue notifications)
    Staff,
    /// One user's connections (moderation notices, session revocation)
    User(i64),
    /// Participants of one support conversation
    Support(i64),
}

impl Topic {
    pub fn key(&self) -> String {
        match self {
            Topic::Global => "global".to_owned(),
            Topic::Staff => "staff".to_owned(),
            Topic::User(id) => format!("user:{id}"),
            Topic::Support(id) => format!("support:{id}"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum Event {
    #[serde(rename = "chat.message")]
    ChatMessage(ChatMessage),
    #[serde(rename = "chat.muted")]
    ChatMuted { expires_at: Option<DateTime<Utc>>, reason: Option<String> },
    #[serde(rename = "chat.unmuted")]
    ChatUnmuted {},
    /// A customer opened a conversation: staff get a notification with an "accept" action
    #[serde(rename = "support.requested")]
    SupportRequested(Conversation),
    #[serde(rename = "support.accepted")]
    SupportAccepted(Conversation),
    #[serde(rename = "support.closed")]
    SupportClosed(Conversation),
    #[serde(rename = "support.message")]
    SupportMessage(SupportMessage),
    /// Tokens of this user were revoked: `token_ids` listed, or all but `except` when `all`
    #[serde(rename = "session.revoked")]
    SessionRevoked { all: bool, token_ids: Vec<i64>, except: Option<i64> },
    /// Role or status changed: connections re-authenticate to pick up new permissions
    #[serde(rename = "session.changed")]
    SessionChanged {},
    /// One of this user's orders changed status (staff, the customer elsewhere, or the shop
    /// cancelling it unpaid): open order pages refresh
    #[serde(rename = "order.updated")]
    OrderUpdated { order_id: i64, status: OrderStatus },
    /// A payment of this user moved (paid, declined, refunded): the order page refreshes
    #[serde(rename = "payment.updated")]
    PaymentUpdated { order_id: i64, payment_id: i64, status: PaymentStatus, order_status: OrderStatus },
    /// Exchange rates or offered currencies changed: clients reload `/currencies`
    #[serde(rename = "currencies.updated")]
    CurrenciesUpdated {},
    /// Someone came online (first connection), or reconnected with a new name or role
    #[serde(rename = "presence.joined")]
    PresenceJoined { id: i64, name: String, role: Role },
    /// Someone's last connection closed, on every replica
    #[serde(rename = "presence.left")]
    PresenceLeft { id: i64 },
    /// Events may have been missed (the cross-replica bus reconnected): refetch state
    #[serde(rename = "system.resync")]
    Resync {},
}

/// What a connection must act on itself, beyond forwarding the frame
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    None,
    Revoked { all: bool, token_ids: Vec<i64>, except: Option<i64> },
    Changed,
}

impl Control {
    /// Cheap check first: only `session.*` frames are parsed again
    pub fn of(json: &str) -> Control {
        if !json.starts_with(r#"{"type":"session."#) {
            return Control::None;
        }
        match serde_json::from_str::<Event>(json) {
            Ok(Event::SessionRevoked { all, token_ids, except }) => Control::Revoked { all, token_ids, except },
            Ok(Event::SessionChanged {}) => Control::Changed,
            _ => Control::None,
        }
    }

    /// Whether a connection authenticated with `token_id` must end
    pub fn ends_session(&self, token_id: i64) -> bool {
        match self {
            Control::None => false,
            Control::Changed => true,
            Control::Revoked { all, token_ids, except } => (*all && *except != Some(token_id)) || token_ids.contains(&token_id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_shape_and_controls() {
        let json = serde_json::to_string(&Event::SessionRevoked { all: true, token_ids: vec![], except: Some(7) }).unwrap();
        assert!(json.starts_with(r#"{"type":"session.revoked","data":"#), "{json}");
        let control = Control::of(&json);
        assert!(control.ends_session(8));
        assert!(!control.ends_session(7), "the session that changed the password stays");

        let one = serde_json::to_string(&Event::SessionRevoked { all: false, token_ids: vec![3], except: None }).unwrap();
        assert!(Control::of(&one).ends_session(3));
        assert!(!Control::of(&one).ends_session(4));

        let changed = serde_json::to_string(&Event::SessionChanged {}).unwrap();
        assert_eq!(Control::of(&changed), Control::Changed);

        let resync = serde_json::to_string(&Event::Resync {}).unwrap();
        assert_eq!(Control::of(&resync), Control::None);
        assert_eq!(Topic::Support(5).key(), "support:5");
    }
}
