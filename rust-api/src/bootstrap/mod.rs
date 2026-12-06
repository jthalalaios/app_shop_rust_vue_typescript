//! bootstrap/app.php: wires configuration, connections, middleware and routes into a server.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderName, HeaderValue, Method, Request, StatusCode, header},
    middleware::from_fn,
    middleware::from_fn_with_state,
    response::{IntoResponse, Response},
    routing::get,
};
use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use sqlx::{PgPool, migrate::Migrator, postgres::PgPoolOptions};
use tokio::net::TcpListener;
use tower::ServiceBuilder;
use tower_http::{
    catch_panic::CatchPanicLayer,
    cors::{AllowOrigin, CorsLayer},
    request_id::{MakeRequestId, PropagateRequestIdLayer, RequestId, SetRequestIdLayer},
    set_header::SetResponseHeaderLayer,
    timeout::TimeoutLayer,
    trace::TraceLayer,
};

use crate::{
    config::Config,
    http::{
        controllers::health,
        middleware::{client::identify_and_throttle, context::request_context},
    },
    routes,
    services::{
        auth,
        cache::Cache,
        email_verification, exchange_rates,
        mail::{self, Mail},
        passwords::Passwords,
        payments::{self, Gateway},
        rate_limiter::RateLimiter,
        realtime::hub::Hub,
    },
    state::AppState,
    support::errors::AppError,
};

pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// JSON bodies are small (largest: a 50-line order); anything bigger is refused early
const MAX_BODY_BYTES: usize = 64 * 1024;

pub async fn connect_db(config: &Config) -> Result<PgPool> {
    let options = PgPoolOptions::new()
        .max_connections(config.db_max_connections)
        .min_connections(1)
        // A request waits at most this long for a connection, then gets a 503
        .acquire_timeout(Duration::from_secs(5))
        .idle_timeout(Duration::from_secs(600));
    let mut attempt = 0;
    loop {
        match options.clone().connect_with(config.pg_options()).await {
            Ok(pool) => return Ok(pool),
            Err(e) if attempt < 30 => {
                attempt += 1;
                tracing::warn!(attempt, error = %e, "waiting for the database");
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            Err(e) => return Err(e).context("could not connect to PostgreSQL"),
        }
    }
}

pub async fn connect_redis(config: &Config) -> Result<ConnectionManager> {
    let client = redis::Client::open(config.redis_url.as_str()).context("invalid Redis settings")?;
    let manager_config = ConnectionManagerConfig::new()
        .set_connection_timeout(Some(Duration::from_secs(3)))
        // A stuck Redis must never hang requests: the cache degrades to a miss instead
        .set_response_timeout(Some(Duration::from_millis(1500)))
        .set_number_of_retries(3);
    let mut attempt = 0;
    loop {
        match client.get_connection_manager_with_config(manager_config.clone()).await {
            Ok(conn) => return Ok(conn),
            Err(e) if attempt < 30 => {
                attempt += 1;
                tracing::warn!(attempt, error = %e, "waiting for Redis");
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            Err(e) => return Err(e).context("could not connect to Redis"),
        }
    }
}

/// Outbound HTTPS client (Google, exchange rates). Tight timeouts: a slow third party must
/// never hold a request (or the refresh job) for long. No redirects: none of the endpoints
/// redirects, and following one could carry credentials somewhere unexpected.
fn http_client(config: &Config) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("{}/{} (+{})", config.app_name, env!("CARGO_PKG_VERSION"), config.app_url))
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .build()
        .context("cannot build the HTTP client")
}

pub async fn build_state(config: Config) -> Result<AppState> {
    let db = connect_db(&config).await?;
    let redis = connect_redis(&config).await?;
    // Pub/sub needs its own dedicated connection (the multiplexed manager cannot subscribe)
    let pubsub_client = redis::Client::open(config.redis_url.as_str()).context("invalid Redis settings")?;
    let http = http_client(&config)?;
    Ok(AppState {
        passwords: Passwords::new(config.hash_concurrency)?,
        payments: Gateway::from_config(&config.payments, &http),
        http,
        mail: Mail::new(&config)?,
        config: Arc::new(config),
        db,
        cache: Cache::new(redis.clone()),
        limiter: RateLimiter::new(redis.clone()),
        hub: Hub::new(pubsub_client, redis),
    })
}

/// 128-bit random request ids (x-request-id), unless a trusted proxy already set one
#[derive(Clone, Copy)]
struct RandomRequestId;

impl MakeRequestId for RandomRequestId {
    fn make_request_id<B>(&mut self, _request: &Request<B>) -> Option<RequestId> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).ok()?;
        HeaderValue::from_str(&hex::encode(bytes)).ok().map(RequestId::new)
    }
}

fn panic_response(_: Box<dyn std::any::Any + Send + 'static>) -> Response {
    tracing::error!("handler panicked");
    AppError::Internal(anyhow::anyhow!("panic")).into_response()
}

