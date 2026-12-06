//! The service container: everything a handler may need, cheap to clone per request.

use std::sync::Arc;

use sqlx::PgPool;

use crate::{
    config::Config,
    services::{
        cache::Cache, mail::Mail, passwords::Passwords, payments::Gateway, rate_limiter::RateLimiter, realtime::hub::Hub,
    },
};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: PgPool,
    pub cache: Cache,
    pub limiter: RateLimiter,
    pub passwords: Arc<Passwords>,
    /// WebSocket connections of this replica and the cross-replica event bus
    pub hub: Hub,
    /// Outbound HTTPS (Google, exchange rates): pooled, with timeouts, no redirects
    pub http: reqwest::Client,
    /// Email theme and the outbox worker's wake-up signal
    pub mail: Mail,
    /// The payment service provider (Stripe, fake); `None` when online payment is off
    pub payments: Option<Gateway>,
}
