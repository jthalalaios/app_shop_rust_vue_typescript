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

/// Google OAuth 2.0 client (Google Cloud console -> APIs & Services -> Credentials)
#[derive(Clone)]
pub struct GoogleConfig {
    pub client_id: String,
    pub client_secret: String,
    /// Must be registered on the client exactly: `<APP_URL>/api/v1/auth/google/callback`
    pub redirect_uri: String,
}

/// exchangerate-api.com (v6). Without a key the refresh job stays off and only the base
/// currency (EUR) is offered: no currency is ever sold at a made-up rate.
#[derive(Clone)]
pub struct ExchangeRateConfig {
    pub api_key: Option<String>,
    pub api_url: String,
    /// How often the rate job fetches (default hourly: 720 requests a month, the free plan allows 1,500)
    pub refresh_interval: Duration,
    /// A currency whose rate is older than this is withdrawn from sale until the next refresh
    pub max_age: Duration,
}

/// How SMTP connections are secured
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailEncryption {
    /// Plain connection upgraded with STARTTLS, required (Gmail: port 587)
    StartTls,
    /// TLS from the first byte, "SMTPS" (Gmail: port 465)
    Tls,
    /// No encryption: local catch-all servers (Mailpit) only, refused in production
    None,
}

impl MailEncryption {
    pub fn default_port(self) -> u16 {
        match self {
            MailEncryption::StartTls => 587,
            MailEncryption::Tls => 465,
            MailEncryption::None => 1025,
        }
    }
}

#[derive(Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub encryption: MailEncryption,
    /// Both or neither (Gmail: the address and a 16-letter App Password)
    pub credentials: Option<(String, String)>,
    pub timeout: Duration,
}

#[derive(Clone)]
pub enum MailTransport {
    Smtp(SmtpConfig),
    /// Writes emails to the log instead of sending them (development only)
    Log,
}

/// Development safety net: a local mail catcher (Mailpit) that receives an email whenever the
/// primary SMTP server fails (wrong Gmail App Password, provider down, ...). Plain SMTP, no login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FallbackSmtp {
    pub host: String,
    pub port: u16,
}

/// Outgoing email (Laravel's `MAIL_*` settings)
#[derive(Clone)]
pub struct MailConfig {
    pub transport: MailTransport,
    /// `MAIL_FALLBACK_HOST`: never in production, where it would hide customers' emails
    pub fallback: Option<FallbackSmtp>,
    pub from_address: String,
    pub from_name: String,
    /// Accent colour of the email theme, `#rrggbb`
    pub brand_color: String,
    /// How long an email verification link stays valid
    pub verification_ttl: Duration,
}

/// Stripe (dashboard -> Developers -> API keys / Webhooks)
#[derive(Clone)]
pub struct StripeConfig {
    /// `sk_...` (or a restricted `rk_...` key): server side only, never logged or sent to clients
    pub secret_key: String,
    /// `pk_...`: public, the SPA loads Stripe.js with it
    pub publishable_key: String,
    /// `whsec_...`: signs the webhooks Stripe sends to `/api/v1/payments/webhooks/stripe`
    pub webhook_secret: String,
    pub api_url: String,
    /// Pinned API version (`2025-03-31.basil`); `None`: the account's default
    pub api_version: Option<String>,
}

impl StripeConfig {
    /// Live keys move real money; test keys only simulated money
    pub fn livemode(&self) -> bool {
        is_live_key(&self.secret_key)
    }
}

/// Which payment service provider takes payments
#[derive(Clone)]
pub enum PaymentProviderConfig {
    Stripe(StripeConfig),
    /// Every payment succeeds at once, no money moves (development and staging only)
    Fake,
}

#[derive(Clone)]
pub struct PaymentConfig {
    /// `None`: online payment is switched off (orders stay pending until staff mark them paid)
    pub provider: Option<PaymentProviderConfig>,
    /// How long a pending order may wait for its payment before it is cancelled and its stock
    /// released (`None`: never; always so when online payment is off, since staff mark orders paid)
    pub unpaid_order_timeout: Option<Duration>,
}

