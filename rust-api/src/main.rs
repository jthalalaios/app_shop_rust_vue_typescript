//! `api`: the Shop REST API and its console (Laravel's `artisan`).
//!
//!   api serve                         HTTP server (default); migrates first when RUN_MIGRATIONS=true
//!   api migrate                       apply pending migrations and exit
//!   api db:seed [--force]             demo accounts, categories, products (refused in production without --force)
//!   api users:bulk-seed <count>       load-test users member1..N@shop.test
//!   api users:create-admin <email> <name>   first admin; password from ADMIN_PASSWORD
//!   api healthcheck                   exit 0 if the local server answers /api/health (container probes)

mod bootstrap;
mod config;
mod database;
mod http;
mod models;
mod policies;
mod routes;
mod services;
mod state;
mod support;

use std::{
    io::{Read, Write},
    net::TcpStream,
    process::ExitCode,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

use crate::config::Config;

fn init_logging(json: bool) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn,tower_http=info"));
    let registry = tracing_subscriber::registry().with(filter);
    if json {
        registry.with(fmt::layer().json().flatten_event(true).with_current_span(true)).init();
    } else {
        registry.with(fmt::layer().compact()).init();
    }
}

/// Dependency-free probe for distroless images (no curl / wget inside)
fn healthcheck() -> Result<()> {
    let port: u16 = std::env::var("APP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8000);
    let mut stream = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(b"GET /api/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    if response.starts_with("HTTP/1.1 200") { Ok(()) } else { bail!("unhealthy: {}", response.lines().next().unwrap_or("")) }
}

/// One process-wide TLS crypto provider for the outbound HTTP client: ring, the provider sqlx
/// already uses, so the binary carries a single TLS stack and builds without a C toolchain.
/// rustls 0.23.48 deprecates ring's constructor only to steer towards post-quantum key exchange
/// (aws-lc-rs); the outbound calls here (Google, exchange rates) are fine with classical ECDHE.
#[allow(deprecated)]
fn install_tls_provider() {
    // Err only means a provider is installed already, which is fine
    let _ = rustls::crypto::ring::default_provider().install_default();
}

async fn run(args: Vec<String>) -> Result<()> {
    let command = args.first().map(String::as_str).unwrap_or("serve");
    if command == "healthcheck" {
        return healthcheck();
    }
    install_tls_provider();

    let config = Config::from_env()?;
    init_logging(config.log_json);

    match command {
        "serve" => bootstrap::serve(config).await,
        "migrate" => {
            let db = bootstrap::connect_db(&config).await?;
            bootstrap::MIGRATOR.run(&db).await.context("migrations failed")?;
            tracing::info!("migrations applied");
            Ok(())
        }
        "db:seed" => {
            if config.app_env.is_production() && !args.iter().any(|a| a == "--force") {
                bail!("refusing to seed demo data in production (pass --force if you really mean it)");
            }
            let db = bootstrap::connect_db(&config).await?;
            bootstrap::MIGRATOR.run(&db).await.context("migrations failed")?;
            let products = std::env::var("SEED_PRODUCTS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
            database::seeders::run(&db, products).await?;
            tracing::info!("database seeded");
            Ok(())
        }
        "users:bulk-seed" => {
            let count: i64 =
                args.get(1).context("usage: api users:bulk-seed <count>")?.parse().context("count must be a number")?;
            if !(1..=5_000_000).contains(&count) {
                bail!("count must be between 1 and 5,000,000");
            }
            let db = bootstrap::connect_db(&config).await?;
            let inserted = database::seeders::bulk_users(&db, count).await?;
            tracing::info!(inserted, requested = count, "bulk users seeded");
            Ok(())
        }
        "users:create-admin" => {
            let (Some(email), Some(name)) = (args.get(1), args.get(2)) else {
                bail!("usage: ADMIN_PASSWORD=... api users:create-admin <email> <name>");
            };
            let db = bootstrap::connect_db(&config).await?;
            database::seeders::create_admin(&db, email, name).await?;
            tracing::info!(%email, "admin created");
            Ok(())
        }
        other => bail!("unknown command {other:?} (serve, migrate, db:seed, users:bulk-seed, users:create-admin, healthcheck)"),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: cannot start the async runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // `{:#}` prints the whole context chain on one line
            eprintln!("error: {e:#}");
            tracing::error!(error = format!("{e:#}"), "command failed");
            ExitCode::FAILURE
        }
    }
}