fn cors(config: &Config) -> Option<CorsLayer> {
    // Same-origin deployments (the default: SPA and API behind one host) need no CORS at all
    if config.cors_allowed_origins.is_empty() {
        return None;
    }
    Some(
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(config.cors_allowed_origins.clone()))
            .allow_methods([Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE])
            .allow_headers([
                header::AUTHORIZATION,
                header::CONTENT_TYPE,
                header::ACCEPT,
                header::ACCEPT_LANGUAGE,
                HeaderName::from_static("idempotency-key"),
            ])
            .expose_headers([
                header::RETRY_AFTER,
                HeaderName::from_static("x-request-id"),
                HeaderName::from_static("x-ratelimit-limit"),
                HeaderName::from_static("x-ratelimit-remaining"),
                header::CONTENT_LANGUAGE,
            ])
            // Bearer tokens, not cookies: credentials mode is never needed
            .allow_credentials(false)
            .max_age(Duration::from_secs(600)),
    )
}

pub fn router(state: AppState) -> Router {
    let config = state.config.clone();

    let v1 = Router::new()
        .nest("/api/v1", routes::api::routes(state.clone()))
        .layer(from_fn_with_state(state.clone(), identify_and_throttle));

    let static_header =
        |name: HeaderName, value: &'static str| SetResponseHeaderLayer::overriding(name, HeaderValue::from_static(value));

    Router::new()
        // Probes: outside the rate limiter, never cached
        .route("/api/health", get(health::live))
        .route("/api/ready", get(health::ready))
        .merge(v1)
        .fallback(|| async { AppError::NotFound })
        .with_state(state)
        .layer(
            ServiceBuilder::new()
                .layer(SetRequestIdLayer::x_request_id(RandomRequestId))
                .layer(TraceLayer::new_for_http().make_span_with(|req: &Request<_>| {
                    let id = req.headers().get("x-request-id").and_then(|v| v.to_str().ok()).unwrap_or("-");
                    // Path only: query strings may carry search terms, never log them
                    tracing::info_span!("http", method = %req.method(), path = %req.uri().path(), request_id = %id)
                }))
                .layer(PropagateRequestIdLayer::x_request_id())
                // Language + request id for everything below (errors are rendered localised)
                .layer(from_fn(request_context))
                .layer(CatchPanicLayer::custom(panic_response))
                .layer(TimeoutLayer::with_status_code(StatusCode::SERVICE_UNAVAILABLE, config.request_timeout))
                .option_layer(cors(&config))
                .layer(static_header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
                .layer(static_header(header::X_FRAME_OPTIONS, "DENY"))
                .layer(static_header(header::REFERRER_POLICY, "no-referrer"))
                .layer(static_header(header::CONTENT_SECURITY_POLICY, "default-src 'none'; frame-ancestors 'none'"))
                .layer(static_header(HeaderName::from_static("cross-origin-resource-policy"), "same-site"))
                // API responses are per-user or cached server side: browsers and proxies must not store them
                .layer(static_header(header::CACHE_CONTROL, "no-store"))
                .layer(DefaultBodyLimit::max(MAX_BODY_BYTES)),
        )
}

/// One replica per hour does the housekeeping (a Redis lock elects it): expired tokens,
/// never-verified registrations, delivered emails past retention, old payment webhooks
fn spawn_maintenance(state: &AppState) {
    let db = state.db.clone();
    let cache = state.cache.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            let mut conn = cache.conn();
            let elected: redis::RedisResult<Option<String>> =
                redis::cmd("SET").arg("shop:lock:maintenance").arg(1).arg("NX").arg("EX").arg(3300).query_async(&mut conn).await;
            if !matches!(elected, Ok(Some(_))) {
                continue;
            }
            match auth::prune_expired(&db).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(deleted = n, "pruned expired tokens"),
                Err(e) => tracing::warn!(error = %e, "token pruning failed"),
            }
            match email_verification::prune(&db).await {
                Ok((0, 0)) => {}
                Ok((users, emails)) => tracing::info!(users, emails, "pruned unverified registrations and old emails"),
                Err(e) => tracing::warn!(error = %e, "email housekeeping failed"),
            }
            match payments::prune_events(&db).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(deleted = n, "pruned old payment webhooks"),
                Err(e) => tracing::warn!(error = %e, "payment webhook pruning failed"),
            }
        }
    });
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received, draining in-flight requests and closing websockets");
}

pub async fn serve(config: Config) -> Result<()> {
    let addr = config.bind_addr;
    let run_migrations = config.run_migrations;
    let state = build_state(config).await?;

    if run_migrations {
        // sqlx takes a Postgres advisory lock: concurrent replicas migrate one at a time
        MIGRATOR.run(&state.db).await.context("migrations failed")?;
        tracing::info!("database schema is up to date");
    }

    spawn_maintenance(&state);
    mail::spawn_worker(&state);
    state.hub.spawn_subscriber();
    state.hub.presence().spawn_heartbeat();
    exchange_rates::spawn_scheduler(&state);
    payments::spawn_reconciler(&state);

    let listener = TcpListener::bind(addr).await.with_context(|| format!("cannot listen on {addr}"))?;
    tracing::info!(
        %addr,
        app = %state.config.app_name,
        env = ?state.config.app_env,
        mail = ?state.config.mail,
        payments = ?state.config.payments,
        "API listening"
    );
    axum::serve(listener, router(state).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")
}
