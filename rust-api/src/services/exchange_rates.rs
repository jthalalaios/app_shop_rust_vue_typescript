//! Exchange rates from exchangerate-api.com (v6, `GET {url}/{key}/latest/{base}`).
//!
//! * An hourly job (EXCHANGE_RATE_REFRESH_MINUTES). Its schedule lives in the
//!   `exchange_rate_sync` row, which is also its lock: one replica at a time fetches, restarts
//!   and extra replicas never fetch early or twice, and the monthly quota is safe.
//! * A failed fetch is retried after 1 minute, 1 hour, 2 hours and 1 day (then daily). The
//!   stored rates are never touched by a failure: customers keep the previous rates, until
//!   they are older than EXCHANGE_RATE_MAX_AGE_HOURS (configuration makes sure that outlasts
//!   the whole ladder).
//! * A success writes the currencies and their history (one transaction), rewrites the
//!   `shop:currencies:available` Redis key, and tells connected browsers to reload.
//! * The API key is part of the URL path: URLs are stripped from every logged error.
//! * Rates are validated (finite, positive, sane) and applied in one transaction with history.
//!   A currency whose rate goes stale is withdrawn automatically (see `Currency::available`).
//! * Every rate comes from one provider snapshot against the base currency (EUR), so all prices
//!   stay mutually consistent: a price in any currency is exactly `EUR price × that rate`.
//! * Circuit breaker: a rate that moved more than `MAX_MOVE` since the stored one is held back
//!   (logged, reported) instead of applied. A provider glitch can never reprice the shop. If
//!   the move is real and lasts, the currency is withdrawn when its rate goes stale, and the
//!   next refresh, with no fresh baseline left, accepts the new level. Major currencies do not
//!   move 25% between two refreshes.

use std::{collections::HashMap, time::Duration};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use sqlx::PgPool;

use crate::{
    models::currency::Currency,
    services::realtime::events::{Event, Topic},
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        i18n::{Locale, Msg},
    },
};

pub const CURRENCIES_CACHE_KEY: &str = "shop:currencies:available";
const SOURCE: &str = "exchangerate-api.com";
/// How long the public currency list stays in Redis. Short, because availability also
/// depends on rate age; every successful fetch rewrites it at once.
pub const CURRENCIES_CACHE_TTL: u64 = 60;
/// How often each replica looks at the job's schedule (precision of the 1-minute retry)
const TICK: Duration = Duration::from_secs(15);
/// A claimed run belongs to its replica this long (far above one HTTP call with timeouts)
const LEASE: Duration = Duration::from_secs(300);
/// Retry ladder after failed fetches: 1 minute, 1 hour, 2 hours, then 1 day
pub const RETRY_DELAYS_SECS: [u64; 4] = [60, 3600, 2 * 3600, 24 * 3600];
/// Largest accepted change of a rate between two refreshes, as a factor (either direction)
const MAX_MOVE: f64 = 1.25;

#[derive(Debug, Deserialize)]
struct ProviderResponse {
    result: String,
    #[serde(rename = "error-type")]
    error_type: Option<String>,
    base_code: Option<String>,
    time_last_update_unix: Option<i64>,
    conversion_rates: Option<HashMap<String, f64>>,
}

#[derive(Debug, Serialize)]
pub struct RefreshReport {
    pub applied: u64,
    /// Currencies whose new rate was implausible and was not applied
    pub held_back: Vec<String>,
    pub provider_updated_at: Option<DateTime<Utc>>,
}

/// A provider rate as an exact decimal string, or `None` if it is not a usable rate.
/// f64 `Display` is the shortest string that round-trips, never exponent notation, so the
/// decimal stored is the decimal the provider sent.
fn decimal(rate: f64) -> Option<String> {
    (rate.is_finite() && rate > 0.0 && rate < 1e12).then(|| rate.to_string())
}

/// Whether a fetched rate is a believable successor of the stored one
fn plausible(previous: Option<f64>, next: f64) -> bool {
    match previous {
        Some(prev) if prev.is_finite() && prev > 0.0 => {
            let factor = next / prev;
            (1.0 / MAX_MOVE..=MAX_MOVE).contains(&factor)
        }
        // First rate ever: nothing to compare with
        _ => true,
    }
}

fn provider_error(detail: impl Into<String>) -> AppError {
    AppError::Upstream(Msg::new("currency.provider_error").arg("detail", detail.into()))
}

/// After any change of rates or availability: write the new public list into its Redis key
/// (readers never see a gap), then tell every open WebSocket connection to reload it
pub async fn publish_currencies(state: &AppState) {
    match Currency::available(&state.db, state.config.exchange_rates.max_age).await {
        Ok(list) => state.cache.put_json(CURRENCIES_CACHE_KEY, &list, CURRENCIES_CACHE_TTL).await,
        // Fall back to dropping the key: the next request rebuilds it from the database
        Err(e) => {
            tracing::warn!(error = %e, "currency list not cached");
            state.cache.forget(&[CURRENCIES_CACHE_KEY.to_owned()]).await;
        }
    }
    state.hub.publish(&Topic::Global, &Event::CurrenciesUpdated {}).await;
}

