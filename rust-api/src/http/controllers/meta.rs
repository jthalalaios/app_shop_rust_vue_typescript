//! `GET /meta`: public settings the SPA needs before anyone signs in.

use axum::{Json, extract::State};
use serde::Serialize;

use crate::{
    models::currency::Currency,
    state::AppState,
    support::{errors::AppResult, i18n::Locale},
};

#[derive(Serialize)]
pub struct Meta {
    pub app_name: String,
    pub base_currency: String,
    pub locales: Vec<&'static str>,
    pub google_login: bool,
    pub chat_cooldown_seconds: u64,
    pub payments: PaymentsMeta,
}

/// What the SPA needs to take payments: which provider, and its public key (Stripe.js)
#[derive(Serialize)]
pub struct PaymentsMeta {
    pub enabled: bool,
    pub provider: Option<&'static str>,
    pub publishable_key: Option<String>,
    pub livemode: bool,
    /// Minutes an order may stay unpaid before it is cancelled (`null`: never)
    pub unpaid_order_timeout_minutes: Option<u64>,
}

pub async fn show(State(state): State<AppState>) -> AppResult<Json<Meta>> {
    Ok(Json(Meta {
        app_name: state.config.app_name.clone(),
        base_currency: Currency::base_code(&state.db).await?,
        locales: Locale::ALL.iter().map(|l| l.as_str()).collect(),
        google_login: state.config.google.is_some(),
        chat_cooldown_seconds: state.config.chat_cooldown_secs,
        payments: PaymentsMeta {
            enabled: state.payments.is_some(),
            provider: state.payments.as_ref().map(|g| g.name()),
            publishable_key: state.payments.as_ref().and_then(|g| g.publishable_key()).map(str::to_owned),
            livemode: state.payments.as_ref().is_some_and(|g| g.livemode()),
            unpaid_order_timeout_minutes: state.config.payments.unpaid_order_timeout.map(|d| d.as_secs() / 60),
        },
    }))
}
