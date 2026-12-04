//! Typed configuration, read once from the environment at boot (12-factor). A missing or
//! malformed value fails startup with a clear message instead of misbehaving later.

use std::{env, net::SocketAddr, str::FromStr, time::Duration};

use anyhow::{Context, Result, bail};
use axum::http::HeaderValue;
use sqlx::postgres::{PgConnectOptions, PgSslMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppEnv {
    Development,
    Staging,
    Production,
}

impl AppEnv {
    pub fn is_production(self) -> bool {
        self == AppEnv::Production
    }
}

#[derive(Clone)]
pub struct Config {
    pub app_name: String,
    pub app_env: AppEnv,
    pub bind_addr: SocketAddr,
    pub log_json: bool,

    pub db_host: String,
    pub db_port: u16,
    pub db_database: String,
    pub db_username: String,
    pub db_password: String,
    pub db_ssl_mode: PgSslMode,
    pub db_max_connections: u32,
    pub run_migrations: bool,

    pub redis_url: String,

    pub cors_allowed_origins: Vec<HeaderValue>,
    /// Reverse proxies in front of the API that append to X-Forwarded-For (0 = none, trust the
    /// socket address). nginx (compose) and Envoy (Kubernetes) are one hop each.
    pub trusted_proxy_hops: usize,

    pub token_ttl: Duration,
    pub max_tokens_per_user: i64,
    pub hash_concurrency: usize,

    pub rate_limit_per_minute: u64,
    pub catalog_cache_ttl_secs: u64,
    pub request_timeout: Duration,
}

impl std::fmt::Debug for Config {
    // Hand written so secrets can never end up in a log line
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("app_env", &self.app_env)
            .field("bind_addr", &self.bind_addr)
            .field("db_host", &self.db_host)
            .field("db_database", &self.db_database)
            .field("db_max_connections", &self.db_max_connections)
            .field("trusted_proxy_hops", &self.trusted_proxy_hops)
            .finish_non_exhaustive()
    }
}

fn var(key: &str) -> Option<String> {
    env::var(key).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn required(key: &str) -> Result<String> {
    var(key).with_context(|| format!("environment variable {key} is required"))
}

fn parsed<T: FromStr>(key: &str, default: T) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    match var(key) {
        None => Ok(default),
        Some(raw) => raw.parse::<T>().map_err(|e| anyhow::anyhow!("{key}={raw:?} is invalid: {e}")),
    }
}

fn boolean(key: &str, default: bool) -> Result<bool> {
    match var(key).as_deref().map(str::to_ascii_lowercase).as_deref() {
        None => Ok(default),
        Some("1" | "true" | "yes" | "on") => Ok(true),
        Some("0" | "false" | "no" | "off") => Ok(false),
        Some(other) => bail!("{key}={other:?} is not a boolean"),
    }
}

/// RFC 3986 userinfo encoding, so any password works inside a redis:// URL
fn percent_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let app_env = match var("APP_ENV").as_deref().unwrap_or("production") {
            "production" | "prod" => AppEnv::Production,
            "staging" => AppEnv::Staging,
            "development" | "dev" | "local" => AppEnv::Development,
            other => bail!("APP_ENV={other:?} must be development, staging or production"),
        };

        let host: std::net::IpAddr = parsed("APP_HOST", std::net::IpAddr::from([0, 0, 0, 0]))?;
        let port: u16 = parsed("APP_PORT", 8000)?;

        let db_ssl_mode = match var("DB_SSLMODE").as_deref().unwrap_or("prefer") {
            "disable" => PgSslMode::Disable,
            "allow" => PgSslMode::Allow,
            "prefer" => PgSslMode::Prefer,
            "require" => PgSslMode::Require,
            "verify-ca" => PgSslMode::VerifyCa,
            "verify-full" => PgSslMode::VerifyFull,
            other => bail!("DB_SSLMODE={other:?} is not a libpq sslmode"),
        };

        let redis_scheme = match var("REDIS_SCHEME").as_deref().unwrap_or("redis") {
            "redis" | "tcp" => "redis",
            "rediss" | "tls" => "rediss",
            other => bail!("REDIS_SCHEME={other:?} must be redis or tls"),
        };
        let redis_host = required("REDIS_HOST")?;
        let redis_port: u16 = parsed("REDIS_PORT", 6379)?;
        let redis_auth = match (var("REDIS_USERNAME"), var("REDIS_PASSWORD")) {
            (Some(u), Some(p)) => format!("{}:{}@", percent_encode(&u), percent_encode(&p)),
            (None, Some(p)) => format!(":{}@", percent_encode(&p)),
            _ => String::new(),
        };
        let redis_url = format!("{redis_scheme}://{redis_auth}{redis_host}:{redis_port}/{}", parsed::<u8>("REDIS_DB", 0)?);

        let cors_allowed_origins = var("CORS_ALLOWED_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .map(|o| {
                if o == "*" {
                    bail!("CORS_ALLOWED_ORIGINS must list origins explicitly, never *");
                }
                HeaderValue::from_str(o.trim_end_matches('/')).with_context(|| format!("bad CORS origin {o:?}"))
            })
            .collect::<Result<Vec<_>>>()?;

        let token_ttl_minutes: u64 = parsed("AUTH_TOKEN_TTL_MINUTES", 60 * 24)?;
        if !(5..=60 * 24 * 30).contains(&token_ttl_minutes) {
            bail!("AUTH_TOKEN_TTL_MINUTES must be between 5 and 43200");
        }

        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);

        Ok(Self {
            app_name: var("APP_NAME").unwrap_or_else(|| "Shop".into()),
            app_env,
            bind_addr: SocketAddr::new(host, port),
            log_json: var("LOG_FORMAT").map(|f| f == "json").unwrap_or(app_env != AppEnv::Development),

            db_host: required("DB_HOST")?,
            db_port: parsed("DB_PORT", 5432)?,
            db_database: required("DB_DATABASE")?,
            db_username: required("DB_USERNAME")?,
            db_password: required("DB_PASSWORD")?,
            db_ssl_mode,
            db_max_connections: parsed("DB_MAX_CONNECTIONS", 20)?,
            run_migrations: boolean("RUN_MIGRATIONS", true)?,

            redis_url,

            cors_allowed_origins,
            trusted_proxy_hops: parsed("TRUSTED_PROXY_HOPS", 1)?,

            token_ttl: Duration::from_secs(token_ttl_minutes * 60),
            max_tokens_per_user: parsed("AUTH_MAX_TOKENS_PER_USER", 10)?,
            hash_concurrency: parsed("AUTH_HASH_CONCURRENCY", cpus.max(2))?,

            rate_limit_per_minute: parsed("RATE_LIMIT_PER_MINUTE", 300)?,
            catalog_cache_ttl_secs: parsed("CATALOG_CACHE_TTL_SECONDS", 30)?,
            request_timeout: Duration::from_secs(parsed("REQUEST_TIMEOUT_SECONDS", 30)?),
        })
    }

    pub fn pg_options(&self) -> PgConnectOptions {
        PgConnectOptions::new()
            .host(&self.db_host)
            .port(self.db_port)
            .database(&self.db_database)
            .username(&self.db_username)
            .password(&self.db_password)
            .ssl_mode(self.db_ssl_mode)
            .application_name("shop-api")
    }
}
