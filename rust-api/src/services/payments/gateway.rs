//! The contract every payment service provider implements, and the runtime switch between them.
//!
//! Adding a provider (PayPal, Adyen, ...) means: a module implementing `PaymentProvider`, a
//! `Gateway` variant, a `PaymentProviderConfig` variant. Nothing else changes: the payments
//! service, the ledger and the HTTP surface only ever talk to `Gateway`.
//!
//! Every write takes an idempotency key derived from the local payment, so a call retried after
//! a timeout, a crash or a race between replicas has the same effect as the first one.

use std::{future::Future, sync::Arc};

use axum::http::HeaderMap;

use super::{fake::Fake, stripe::Stripe};
use crate::{
    config::{PaymentConfig, PaymentProviderConfig},
    models::payment::PaymentStatus,
};

pub struct CreatePayment<'a> {
    /// In the currency's minor unit (cents)
    pub amount_minor: i64,
    /// ISO 4217, upper case
    pub currency: &'a str,
    /// The currency's ISO minor unit the amount is expressed in
    pub currency_minor_unit: i16,
    pub customer_id: Option<&'a str>,
    pub description: &'a str,
    pub idempotency_key: &'a str,
    pub order_id: i64,
    pub payment_id: i64,
    pub user_id: i64,
}

pub struct CreateCustomer<'a> {
    pub user_id: i64,
    pub email: &'a str,
    pub name: &'a str,
    pub idempotency_key: &'a str,
}

/// The provider's view of a payment: the source of truth while it is open
#[derive(Clone)]
pub struct ProviderPayment {
    pub id: String,
    pub status: PaymentStatus,
    pub amount_minor: i64,
    /// ISO 4217, upper case
    pub currency: String,
    pub amount_refunded_minor: i64,
    /// Lets the customer's browser complete the payment (Stripe.js). Returned to the payer
    /// only, never stored, never logged.
    pub client_secret: Option<String>,
    /// The last decline, while the customer may still retry
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
}

impl std::fmt::Debug for ProviderPayment {
    // Hand written: the client secret must never reach a log line
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderPayment")
            .field("id", &self.id)
            .field("status", &self.status)
            .field("amount_minor", &self.amount_minor)
            .field("currency", &self.currency)
            .field("amount_refunded_minor", &self.amount_refunded_minor)
            .field("failure_code", &self.failure_code)
            .finish_non_exhaustive()
    }
}

/// A verified webhook
#[derive(Debug)]
pub struct WebhookEvent {
    pub id: String,
    pub event_type: String,
    pub livemode: bool,
    /// The provider payment the event is about (`pi_...`), when it is about one
    pub payment_ref: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// The provider refused for good (invalid amount, unknown customer, a payment that can no
    /// longer be cancelled, ...): repeating the same request fails the same way
    #[error("rejected by the payment provider: {code}")]
    Rejected { code: String, param: Option<String>, message: String },
    /// Network error, timeout, rate limit, provider outage or misconfigured credentials: safe to
    /// retry later with the same idempotency key
    #[error("payment provider unavailable: {0}")]
    Unavailable(String),
    /// Bad signature, stale timestamp or malformed payload: the request did not come from the
    /// provider, or was altered or replayed
    #[error("invalid webhook: {0}")]
    InvalidWebhook(&'static str),
}

impl ProviderError {
    pub fn rejected(code: &str, message: &str) -> Self {
        ProviderError::Rejected { code: code.to_owned(), param: None, message: message.to_owned() }
    }
}

pub type ProviderResult<T> = Result<T, ProviderError>;

/// What a payment service provider must offer
pub trait PaymentProvider: Send + Sync {
    /// Stable identifier, stored with every payment and used in the webhook URL
    fn name(&self) -> &'static str;
    /// Whether this provider moves real money with the configured credentials
    fn livemode(&self) -> bool;
    /// Public key the browser needs (Stripe.js), if any
    fn publishable_key(&self) -> Option<&str>;
    /// A provider-side customer record for an account (only called for providers that keep one)
    fn create_customer(&self, req: &CreateCustomer<'_>) -> impl Future<Output = ProviderResult<String>> + Send;
    fn create_payment(&self, req: &CreatePayment<'_>) -> impl Future<Output = ProviderResult<ProviderPayment>> + Send;
    fn retrieve_payment(&self, id: &str) -> impl Future<Output = ProviderResult<ProviderPayment>> + Send;
    /// Only payments the customer has not completed can be cancelled; a settled one is `Rejected`
    fn cancel_payment(&self, id: &str, idempotency_key: &str) -> impl Future<Output = ProviderResult<ProviderPayment>> + Send;
    /// Refunds `amount_minor` and returns the payment as it stands afterwards
    fn refund_payment(
        &self,
        id: &str,
        amount_minor: i64,
        idempotency_key: &str,
    ) -> impl Future<Output = ProviderResult<ProviderPayment>> + Send;
    /// Authenticates and parses a webhook from the raw body (signatures cover exact bytes)
    fn parse_webhook(&self, headers: &HeaderMap, body: &[u8]) -> ProviderResult<WebhookEvent>;
}

/// The configured provider. An enum rather than a trait object: no boxed futures, and the
/// compiler lists every place a new provider has to be wired in.
#[derive(Clone)]
pub enum Gateway {
    Stripe(Arc<Stripe>),
    Fake(Arc<Fake>),
}

macro_rules! dispatch {
    ($self:ident, $p:ident => $call:expr) => {
        match $self {
            Gateway::Stripe($p) => $call,
            Gateway::Fake($p) => $call,
        }
    };
}

impl Gateway {
    /// `None` when online payment is switched off
    pub fn from_config(config: &PaymentConfig, http: &reqwest::Client) -> Option<Gateway> {
        match config.provider.as_ref()? {
            PaymentProviderConfig::Stripe(stripe) => Some(Gateway::Stripe(Arc::new(Stripe::new(http.clone(), stripe.clone())))),
            PaymentProviderConfig::Fake => Some(Gateway::Fake(Arc::new(Fake::default()))),
        }
    }

    pub fn name(&self) -> &'static str {
        dispatch!(self, p => p.name())
    }

    pub fn livemode(&self) -> bool {
        dispatch!(self, p => p.livemode())
    }

    pub fn publishable_key(&self) -> Option<&str> {
        dispatch!(self, p => p.publishable_key())
    }

    pub async fn create_customer(&self, req: &CreateCustomer<'_>) -> ProviderResult<String> {
        dispatch!(self, p => p.create_customer(req).await)
    }

    pub async fn create_payment(&self, req: &CreatePayment<'_>) -> ProviderResult<ProviderPayment> {
        dispatch!(self, p => p.create_payment(req).await)
    }

    pub async fn retrieve_payment(&self, id: &str) -> ProviderResult<ProviderPayment> {
        dispatch!(self, p => p.retrieve_payment(id).await)
    }

    pub async fn cancel_payment(&self, id: &str, idempotency_key: &str) -> ProviderResult<ProviderPayment> {
        dispatch!(self, p => p.cancel_payment(id, idempotency_key).await)
    }

    pub async fn refund_payment(&self, id: &str, amount_minor: i64, idempotency_key: &str) -> ProviderResult<ProviderPayment> {
        dispatch!(self, p => p.refund_payment(id, amount_minor, idempotency_key).await)
    }

    pub fn parse_webhook(&self, headers: &HeaderMap, body: &[u8]) -> ProviderResult<WebhookEvent> {
        dispatch!(self, p => p.parse_webhook(headers, body))
    }
}