pub async fn refresh(state: &AppState) -> AppResult<RefreshReport> {
    let config = &state.config.exchange_rates;
    let key = config.api_key.as_deref().ok_or_else(|| AppError::conflict("currency.provider_not_configured"))?;
    let base = Currency::base_code(&state.db).await?;

    let url = format!("{}/{key}/latest/{base}", config.api_url);
    let response = state.http.get(&url).send().await.map_err(|e| {
        tracing::warn!(error = %e.without_url(), "exchange rate request failed");
        provider_error("unreachable")
    })?;
    let status = response.status();
    let body: ProviderResponse = response.json().await.map_err(|e| {
        tracing::warn!(%status, error = %e.without_url(), "exchange rate response unreadable");
        provider_error(format!("HTTP {}", status.as_u16()))
    })?;

    if body.result != "success" {
        // Documented values: unsupported-code, malformed-request, invalid-key, inactive-account, quota-reached
        let kind = body.error_type.unwrap_or_else(|| "unknown".into());
        tracing::warn!(error_type = %kind, "exchange rate provider refused the request");
        return Err(provider_error(kind));
    }
    if body.base_code.as_deref() != Some(base.as_str()) {
        return Err(provider_error("base currency mismatch"));
    }
    let previous: HashMap<String, f64> = Currency::current_rates(&state.db, config.max_age).await?.into_iter().collect();
    let mut held_back = Vec::new();
    let mut rates: Vec<(String, String)> = Vec::new();
    for (code, rate) in body.conversion_rates.unwrap_or_default() {
        if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_uppercase()) || code == base {
            continue;
        }
        let Some(exact) = decimal(rate) else { continue };
        if !plausible(previous.get(&code).copied(), rate) {
            tracing::warn!(%code, previous = previous.get(&code).copied(), next = rate, "implausible exchange rate held back");
            held_back.push(code);
            continue;
        }
        rates.push((code, exact));
    }
    held_back.sort();
    if rates.is_empty() {
        return Err(provider_error("no rates"));
    }
    let provider_updated_at = body.time_last_update_unix.and_then(|t| DateTime::from_timestamp(t, 0));

    let applied = Currency::apply_rates(&state.db, &base, &rates, SOURCE, provider_updated_at).await?;
    publish_currencies(state).await;
    tracing::info!(applied, ?held_back, ?provider_updated_at, "exchange rates refreshed");
    Ok(RefreshReport { applied, held_back, provider_updated_at })
}

/// The job's state (`exchange_rate_sync`), for the back office
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct SyncStatus {
    pub next_attempt_at: DateTime<Utc>,
    pub consecutive_failures: i32,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// Whether the job runs at all (an API key is configured)
    #[sqlx(skip)]
    pub enabled: bool,
    #[sqlx(skip)]
    pub refresh_interval_minutes: u64,
    #[sqlx(skip)]
    pub retry_delays_seconds: &'static [u64],
}

pub async fn status(state: &AppState) -> AppResult<SyncStatus> {
    let mut status: SyncStatus = sqlx::query_as(
        "SELECT next_attempt_at, consecutive_failures, last_attempt_at, last_success_at, last_error
           FROM exchange_rate_sync WHERE id",
    )
    .fetch_one(&state.db)
    .await?;
    status.enabled = state.config.exchange_rates.api_key.is_some();
    status.refresh_interval_minutes = state.config.exchange_rates.refresh_interval.as_secs() / 60;
    status.retry_delays_seconds = &RETRY_DELAYS_SECS;
    Ok(status)
}

/// Seconds to wait after the `failures`-th failure in a row: 1 min, 1 h, 2 h, then 1 day
/// (and every day after that, until the provider answers again)
pub fn retry_delay_secs(failures: i32) -> u64 {
    let step = usize::try_from(failures.max(1) - 1).unwrap_or(0).min(RETRY_DELAYS_SECS.len() - 1);
    RETRY_DELAYS_SECS[step]
}

/// Claims a due run: pushes `next_attempt_at` forward by the lease in the same statement, so
/// exactly one replica gets `Some` (concurrent UPDATEs re-check the WHERE after the row lock)
async fn claim(db: &PgPool) -> sqlx::Result<Option<i32>> {
    sqlx::query_scalar(
        "UPDATE exchange_rate_sync
            SET next_attempt_at = now() + make_interval(secs => $1), last_attempt_at = now(), updated_at = now()
          WHERE id AND next_attempt_at <= now()
      RETURNING consecutive_failures",
    )
    .bind(LEASE.as_secs_f64())
    .fetch_optional(db)
    .await
}

/// After a successful fetch (scheduled or manual): back to the regular interval
async fn record_success(db: &PgPool, interval: Duration) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE exchange_rate_sync
            SET consecutive_failures = 0, last_attempt_at = now(), last_success_at = now(), last_error = NULL,
                next_attempt_at = now() + make_interval(secs => $1), updated_at = now()
          WHERE id",
    )
    .bind(interval.as_secs_f64())
    .execute(db)
    .await?;
    Ok(())
}

