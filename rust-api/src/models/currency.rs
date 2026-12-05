//! Currencies and their exchange rates against the base currency (EUR).
//!
//! Rates never pass through floating point on the way to an amount: they are NUMERIC in
//! Postgres, travel as decimal strings, and every conversion is computed in SQL.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Postgres, Transaction};

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Currency {
    pub code: String,
    pub name: String,
    pub symbol: String,
    /// ISO 4217 minor unit: amounts are integers of 10^-minor_unit (2 = cents, 0 for JPY)
    pub minor_unit: i16,
    /// Units of this currency per 1 unit of the base currency, as an exact decimal string;
    /// `None` until the first successful fetch
    pub rate: Option<String>,
    pub is_base: bool,
    pub is_active: bool,
    pub rate_updated_at: Option<DateTime<Utc>>,
    /// Offered right now: active, and its rate is known and not stale
    pub available: bool,
}

/// The rate a checkout locks in
#[derive(Debug, Clone, FromRow)]
pub struct CheckoutRate {
    pub code: String,
    pub rate: String,
    pub minor_unit: i16,
    /// Decimals of the base currency, the unit catalog prices are stored in (EUR: 2)
    pub base_minor_unit: i16,
}

/// `$1` = maximum rate age in seconds. `trim_scale` drops NUMERIC's trailing zeros.
macro_rules! currency_select {
    () => {
        "SELECT code::text AS code, name, symbol, minor_unit, trim_scale(rate)::text AS rate, is_base, is_active,
        rate_updated_at,
        (is_active AND rate IS NOT NULL AND (is_base OR rate_updated_at > now() - make_interval(secs => $1::float8))) AS available
     FROM currencies"
    };
}

/// Same rule as `available` above, for WHERE clauses
macro_rules! currency_available {
    () => {
        "is_active AND rate IS NOT NULL AND (is_base OR rate_updated_at > now() - make_interval(secs => $1::float8))"
    };
}

fn secs(max_age: Duration) -> f64 {
    max_age.as_secs_f64()
}

impl Currency {
    /// Every currency (back office), base first
    pub async fn all(db: &PgPool, max_age: Duration) -> sqlx::Result<Vec<Currency>> {
        sqlx::query_as(concat!(currency_select!(), " ORDER BY is_base DESC, sort_order, code"))
            .bind(secs(max_age))
            .fetch_all(db)
            .await
    }

    /// Currencies customers may display and pay in, base first
    pub async fn available(db: &PgPool, max_age: Duration) -> sqlx::Result<Vec<Currency>> {
        sqlx::query_as(concat!(currency_select!(), " WHERE ", currency_available!(), " ORDER BY is_base DESC, sort_order, code"))
            .bind(secs(max_age))
            .fetch_all(db)
            .await
    }

    pub async fn find(db: &PgPool, code: &str, max_age: Duration) -> sqlx::Result<Option<Currency>> {
        sqlx::query_as(concat!(currency_select!(), " WHERE code = $2")).bind(secs(max_age)).bind(code).fetch_optional(db).await
    }

    pub async fn base_code(db: &PgPool) -> sqlx::Result<String> {
        sqlx::query_scalar("SELECT code::text FROM currencies WHERE is_base").fetch_one(db).await
    }

    /// The rate a checkout uses, read inside its transaction. `None`: not offered (unknown,
    /// inactive, or stale rate). `None` code = the base currency.
    ///
    /// Deliberately no `FOR SHARE`: the order stores the exact rate it was computed with, so a
    /// concurrent refresh cannot make it inconsistent, and share-locking a hot row on every
    /// checkout would serialise checkouts behind the refresh job (and churn multixacts).
    pub async fn checkout_rate(
        tx: &mut Transaction<'_, Postgres>,
        code: Option<&str>,
        max_age: Duration,
    ) -> sqlx::Result<Option<CheckoutRate>> {
        sqlx::query_as(concat!(
            "SELECT code::text AS code, trim_scale(rate)::text AS rate, minor_unit,
                    (SELECT b.minor_unit FROM currencies b WHERE b.is_base) AS base_minor_unit
               FROM currencies
             WHERE ",
            currency_available!(),
            " AND (code = $2 OR ($2 IS NULL AND is_base))"
        ))
        .bind(secs(max_age))
        .bind(code)
        .fetch_optional(&mut **tx)
        .await
    }

    /// `Ok(None)`: no such currency. The base currency cannot be switched off (CHECK).
    pub async fn set_active(db: &PgPool, code: &str, active: bool) -> sqlx::Result<Option<String>> {
        sqlx::query_scalar("UPDATE currencies SET is_active = $2, updated_at = now() WHERE code = $1 RETURNING code::text")
            .bind(code)
            .bind(active)
            .fetch_optional(db)
            .await
    }

    /// Applies a batch of fetched rates in one transaction, with history. Codes the table does
    /// not know are ignored (the provider lists ~160 currencies). Returns how many were applied.
    pub async fn apply_rates(
        db: &PgPool,
        base: &str,
        rates: &[(String, String)],
        source: &str,
        provider_updated_at: Option<DateTime<Utc>>,
    ) -> sqlx::Result<u64> {
        let (codes, values): (Vec<&str>, Vec<&str>) = rates.iter().map(|(c, r)| (c.as_str(), r.as_str())).unzip();
        let mut tx = db.begin().await?;
        let updated: Vec<String> = sqlx::query_scalar(
            "UPDATE currencies c SET rate = r.rate::numeric, rate_updated_at = now(), updated_at = now()
             FROM UNNEST($1::text[], $2::text[]) AS r(code, rate)
             WHERE c.code = r.code AND NOT c.is_base
             RETURNING c.code::text",
        )
        .bind(&codes)
        .bind(&values)
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO exchange_rates (base_code, quote_code, rate, source, provider_updated_at)
             SELECT $1, r.code, r.rate::numeric, $3, $4
             FROM UNNEST($2::text[], $5::text[]) AS r(code, rate)
             WHERE r.code = ANY($6)",
        )
        .bind(base)
        .bind(&codes)
        .bind(source)
        .bind(provider_updated_at)
        .bind(&values)
        .bind(&updated)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(updated.len() as u64)
    }

    /// Non-base rates that are still fresh: the baseline of the provider sanity check. A stale
    /// rate is no baseline (the currency is withdrawn already), so after a real, lasting move
    /// the next refresh accepts the new level and the currency comes back on its own.
    pub async fn current_rates(db: &PgPool, max_age: Duration) -> sqlx::Result<Vec<(String, f64)>> {
        sqlx::query_as(
            "SELECT code::text, rate::float8 FROM currencies
              WHERE NOT is_base AND rate IS NOT NULL AND rate_updated_at > now() - make_interval(secs => $1::float8)",
        )
        .bind(secs(max_age))
        .fetch_all(db)
        .await
    }
}
