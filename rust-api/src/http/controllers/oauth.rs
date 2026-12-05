//! "Sign in with Google" (see `services::google` for the protocol).
//!
//! `redirect` and `callback` are browser navigations, not API calls: every outcome is a
//! redirect back into the SPA (`/login?oauth_error=<code>` on failure), never a JSON page.

use axum::{
    Extension, Json,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use serde::Serialize;
use validator::Validate;

use crate::{
    config::percent_encode,
    http::{
        controllers::auth::user_agent,
        middleware::{auth::AuthUser, client::ClientIp},
        requests::{GoogleCallbackQuery, GoogleExchangeRequest, GoogleRedirectQuery},
        resources::TokenResource,
    },
    models::user::User,
    services::{
        auth,
        google::{self, COOKIE_PATH, FLOW_TTL_SECS, FlowError, STATE_COOKIE},
        rate_limiter::OnError,
    },
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        i18n::{self, Locale},
        validation::ValidatedJson,
    },
};

fn state_cookie(state: &AppState, value: &str, max_age: u64) -> HeaderValue {
    let secure = if state.config.is_secure() { "; Secure" } else { "" };
    // HttpOnly: scripts never see it. SameSite=Lax: sent on the top-level GET back from
    // Google, never on cross-site subrequests. Path: only the callback receives it.
    HeaderValue::from_str(&format!(
        "{STATE_COOKIE}={value}; Path={COOKIE_PATH}; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

fn read_cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == STATE_COOKIE)
        .map(|(_, value)| value.to_owned())
}

/// Constant-time comparison: the state is a secret bound to this browser
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn spa(state: &AppState, path: &str) -> Response {
    Redirect::to(&format!("{}{path}", state.config.app_url)).into_response()
}

fn failure(state: &AppState, err: FlowError, linking: bool) -> Response {
    let page = if linking { "/account" } else { "/login" };
    spa(state, &format!("{page}?oauth_error={}", err.code()))
}

fn with_cookie(mut response: Response, cookie: HeaderValue) -> Response {
    response.headers_mut().append(header::SET_COOKIE, cookie);
    response
}

/// `GET /auth/google/redirect?redirect=/orders&lang=el[&link=<ticket>]`
pub async fn redirect(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Query(q): Query<GoogleRedirectQuery>,
) -> Response {
    let linking = q.link.is_some();
    let Some(google) = state.config.google.clone() else { return failure(&state, FlowError::Disabled, linking) };
    if q.validate().is_err() {
        return failure(&state, FlowError::Expired, linking);
    }
    if state.limiter.hit(&format!("oauth:start:{ip}"), 30, 600, OnError::Deny).await.is_err() {
        return failure(&state, FlowError::Server, linking);
    }

    let link_user_id = match q.link.as_deref() {
        None => None,
        Some(ticket) => match google::redeem_link_ticket(&state, ticket).await {
            Ok(Some(id)) => Some(id),
            Ok(None) => return failure(&state, FlowError::Expired, true),
            Err(_) => return failure(&state, FlowError::Server, true),
        },
    };
    let locale = q.lang.as_deref().and_then(Locale::parse).unwrap_or_else(i18n::locale);
    let target = google::safe_redirect(q.redirect.as_deref());

    match google::begin(&state, &google, target, locale, link_user_id).await {
        Ok((flow_state, url)) => {
            with_cookie(Redirect::to(&url).into_response(), state_cookie(&state, &flow_state, FLOW_TTL_SECS))
        }
        Err(e) => {
            tracing::error!(error = ?e, "could not start google sign-in");
            failure(&state, FlowError::Server, linking)
        }
    }
}

/// `GET /auth/google/callback?code&state` (Google sends the browser here)
pub async fn callback(State(state): State<AppState>, headers: HeaderMap, Query(q): Query<GoogleCallbackQuery>) -> Response {
    // The state cookie is single use whatever happens next
    let clear = state_cookie(&state, "", 0);
    let cookie = read_cookie(&headers);
    let outcome = complete(&state, cookie, q).await;
    let response = match outcome {
        Ok(Landing::Linked) => spa(&state, "/account?linked=google"),
        Ok(Landing::SignedIn { code, redirect }) => {
            // Fragment, not query: never sent to any server, so never logged or leaked by Referer
            spa(&state, &format!("/auth/callback#code={code}&redirect={}", percent_encode(&redirect)))
        }
        Err((err, linking)) => {
            tracing::info!(reason = err.code(), "google sign-in did not complete");
            failure(&state, err, linking)
        }
    };
    with_cookie(response, clear)
}

enum Landing {
    SignedIn { code: String, redirect: String },
    Linked,
}

async fn complete(state: &AppState, cookie: Option<String>, q: GoogleCallbackQuery) -> Result<Landing, (FlowError, bool)> {
    let google = state.config.google.clone().ok_or((FlowError::Disabled, false))?;
    if q.validate().is_err() {
        return Err((FlowError::Provider, false));
    }
    let flow_state = q.state.ok_or((FlowError::StateMismatch, false))?;
    // Bound to this browser: a callback URL planted by someone else carries their state
    match cookie {
        Some(c) if same(&c, &flow_state) => {}
        _ => return Err((FlowError::StateMismatch, false)),
    }
    let flow = google::take_flow(state, &flow_state).await.map_err(|e| (e, false))?;
    let linking = flow.link_user_id.is_some();
    if q.error.is_some() {
        // access_denied (the user cancelled) or another authorization error
        return Err((FlowError::Denied, linking));
    }
    let code = q.code.filter(|c| !c.is_empty()).ok_or((FlowError::Provider, linking))?;

    let claims = google::exchange_code(state, &google, &code, &flow).await.map_err(|e| (e, linking))?;
    let user = google::resolve_user(state, &claims, flow.locale, flow.link_user_id).await.map_err(|e| (e, linking))?;
    if linking {
        tracing::info!(user_id = user.id, "google account linked");
        return Ok(Landing::Linked);
    }
    let login_code = google::issue_login_code(state, user.id).await.map_err(|e| (e, false))?;
    tracing::info!(user_id = user.id, "google sign-in");
    Ok(Landing::SignedIn { code: login_code, redirect: flow.redirect })
}

/// `POST /auth/google/exchange {code}`: the SPA trades the one-time login code for a token
pub async fn exchange(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    headers: HeaderMap,
    ValidatedJson(req): ValidatedJson<GoogleExchangeRequest>,
) -> AppResult<Json<TokenResource>> {
    state.limiter.hit(&format!("oauth:exchange:{ip}"), 20, 60, OnError::Deny).await?;
    let user_id = google::redeem_login_code(&state, &req.code).await?;
    let user = User::find(&state.db, user_id).await?.ok_or(AppError::Unauthenticated)?;
    if !user.is_active {
        return Err(AppError::Forbidden("auth.disabled".into()));
    }
    let device = req.device_name.as_deref().unwrap_or("Google sign-in");
    let token = auth::issue_token(&state, user.id, device, &ip.to_string(), user_agent(&headers)).await?;
    Ok(Json(TokenResource { token: token.plain, token_type: "Bearer", expires_at: token.expires_at, user: user.into() }))
}

#[derive(Serialize)]
pub struct LinkStart {
    /// Navigate the browser here
    pub url: String,
}

/// `POST /auth/google/link`: starts linking Google to the signed-in account
pub async fn link(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<LinkStart>> {
    if state.config.google.is_none() {
        return Err(AppError::conflict("auth.oauth.disabled"));
    }
    state.limiter.hit(&format!("oauth:link:{}", user.id), 10, 600, OnError::Deny).await?;
    let ticket = google::issue_link_ticket(&state, user.id).await?;
    Ok(Json(LinkStart { url: format!("/api/v1/auth/google/redirect?link={ticket}&redirect=%2Faccount") }))
}

/// `DELETE /auth/google`: unlinks Google (only when a password remains to sign in with)
pub async fn unlink(State(state): State<AppState>, user: AuthUser) -> AppResult<StatusCode> {
    google::unlink(&state, user.id).await?;
    tracing::info!(user_id = user.id, "google account unlinked");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_our_cookie_and_compares_safely() {
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_static("a=1; shop_oauth_state=abc; b=2"));
        assert_eq!(read_cookie(&headers).as_deref(), Some("abc"));
        assert!(read_cookie(&HeaderMap::new()).is_none());
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
    }
}