#[derive(Clone)]
pub struct Config {
    pub app_name: String,
    pub app_env: AppEnv,
    /// Public origin of the SPA (`https://shop.example.com`): OAuth redirects back to it and
    /// WebSocket handshakes must come from it
    pub app_url: String,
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

    pub google: Option<GoogleConfig>,
    pub exchange_rates: ExchangeRateConfig,
    /// Minimum seconds between two global chat messages of the same user
    pub chat_cooldown_secs: u64,
    pub mail: MailConfig,
    pub payments: PaymentConfig,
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
            .field("app_url", &self.app_url)
            .field("google_login", &self.google.is_some())
            .field("exchange_rates_enabled", &self.exchange_rates.api_key.is_some())
            .field("mail", &self.mail)
            .field("payments", &self.payments)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for MailConfig {
    // Never the SMTP password
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("MailConfig");
        match &self.transport {
            MailTransport::Log => d.field("mailer", &"log"),
            MailTransport::Smtp(smtp) => d
                .field("mailer", &"smtp")
                .field("host", &smtp.host)
                .field("port", &smtp.port)
                .field("encryption", &smtp.encryption)
                .field("authenticated", &smtp.credentials.is_some()),
        };
        if let Some(fallback) = &self.fallback {
            d.field("fallback", &format_args!("{}:{}", fallback.host, fallback.port));
        }
        d.field("from", &self.from_address).finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PaymentConfig {
    // Never a key: only which provider, and whether it moves real money
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("PaymentConfig");
        match &self.provider {
            None => d.field("provider", &"disabled"),
            Some(PaymentProviderConfig::Fake) => d.field("provider", &"fake"),
            Some(PaymentProviderConfig::Stripe(stripe)) => d
                .field("provider", &"stripe")
                .field("livemode", &stripe.livemode())
                .field("api_version", &stripe.api_version.as_deref().unwrap_or("account default")),
        };
        d.field("unpaid_order_timeout", &self.unpaid_order_timeout).finish()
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

/// RFC 3986 percent-encoding of everything but unreserved characters: safe inside a URL's
/// userinfo (redis:// passwords), query or fragment
pub fn percent_encode(raw: &str) -> String {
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

/// A bare `local@domain` address (no display name, whitespace, brackets or separators)
fn is_plain_address(raw: &str) -> bool {
    let Some((local, domain)) = raw.split_once('@') else { return false };
    raw.len() <= 254
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with(['.', '-'])
        && !domain.ends_with(['.', '-'])
        && !raw.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | ',' | ';' | '(' | ')'))
        && !domain.contains('@')
}

fn mail_config(app_env: AppEnv, app_name: &str, app_url: &str) -> Result<MailConfig> {
    let mailer = var("MAIL_MAILER").map(|m| m.to_ascii_lowercase());
    let transport = match mailer.as_deref() {
        Some("log") if app_env.is_production() => {
            bail!("MAIL_MAILER=log would drop every email in production: configure SMTP")
        }
        Some("log") => MailTransport::Log,
        // Development without SMTP settings logs emails, like Laravel's default
        None if var("MAIL_HOST").is_none() && !app_env.is_production() => MailTransport::Log,
        None | Some("smtp") => {
            let host = required("MAIL_HOST")?;
            // Unset encryption: plain SMTP for a local catcher in development, else STARTTLS
            // (so MAIL_HOST=smtp.gmail.com alone already means port 587 with STARTTLS)
            let local_catcher = !app_env.is_production()
                && matches!(host.to_ascii_lowercase().as_str(), "mailpit" | "mailhog" | "localhost" | "127.0.0.1" | "::1");
            let encryption = match var("MAIL_ENCRYPTION").map(|e| e.to_ascii_lowercase()).as_deref() {
                None if local_catcher => MailEncryption::None,
                None | Some("starttls" | "tls-starttls") => MailEncryption::StartTls,
                Some("tls" | "ssl" | "smtps") => MailEncryption::Tls,
                Some("none" | "null" | "plain") if app_env.is_production() => {
                    bail!("MAIL_ENCRYPTION=none is not allowed in production (credentials and links would travel in clear)")
                }
                Some("none" | "null" | "plain") => MailEncryption::None,
                Some(other) => bail!("MAIL_ENCRYPTION={other:?} must be starttls, tls or none"),
            };
            let port: u16 = parsed("MAIL_PORT", encryption.default_port())?;
            let credentials = match (var("MAIL_USERNAME"), env::var("MAIL_PASSWORD").ok().filter(|p| !p.trim().is_empty())) {
                (Some(user), Some(password)) => {
                    // Google shows App Passwords in groups of four ("abcd efgh ijkl mnop"); the
                    // spaces are only formatting
                    let gmail = host.eq_ignore_ascii_case("smtp.gmail.com") || host.eq_ignore_ascii_case("smtp.googlemail.com");
                    let password = if gmail { password.split_whitespace().collect() } else { password.trim().to_owned() };
                    Some((user, password))
                }
                (None, None) => None,
                _ => bail!("set both MAIL_USERNAME and MAIL_PASSWORD, or neither"),
            };
            let timeout_secs: u64 = parsed("MAIL_TIMEOUT_SECONDS", 15)?;
            if !(1..=120).contains(&timeout_secs) {
                bail!("MAIL_TIMEOUT_SECONDS must be between 1 and 120");
            }
            MailTransport::Smtp(SmtpConfig { host, port, encryption, credentials, timeout: Duration::from_secs(timeout_secs) })
        }
        Some(other) => bail!("MAIL_MAILER={other:?} must be smtp or log"),
    };

    let host = app_url.split_once("://").map_or("localhost", |(_, h)| h).split(':').next().unwrap_or("localhost");
    let from_address = match var("MAIL_FROM_ADDRESS") {
        Some(address) => address.to_ascii_lowercase(),
        // Gmail sends as the authenticated account (or one of its verified aliases)
        None => match &transport {
            MailTransport::Smtp(SmtpConfig { credentials: Some((user, _)), .. }) if user.contains('@') => {
                user.to_ascii_lowercase()
            }
            // Local catchers accept anything; "localhost" alone is not a valid domain
            _ if !app_env.is_production() => format!("no-reply@{}", if host.contains('.') { host } else { "shop.test" }),
            _ => bail!("environment variable MAIL_FROM_ADDRESS is required"),
        },
    };
    if !is_plain_address(&from_address) {
        bail!("MAIL_FROM_ADDRESS={from_address:?} is not an email address");
    }
    let from_name = var("MAIL_FROM_NAME").unwrap_or_else(|| app_name.to_owned());
    if from_name.chars().count() > 100 || from_name.contains(['\r', '\n']) {
        bail!("MAIL_FROM_NAME must be one line of at most 100 characters");
    }

    let brand_color = var("MAIL_BRAND_COLOR").unwrap_or_else(|| "#4f46e5".into()).to_ascii_lowercase();
    if !(brand_color.len() == 7 && brand_color.starts_with('#') && brand_color[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
        bail!("MAIL_BRAND_COLOR must be a #rrggbb colour");
    }

    let ttl_minutes: u64 = parsed("EMAIL_VERIFICATION_TTL_MINUTES", 24 * 60)?;
    if !(15..=7 * 24 * 60).contains(&ttl_minutes) {
        bail!("EMAIL_VERIFICATION_TTL_MINUTES must be between 15 and 10080");
    }

    let fallback = fallback_smtp(app_env, &transport, var("MAIL_FALLBACK_HOST"), parsed("MAIL_FALLBACK_PORT", 1025)?)?;

    Ok(MailConfig {
        transport,
        fallback,
        from_address,
        from_name,
        brand_color,
        verification_ttl: Duration::from_secs(ttl_minutes * 60),
    })
}

/// The catcher that takes over when the primary SMTP server fails (development and staging)
fn fallback_smtp(app_env: AppEnv, transport: &MailTransport, host: Option<String>, port: u16) -> Result<Option<FallbackSmtp>> {
    let Some(host) = host else { return Ok(None) };
    if app_env.is_production() {
        bail!(
            "MAIL_FALLBACK_HOST is for development only: in production it would divert customers' emails \
             to a catcher they never see (leave it empty)"
        );
    }
    if host.contains(['/', ' ', '@']) || host.contains("://") {
        bail!("MAIL_FALLBACK_HOST must be a host name, like mailpit or localhost");
    }
    Ok(match transport {
        // Emails are only logged: there is no SMTP delivery to fall back from
        MailTransport::Log => None,
        // Already sending to the catcher itself
        MailTransport::Smtp(primary) if primary.host.eq_ignore_ascii_case(&host) && primary.port == port => None,
        MailTransport::Smtp(_) => Some(FallbackSmtp { host, port }),
    })
}

fn is_live_key(key: &str) -> bool {
    key.starts_with("sk_live_") || key.starts_with("rk_live_") || key.starts_with("pk_live_")
}

/// A Stripe key: one of `prefixes`, then only `[A-Za-z0-9_]`, of a sane length
fn stripe_key(name: &str, value: &str, prefixes: &[&str]) -> Result<()> {
    let known = prefixes.iter().any(|p| value.starts_with(p));
    let shaped = (16..=255).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !known || !shaped {
        bail!("{name} is not a Stripe key (expected {})", prefixes.join(", "));
    }
    Ok(())
}

/// Validated Stripe settings. Test keys never take payments in production (goods would ship
/// without money), live keys never run in development (real cards would be charged).
fn stripe_config(
    app_env: AppEnv,
    secret_key: Option<String>,
    publishable_key: Option<String>,
    webhook_secret: Option<String>,
    api_url: Option<String>,
    api_version: Option<String>,
) -> Result<StripeConfig> {
    let secret_key = secret_key.context("PAYMENT_PROVIDER=stripe requires STRIPE_SECRET_KEY")?;
    let publishable_key = publishable_key.context("PAYMENT_PROVIDER=stripe requires STRIPE_PUBLISHABLE_KEY")?;
    let webhook_secret = webhook_secret.context(
        "PAYMENT_PROVIDER=stripe requires STRIPE_WEBHOOK_SECRET (payments are confirmed by webhooks; \
         Stripe dashboard -> Developers -> Webhooks, or `stripe listen` locally)",
    )?;
    stripe_key("STRIPE_SECRET_KEY", &secret_key, &["sk_test_", "sk_live_", "rk_test_", "rk_live_"])?;
    stripe_key("STRIPE_PUBLISHABLE_KEY", &publishable_key, &["pk_test_", "pk_live_"])?;
    stripe_key("STRIPE_WEBHOOK_SECRET", &webhook_secret, &["whsec_"])?;

    let live = is_live_key(&secret_key);
    if live != is_live_key(&publishable_key) {
        bail!("STRIPE_SECRET_KEY and STRIPE_PUBLISHABLE_KEY must both be test keys or both be live keys");
    }
    if app_env.is_production() && !live {
        bail!("APP_ENV=production takes real orders: STRIPE_SECRET_KEY must be a live key (sk_live_ / rk_live_)");
    }
    if app_env == AppEnv::Development && live {
        bail!("live Stripe keys charge real cards: use test keys (sk_test_ / pk_test_) in development");
    }

    let api_url = api_url.unwrap_or_else(|| "https://api.stripe.com".into()).trim_end_matches('/').to_owned();
    if !api_url.starts_with("https://") || api_url.len() <= "https://".len() {
        bail!("STRIPE_API_URL must be an https:// URL (the secret key travels with every request)");
    }
    if let Some(version) = &api_version {
        // `2024-06-20` or `2025-03-31.basil`
        let (date, release) = version.split_once('.').unwrap_or((version, "a"));
        let date_ok = date.len() == 10
            && date.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
        if !date_ok || release.is_empty() || !release.bytes().all(|b| b.is_ascii_lowercase()) {
            bail!("STRIPE_API_VERSION={version:?} is not a Stripe API version such as 2025-03-31.basil");
        }
    }
    Ok(StripeConfig { secret_key, publishable_key, webhook_secret, api_url, api_version })
}

/// `ORDER_PAYMENT_TIMEOUT_MINUTES`: 0 keeps unpaid orders forever. Shorter than 15 minutes would
/// cancel people still typing their card details; longer than a week keeps stock reserved for
/// nobody. Without online payment there is nothing to wait for (staff mark orders paid).
fn unpaid_order_timeout(payments_enabled: bool, minutes: u64) -> Result<Option<Duration>> {
    if minutes != 0 && !(15..=10_080).contains(&minutes) {
        bail!("ORDER_PAYMENT_TIMEOUT_MINUTES={minutes} must be 0 (never) or between 15 and 10080 (one week)");
    }
    Ok((payments_enabled && minutes > 0).then(|| Duration::from_secs(minutes * 60)))
}

fn payment_config(app_env: AppEnv) -> Result<PaymentConfig> {
    let provider = match var("PAYMENT_PROVIDER").map(|p| p.to_ascii_lowercase()).as_deref() {
        None | Some("none" | "disabled") => None,
        Some("fake") if app_env.is_production() => {
            bail!("PAYMENT_PROVIDER=fake accepts every payment without taking money: not allowed in production")
        }
        Some("fake") => Some(PaymentProviderConfig::Fake),
        Some("stripe") => Some(PaymentProviderConfig::Stripe(stripe_config(
            app_env,
            var("STRIPE_SECRET_KEY"),
            var("STRIPE_PUBLISHABLE_KEY"),
            var("STRIPE_WEBHOOK_SECRET"),
            var("STRIPE_API_URL"),
            var("STRIPE_API_VERSION"),
        )?)),
        Some(other) => bail!("PAYMENT_PROVIDER={other:?} must be stripe, fake or none"),
    };
    let minutes = parsed("ORDER_PAYMENT_TIMEOUT_MINUTES", 120u64)?;
    let unpaid_order_timeout = unpaid_order_timeout(provider.is_some(), minutes)?;
    Ok(PaymentConfig { provider, unpaid_order_timeout })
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

        let app_url = match var("APP_URL") {
            Some(url) => url,
            None if app_env == AppEnv::Development => format!("http://localhost:{}", parsed::<u16>("HTTP_HOST_PORT", 8080)?),
            None => bail!("environment variable APP_URL is required outside development"),
        };
        let app_url = app_url.trim_end_matches('/').to_owned();
        let is_origin = matches!(
            app_url.split_once("://"),
            Some(("http" | "https", host)) if !host.is_empty() && !host.contains(['/', '?', '#', '@'])
        );
        if !is_origin {
            bail!("APP_URL must be an origin such as https://shop.example.com (scheme and host, no path)");
        }
        if app_env.is_production() && !app_url.starts_with("https://") {
            bail!("APP_URL must use https in production");
        }

        let google = match (var("GOOGLE_CLIENT_ID"), var("GOOGLE_CLIENT_SECRET")) {
            (Some(client_id), Some(client_secret)) => Some(GoogleConfig {
                client_id,
                client_secret,
                redirect_uri: var("GOOGLE_REDIRECT_URI").unwrap_or_else(|| format!("{app_url}/api/v1/auth/google/callback")),
            }),
            (None, None) => None,
            _ => bail!("set both GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET, or neither"),
        };

        let fx_refresh_minutes: u64 = parsed("EXCHANGE_RATE_REFRESH_MINUTES", 60)?;
        if !(15..=10_080).contains(&fx_refresh_minutes) {
            bail!("EXCHANGE_RATE_REFRESH_MINUTES must be between 15 and 10080");
        }
        let fx_max_age_hours: u64 = parsed("EXCHANGE_RATE_MAX_AGE_HOURS", 48)?;
        // While the job walks its retry ladder, customers keep the previous rates: they must
        // not expire before the last retry (otherwise a provider hiccup withdraws currencies)
        let ladder_secs: u64 = crate::services::exchange_rates::RETRY_DELAYS_SECS.iter().sum();
        let needed_secs = fx_refresh_minutes * 60 + ladder_secs;
        if fx_max_age_hours * 3600 <= needed_secs {
            bail!(
                "EXCHANGE_RATE_MAX_AGE_HOURS must be more than {} hours: the refresh interval plus the whole retry \
                 schedule (1 min, 1 h, 2 h, 1 day), so the previous rates stay in use while fetches are retried",
                needed_secs.div_ceil(3600)
            );
        }
        let fx_api_url = var("EXCHANGE_RATE_API_URL").unwrap_or_else(|| "https://v6.exchangerate-api.com/v6".into());
        if !fx_api_url.starts_with("https://") {
            bail!("EXCHANGE_RATE_API_URL must be an https:// URL (the API key travels in it)");
        }
        let exchange_rates = ExchangeRateConfig {
            api_key: var("EXCHANGE_RATE_API_KEY"),
            api_url: fx_api_url.trim_end_matches('/').to_owned(),
            refresh_interval: Duration::from_secs(fx_refresh_minutes * 60),
            max_age: Duration::from_secs(fx_max_age_hours * 3600),
        };

        let chat_cooldown_secs: u64 = parsed("CHAT_COOLDOWN_SECONDS", 10)?;
        if !(1..=3600).contains(&chat_cooldown_secs) {
            bail!("CHAT_COOLDOWN_SECONDS must be between 1 and 3600");
        }

        let mail = mail_config(app_env, var("APP_NAME").as_deref().unwrap_or("Shop"), &app_url)?;
        let payments = payment_config(app_env)?;

        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);

        Ok(Self {
            app_name: var("APP_NAME").unwrap_or_else(|| "Shop".into()),
            app_env,
            app_url,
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

            google,
            exchange_rates,
            chat_cooldown_secs,
            mail,
            payments,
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

    /// Whether a browser `Origin` may open a WebSocket: the app itself, an explicit CORS
    /// origin, or (development only) any localhost port such as the Vite dev server
    pub fn is_allowed_origin(&self, origin: &str) -> bool {
        let origin = origin.trim_end_matches('/');
        if origin.eq_ignore_ascii_case(&self.app_url)
            || self.cors_allowed_origins.iter().any(|o| o.as_bytes() == origin.as_bytes())
        {
            return true;
        }
        if self.app_env == AppEnv::Development {
            let host = origin.strip_prefix("http://").unwrap_or("");
            let host =
                host.rsplit_once(':').map_or(host, |(h, port)| if port.bytes().all(|b| b.is_ascii_digit()) { h } else { "" });
            return matches!(host, "localhost" | "127.0.0.1" | "[::1]");
        }
        false
    }

    pub fn is_secure(&self) -> bool {
        self.app_url.starts_with("https://")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gmail() -> MailTransport {
        MailTransport::Smtp(SmtpConfig {
            host: "smtp.gmail.com".into(),
            port: 587,
            encryption: MailEncryption::StartTls,
            credentials: Some(("you@gmail.com".into(), "app-password".into())),
            timeout: Duration::from_secs(15),
        })
    }

    #[test]
    fn mail_fallback_rules() {
        let mailpit = || Some("mailpit".to_owned());
        // Development: Gmail with Mailpit behind it
        assert_eq!(
            fallback_smtp(AppEnv::Development, &gmail(), mailpit(), 1025).unwrap(),
            Some(FallbackSmtp { host: "mailpit".into(), port: 1025 })
        );
        // Not configured
        assert_eq!(fallback_smtp(AppEnv::Development, &gmail(), None, 1025).unwrap(), None);
        // Production refuses it: customers' emails would end up in a catcher
        assert!(fallback_smtp(AppEnv::Production, &gmail(), mailpit(), 1025).is_err());
        assert_eq!(fallback_smtp(AppEnv::Production, &gmail(), None, 1025).unwrap(), None);
        // Nothing to fall back from: emails are only logged, or already go to the catcher
        assert_eq!(fallback_smtp(AppEnv::Development, &MailTransport::Log, mailpit(), 1025).unwrap(), None);
        let catcher = MailTransport::Smtp(SmtpConfig {
            host: "Mailpit".into(),
            port: 1025,
            encryption: MailEncryption::None,
            credentials: None,
            timeout: Duration::from_secs(15),
        });
        assert_eq!(fallback_smtp(AppEnv::Development, &catcher, mailpit(), 1025).unwrap(), None);
        // A URL is not a host
        assert!(fallback_smtp(AppEnv::Development, &gmail(), Some("http://localhost:8025".into()), 1025).is_err());
    }

    fn stripe(env: AppEnv, secret: &str, publishable: &str, version: Option<&str>) -> Result<StripeConfig> {
        stripe_config(
            env,
            Some(secret.into()),
            Some(publishable.into()),
            Some("whsec_0123456789abcdefABCDEF".into()),
            None,
            version.map(Into::into),
        )
    }

    #[test]
    fn unpaid_order_timeout_rules() {
        assert_eq!(unpaid_order_timeout(true, 120).unwrap(), Some(Duration::from_secs(7200)));
        assert_eq!(unpaid_order_timeout(true, 15).unwrap(), Some(Duration::from_secs(900)));
        assert_eq!(unpaid_order_timeout(true, 10_080).unwrap(), Some(Duration::from_secs(604_800)));
        // 0 switches it off; so does paying on delivery
        assert_eq!(unpaid_order_timeout(true, 0).unwrap(), None);
        assert_eq!(unpaid_order_timeout(false, 120).unwrap(), None);
        for bad in [1, 14, 10_081] {
            assert!(unpaid_order_timeout(true, bad).is_err(), "{bad} minutes accepted");
        }
    }

    #[test]
    fn stripe_keys_are_validated() {
        let ok = stripe(AppEnv::Development, "sk_test_0123456789abcdef", "pk_test_0123456789abcdef", None).unwrap();
        assert!(!ok.livemode());
        assert_eq!(ok.api_url, "https://api.stripe.com");
        assert!(stripe(AppEnv::Staging, "rk_test_0123456789abcdef", "pk_test_0123456789abcdef", None).is_ok());
        assert!(stripe(AppEnv::Production, "sk_live_0123456789abcdef", "pk_live_0123456789abcdef", None).unwrap().livemode());

        // Keys swapped, malformed or of mixed modes
        assert!(stripe(AppEnv::Development, "pk_test_0123456789abcdef", "sk_test_0123456789abcdef", None).is_err());
        assert!(stripe(AppEnv::Development, "sk_test_0123 456789abcdef", "pk_test_0123456789abcdef", None).is_err());
        assert!(stripe(AppEnv::Development, "sk_test_", "pk_test_0123456789abcdef", None).is_err());
        assert!(stripe(AppEnv::Staging, "sk_live_0123456789abcdef", "pk_test_0123456789abcdef", None).is_err());
        // Test money in production, real money in development
        assert!(stripe(AppEnv::Production, "sk_test_0123456789abcdef", "pk_test_0123456789abcdef", None).is_err());
        assert!(stripe(AppEnv::Development, "sk_live_0123456789abcdef", "pk_live_0123456789abcdef", None).is_err());
        // Every secret is required
        assert!(
            stripe_config(
                AppEnv::Development,
                Some("sk_test_0123456789abcdef".into()),
                Some("pk_test_0123456789abcdef".into()),
                None,
                None,
                None
            )
            .is_err()
        );
        // Plain-text API URL
        assert!(
            stripe_config(
                AppEnv::Development,
                Some("sk_test_0123456789abcdef".into()),
                Some("pk_test_0123456789abcdef".into()),
                Some("whsec_0123456789abcdef".into()),
                Some("http://api.stripe.com".into()),
                None
            )
            .is_err()
        );
    }

    #[test]
    fn stripe_api_versions() {
        for ok in ["2024-06-20", "2025-03-31.basil"] {
            assert!(
                stripe(AppEnv::Development, "sk_test_0123456789abcdef", "pk_test_0123456789abcdef", Some(ok)).is_ok(),
                "{ok}"
            );
        }
        for bad in ["latest", "2025-3-31", "2025-03-31.", "2025-03-31.Basil", "2025/03/31"] {
            assert!(
                stripe(AppEnv::Development, "sk_test_0123456789abcdef", "pk_test_0123456789abcdef", Some(bad)).is_err(),
                "{bad}"
            );
        }
    }
}
