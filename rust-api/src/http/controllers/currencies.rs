//! Currencies: the public list (display + checkout) and back-office management.

use axum::{
    Json,
    extract::{Path, State},
};

use crate::{
    http::{middleware::auth::AuthUser, requests::UpdateCurrencyRequest},
    models::currency::Currency,
    services::{
        exchange_rates::{self, CURRENCIES_CACHE_KEY, CURRENCIES_CACHE_TTL, RefreshReport, SyncStatus},
        rate_limiter::OnError,
    },
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        validation::ValidatedJson,
    },
};

/// `{code}` path parameter: an ISO 4217 code, else a JSON 404
fn code(raw: &str) -> AppResult<String> {
    let code = raw.to_ascii_uppercase();
    if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) { Ok(code) } else { Err(AppError::NotFound) }
}

/// `GET /currencies`: what customers can display prices in and pay with (base first)
pub async fn index(State(state): State<AppState>) -> AppResult<Json<Vec<Currency>>> {
    if let Some(hit) = state.cache.get_json::<Vec<Currency>>(CURRENCIES_CACHE_KEY).await {
        return Ok(Json(hit));
    }
    let list = Currency::available(&state.db, state.config.exchange_rates.max_age).await?;
    state.cache.put_json(CURRENCIES_CACHE_KEY, &list, CURRENCIES_CACHE_TTL).await;
    Ok(Json(list))
}

/// `GET /admin/currencies`: every currency with its rate status
pub async fn admin_index(State(state): State<AppState>) -> AppResult<Json<Vec<Currency>>> {
    Ok(Json(Currency::all(&state.db, state.config.exchange_rates.max_age).await?))
}

/// `PATCH /admin/currencies/{code}`: offer or withdraw a currency
pub async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    Path(raw): Path<String>,
    ValidatedJson(req): ValidatedJson<UpdateCurrencyRequest>,
) -> AppResult<Json<Currency>> {
    let code = code(&raw)?;
    let updated = Currency::set_active(&state.db, &code, req.is_active).await.map_err(|e| match &e {
        // currencies_base_is_identity: the base currency is always on
        sqlx::Error::Database(db) if db.is_check_violation() => AppError::conflict("currency.base_required"),
        _ => e.into(),
    })?;
    updated.ok_or(AppError::NotFound)?;
    exchange_rates::publish_currencies(&state).await;
    tracing::info!(user_id = user.id, %code, is_active = req.is_active, "currency availability changed");
    let max_age = state.config.exchange_rates.max_age;
    Ok(Json(Currency::find(&state.db, &code, max_age).await?.ok_or(AppError::NotFound)?))
}

/// `GET /admin/currencies/sync`: the hourly job's schedule, retries and last error
pub async fn sync_status(State(state): State<AppState>) -> AppResult<Json<SyncStatus>> {
    Ok(Json(exchange_rates::status(&state).await?))
}

/// `POST /admin/currencies/refresh`: fetch rates now (quota protected). A success also resets
/// the job: retries stop and the next fetch is one interval from now.
pub async fn refresh(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<RefreshReport>> {
    state.limiter.hit("fx:manual-refresh", 6, 3600, OnError::Deny).await?;
    let report = exchange_rates::refresh_and_record(&state).await?;
    tracing::info!(user_id = user.id, applied = report.applied, "exchange rates refreshed manually");
    Ok(Json(report))
}