/// After a failed scheduled fetch: the next step of the retry ladder. The stored rates are
/// left untouched, so customers keep the previous rates meanwhile.
async fn record_failure(db: &PgPool, failures: i32, error: &str) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE exchange_rate_sync
            SET consecutive_failures = $1, last_error = $2,
                next_attempt_at = now() + make_interval(secs => $3), updated_at = now()
          WHERE id",
    )
    .bind(failures)
    .bind(error.chars().take(500).collect::<String>())
    .bind(retry_delay_secs(failures) as f64)
    .execute(db)
    .await?;
    Ok(())
}

/// What went wrong, for the job state (English, no secrets: the URL never appears)
fn describe(error: &AppError) -> String {
    match error {
        AppError::Upstream(msg) => msg.render(Locale::En),
        other => other.to_string(),
    }
}

/// Fetch + bookkeeping, for the scheduler and the back office alike
pub async fn refresh_and_record(state: &AppState) -> AppResult<RefreshReport> {
    let report = refresh(state).await?;
    record_success(&state.db, state.config.exchange_rates.refresh_interval).await?;
    Ok(report)
}

/// The hourly job. Every replica runs the loop; the `exchange_rate_sync` row makes sure one
/// at a time does the work, on schedule, even across restarts.
pub fn spawn_scheduler(state: &AppState) {
    if state.config.exchange_rates.api_key.is_none() {
        tracing::warn!("EXCHANGE_RATE_API_KEY is not set: only the base currency is offered");
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        // Let the server come up first
        tokio::time::sleep(Duration::from_secs(3)).await;
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = run_if_due(&state).await {
                tracing::warn!(error = %e, "exchange rate job could not check its schedule");
            }
        }
    });
}

async fn run_if_due(state: &AppState) -> sqlx::Result<()> {
    let Some(failures_so_far) = claim(&state.db).await? else { return Ok(()) };
    match refresh(state).await {
        Ok(_) => record_success(&state.db, state.config.exchange_rates.refresh_interval).await,
        Err(e) => {
            let failures = failures_so_far.saturating_add(1);
            let retry_in = retry_delay_secs(failures);
            let error = describe(&e);
            tracing::error!(failures, retry_in_secs = retry_in, %error, "exchange rate fetch failed; previous rates stay in use");
            record_failure(&state.db, failures, &error).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_become_exact_decimals_or_are_rejected() {
        assert_eq!(decimal(1.0834).as_deref(), Some("1.0834"));
        assert_eq!(decimal(157.2).as_deref(), Some("157.2"));
        assert_eq!(decimal(0.000123).as_deref(), Some("0.000123"));
        assert_eq!(decimal(25.0).as_deref(), Some("25"));
        assert!(decimal(0.0).is_none());
        assert!(decimal(-1.0).is_none());
        assert!(decimal(f64::NAN).is_none());
        assert!(decimal(f64::INFINITY).is_none());
    }

    #[test]
    fn retry_ladder() {
        assert_eq!(retry_delay_secs(1), 60);
        assert_eq!(retry_delay_secs(2), 3600);
        assert_eq!(retry_delay_secs(3), 7200);
        assert_eq!(retry_delay_secs(4), 86_400);
        // Then daily until it works again
        assert_eq!(retry_delay_secs(5), 86_400);
        assert_eq!(retry_delay_secs(500), 86_400);
        assert_eq!(retry_delay_secs(0), 60);
    }

    #[test]
    fn implausible_moves_are_held_back() {
        assert!(plausible(None, 1.08));
        assert!(plausible(Some(1.08), 1.0825));
        assert!(plausible(Some(1.0), 1.25));
        assert!(plausible(Some(1.0), 0.8));
        assert!(!plausible(Some(1.0), 1.26));
        assert!(!plausible(Some(1.0), 0.79));
        // A provider unit slip (JPY quoted per 100) is caught
        assert!(!plausible(Some(174.0), 1.74));
        // A broken stored value never blocks a fresh rate
        assert!(plausible(Some(0.0), 1.1));
    }

    #[test]
    fn parses_the_documented_payloads() {
        let ok: ProviderResponse = serde_json::from_str(
            r#"{"result":"success","documentation":"x","terms_of_use":"y","time_last_update_unix":1764806401,
                "time_last_update_utc":"Thu, 04 Dec 2025 00:00:01 +0000","time_next_update_unix":1764892801,
                "base_code":"EUR","conversion_rates":{"EUR":1,"USD":1.1645,"JPY":180.71}}"#,
        )
        .unwrap();
        assert_eq!(ok.base_code.as_deref(), Some("EUR"));
        assert_eq!(ok.conversion_rates.unwrap()["JPY"], 180.71);

        let err: ProviderResponse = serde_json::from_str(r#"{"result":"error","error-type":"invalid-key"}"#).unwrap();
        assert_eq!(err.result, "error");
        assert_eq!(err.error_type.as_deref(), Some("invalid-key"));
    }
}
