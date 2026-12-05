//! Exchange rates from exchangerate-api.com (v6, `GET {url}/{key}/latest/{base}`).
//!
//! * One replica refreshes at a time (Redis lock); the job only calls the provider when the
//!   stored rates are older than EXCHANGE_RATE_REFRESH_MINUTES, so restarts and extra
//!   replicas never burn the monthly quota. After a failure it waits an hour.
//! * The API key is part of the URL path: URLs are stripped from every logged error.
//! * Rates are validated (finite, positive, sane) and applied in one transaction with history.
//!   A currency whose rate goes stale is withdrawn automatically (see `Currency::available`).

use std::{collections::HashMap, time::Duration};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    models::currency::Currency,
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        i18n::Msg,
    },
};

pub const CURRENCIES_CACHE_KEY: &str = "shop:currencies:available";
const SOURCE: &str = "exchangerate-api.com";
const LOCK_KEY: &str = "shop:lock:fx-refresh";
const CHECK_EVERY: Duration = Duration::from_secs(300);
const BACKOFF_AFTER_FAILURE_SECS: u64 = 3600;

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
    pub provider_updated_at: Option<DateTime<Utc>>,
}

/// A provider rate as an exact decimal string, or `None` if it is not a usable rate.
/// f64 `Display` is the shortest string that round-trips, never exponent notation, so the
/// decimal stored is the decimal the provider sent.
fn decimal(rate: f64) -> Option<String> {
    (rate.is_finite() && rate > 0.0 && rate < 1e12).then(|| rate.to_string())
}

fn provider_error(detail: impl Into<String>) -> AppError {
    AppError::Upstream(Msg::new("currency.provider_error").arg("detail", detail.into()))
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
    let rates: Vec<(String, String)> = body
        .conversion_rates
        .unwrap_or_default()
        .into_iter()
        .filter(|(code, _)| code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) && *code != base)
        .filter_map(|(code, rate)| decimal(rate).map(|r| (code, r)))
        .collect();
    if rates.is_empty() {
        return Err(provider_error("no rates"));
    }
    let provider_updated_at = body.time_last_update_unix.and_then(|t| DateTime::from_timestamp(t, 0));

    let applied = Currency::apply_rates(&state.db, &base, &rates, SOURCE, provider_updated_at).await?;
    state.cache.forget(&[CURRENCIES_CACHE_KEY.to_owned()]).await;
    tracing::info!(applied, ?provider_updated_at, "exchange rates refreshed");
    Ok(RefreshReport { applied, provider_updated_at })
}

/// Background refresh, every replica runs it, one at a time does the work
pub fn spawn_scheduler(state: &AppState) {
    if state.config.exchange_rates.api_key.is_none() {
        tracing::warn!("EXCHANGE_RATE_API_KEY is not set: only the base currency is offered");
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        // Let the server come up first; then check every few minutes
        tokio::time::sleep(Duration::from_secs(5)).await;
        let mut tick = tokio::time::interval(CHECK_EVERY);
        loop {
            tick.tick().await;
            if let Err(e) = run_if_due(&state).await {
                tracing::warn!(error = %e, "exchange rate refresh check failed");
            }
        }
    });
}

async fn run_if_due(state: &AppState) -> anyhow::Result<()> {
    let interval = chrono::Duration::from_std(state.config.exchange_rates.refresh_interval)?;
    let due = match Currency::oldest_rate_update(&state.db).await? {
        None => true,
        Some(oldest) => Utc::now() - oldest >= interval,
    };
    if !due {
        return Ok(());
    }

    let mut conn = state.cache.conn();
    let lock_secs = CHECK_EVERY.as_secs();
    let elected: Option<String> =
        redis::cmd("SET").arg(LOCK_KEY).arg(1).arg("NX").arg("EX").arg(lock_secs).query_async(&mut conn).await?;
    if elected.is_none() {
        return Ok(());
    }
    if let Err(e) = refresh(state).await {
        tracing::error!(error = ?e, "scheduled exchange rate refresh failed; next attempt in an hour");
        let _: redis::RedisResult<()> =
            redis::cmd("SET").arg(LOCK_KEY).arg(1).arg("EX").arg(BACKOFF_AFTER_FAILURE_SECS).query_async(&mut conn).await;
    }
    Ok(())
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
