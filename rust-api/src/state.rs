//! The service container: everything a handler may need, cheap to clone per request.

use std::sync::Arc;

use sqlx::PgPool;

use crate::{
    config::Config,
    services::{cache::Cache, passwords::Passwords, rate_limiter::RateLimiter},
};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: PgPool,
    pub cache: Cache,
    pub limiter: RateLimiter,
    pub passwords: Arc<Passwords>,
}
