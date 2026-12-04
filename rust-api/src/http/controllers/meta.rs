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
}

pub async fn show(State(state): State<AppState>) -> AppResult<Json<Meta>> {
    Ok(Json(Meta {
        app_name: state.config.app_name.clone(),
        base_currency: Currency::base_code(&state.db).await?,
        locales: Locale::ALL.iter().map(|l| l.as_str()).collect(),
        google_login: state.config.google.is_some(),
        chat_cooldown_seconds: state.config.chat_cooldown_secs,
    }))
}
