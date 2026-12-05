//! "Sign in with Google": OAuth 2.0 Authorization Code flow with PKCE and OpenID Connect.
//!
//!  1. `/auth/google/redirect`  random `state`, PKCE verifier and `nonce` are stored in Redis
//!     (10 minutes, single use); `state` is also set in an HttpOnly cookie scoped to the
//!     callback path, binding the flow to this browser (no login CSRF).
//!  2. Google redirects to `/auth/google/callback?code&state`: the cookie must match, the
//!     stored verifier is taken (GETDEL), and the code is exchanged server to server.
//!  3. The ID token comes straight from Google's token endpoint over TLS, so per OIDC Core
//!     3.1.3.7 its signature need not be re-verified; its claims are (`iss`, `aud`, `exp`,
//!     `nonce`, `email_verified`).
//!  4. The user is found by Google subject, else created. An existing *verified* password
//!     account with the same email is never linked automatically: those users link Google from
//!     their account page while signed in (`link`). An *unverified* password account never
//!     proved anything, and Google just proved the address: the Google user takes it over and
//!     the unproven password is dropped, so whoever registered the address first cannot keep
//!     a way in (pre-hijacking). Google sign-in marks the address verified.
//!  5. The browser is sent to the SPA with a one-time login code in the URL *fragment*
//!     (never sent to any server or logged); the SPA trades it for a bearer token
//!     (`POST /auth/google/exchange`). The bearer token itself never appears in a URL.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    config::GoogleConfig,
    models::user::{User, user_columns},
    policies::Role,
    services::{cache, tokens},
    state::AppState,
    support::{
        db,
        errors::{AppError, AppResult},
        i18n::{Locale, Msg},
    },
};

const AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];
pub const FLOW_TTL_SECS: u64 = 600;
const LOGIN_CODE_TTL_SECS: u64 = 60;
pub const STATE_COOKIE: &str = "shop_oauth_state";
pub const COOKIE_PATH: &str = "/api/v1/auth/google";

/// Why a sign-in failed; becomes `?oauth_error=<code>` on the SPA's login page
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowError {
    Disabled,
    Denied,
    /// A password account with this email exists: sign in with the password, then link
    AccountExists,
    StateMismatch,
    Expired,
    Provider,
    EmailUnverified,
    AccountDisabled,
    LinkedElsewhere,
    Server,
}

impl FlowError {
    pub fn code(self) -> &'static str {
        match self {
            FlowError::Disabled => "disabled",
            FlowError::Denied => "denied",
            FlowError::AccountExists => "account_exists",
            FlowError::StateMismatch => "state_mismatch",
            FlowError::Expired => "expired",
            FlowError::Provider => "provider",
            FlowError::EmailUnverified => "email_unverified",
            FlowError::AccountDisabled => "account_disabled",
            FlowError::LinkedElsewhere => "linked_elsewhere",
            FlowError::Server => "server",
        }
    }
}

impl From<AppError> for FlowError {
    fn from(err: AppError) -> Self {
        if let AppError::Internal(e) = &err {
            tracing::error!(error = ?e, "google sign-in failed");
        }
        FlowError::Server
    }
}

impl From<sqlx::Error> for FlowError {
    fn from(err: sqlx::Error) -> Self {
        AppError::from(err).into()
    }
}

/// What step 1 stores for step 2
#[derive(Serialize, Deserialize)]
pub struct Flow {
    pub verifier: String,
    pub nonce: String,
    /// SPA path to land on afterwards (already validated as same-app)
    pub redirect: String,
    pub locale: Locale,
    /// Set when a signed-in user is linking Google to their account
    pub link_user_id: Option<i64>,
}

fn random_token() -> AppResult<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| AppError::Internal(anyhow::anyhow!("OS random generator unavailable: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn flow_key(state: &str) -> String {
    cache::key(format_args!("oauth:google:{}", hex::encode(Sha256::digest(state.as_bytes()))))
}

fn link_ticket_key(ticket: &str) -> String {
    cache::key(format_args!("oauth:link:{}", hex::encode(Sha256::digest(ticket.as_bytes()))))
}

/// A signed-in user starts linking: the browser navigates to the redirect URL with this
/// single-use ticket (a navigation cannot carry the bearer token)
pub async fn issue_link_ticket(state: &AppState, user_id: i64) -> AppResult<String> {
    let ticket = tokens::generate()?.plain;
    let mut conn = state.cache.conn();
    redis::cmd("SET")
        .arg(link_ticket_key(&ticket))
        .arg(user_id)
        .arg("EX")
        .arg(120)
        .query_async::<()>(&mut conn)
        .await
        .map_err(|_| AppError::Unavailable)?;
    Ok(ticket)
}

pub async fn redeem_link_ticket(state: &AppState, ticket: &str) -> AppResult<Option<i64>> {
    let mut conn = state.cache.conn();
    redis::cmd("GETDEL").arg(link_ticket_key(ticket)).query_async(&mut conn).await.map_err(|_| AppError::Unavailable)
}

fn login_code_key(code: &str) -> String {
    cache::key(format_args!("oauth:login:{}", hex::encode(Sha256::digest(code.as_bytes()))))
}

/// Only same-app paths: never redirect elsewhere after sign-in (open redirect)
pub fn safe_redirect(value: Option<&str>) -> String {
    match value {
        Some(v) if v.starts_with('/') && !v.starts_with("//") && !v.starts_with("/\\") && !v.contains(['\r', '\n']) => {
            v.to_owned()
        }
        _ => "/".to_owned(),
    }
}

/// Step 1: stores the flow and returns (`state`, Google authorization URL)
pub async fn begin(
    state: &AppState,
    google: &GoogleConfig,
    redirect: String,
    locale: Locale,
    link_user_id: Option<i64>,
) -> AppResult<(String, String)> {
    let flow_state = random_token()?;
    let verifier = random_token()?;
    let nonce = random_token()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));

    let flow = serde_json::to_string(&Flow { verifier, nonce: nonce.clone(), redirect, locale, link_user_id })
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut conn = state.cache.conn();
    redis::cmd("SET")
        .arg(flow_key(&flow_state))
        .arg(flow)
        .arg("EX")
        .arg(FLOW_TTL_SECS)
        .query_async::<()>(&mut conn)
        .await
        .map_err(|_| AppError::Unavailable)?;

    let url = reqwest::Url::parse_with_params(
        AUTHORIZE_URL,
        &[
            ("client_id", google.client_id.as_str()),
            ("redirect_uri", google.redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", "openid email profile"),
            ("state", flow_state.as_str()),
            ("nonce", nonce.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("prompt", "select_account"),
            ("hl", locale.as_str()),
        ],
    )
    .map_err(|e| AppError::Internal(e.into()))?;
    Ok((flow_state, url.into()))
}

/// Step 2a: takes the stored flow for `state` (single use)
pub async fn take_flow(state: &AppState, flow_state: &str) -> Result<Flow, FlowError> {
    let mut conn = state.cache.conn();
    let raw: Option<String> =
        redis::cmd("GETDEL").arg(flow_key(flow_state)).query_async(&mut conn).await.map_err(|_| FlowError::Server)?;
    raw.and_then(|r| serde_json::from_str(&r).ok()).ok_or(FlowError::Expired)
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct IdClaims {
    iss: String,
    aud: String,
    exp: i64,
    nonce: Option<String>,
    pub sub: String,
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: bool,
    pub name: Option<String>,
    pub picture: Option<String>,
}

/// Validates the claims of an ID token received directly from Google's token endpoint
fn verify_claims(id_token: &str, google: &GoogleConfig, nonce: &str) -> Result<IdClaims, FlowError> {
    let payload = id_token.split('.').nth(1).ok_or(FlowError::Provider)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).map_err(|_| FlowError::Provider)?;
    let claims: IdClaims = serde_json::from_slice(&bytes).map_err(|_| FlowError::Provider)?;
    let valid = ISSUERS.contains(&claims.iss.as_str())
        && claims.aud == google.client_id
        && claims.exp > Utc::now().timestamp()
        && claims.nonce.as_deref() == Some(nonce)
        && !claims.sub.is_empty()
        && claims.sub.len() <= 255;
    if !valid {
        tracing::warn!("google id token failed claim validation");
        return Err(FlowError::Provider);
    }
    if !claims.email_verified || claims.email.as_deref().is_none_or(str::is_empty) {
        return Err(FlowError::EmailUnverified);
    }
    Ok(claims)
}

/// Step 2b: trades the authorization code for the user's verified identity
pub async fn exchange_code(state: &AppState, google: &GoogleConfig, code: &str, flow: &Flow) -> Result<IdClaims, FlowError> {
    let response = state
        .http
        .post(TOKEN_URL)
        .form(&[
            ("code", code),
            ("client_id", google.client_id.as_str()),
            ("client_secret", google.client_secret.as_str()),
            ("redirect_uri", google.redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
            ("code_verifier", flow.verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|e| {
            tracing::warn!(error = %e.without_url(), "google token endpoint unreachable");
            FlowError::Provider
        })?;
    if !response.status().is_success() {
        // The body names the OAuth error (invalid_grant, ...); it holds no secrets
        let status = response.status();
        let detail = response.text().await.unwrap_or_default();
        tracing::warn!(%status, detail = %detail.chars().take(300).collect::<String>(), "google rejected the code exchange");
        return Err(FlowError::Provider);
    }
    let token: TokenResponse = response.json().await.map_err(|_| FlowError::Provider)?;
    verify_claims(token.id_token.as_deref().ok_or(FlowError::Provider)?, google, &flow.nonce)
}

/// Step 4: the local user for a Google identity: already linked, newly linked to the signed-in
/// user (`link_user_id`), or a new password-less account
pub async fn resolve_user(
    state: &AppState,
    claims: &IdClaims,
    locale: Locale,
    link_user_id: Option<i64>,
) -> Result<User, FlowError> {
    let email = claims.email.as_deref().unwrap_or_default().trim().to_lowercase();
    if email.len() > 254 || !email.contains('@') {
        return Err(FlowError::EmailUnverified);
    }
    let name: String = claims
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| email.split('@').next().unwrap_or("Customer"))
        .chars()
        .take(100)
        .collect();
    let avatar = claims.picture.as_deref().filter(|p| p.starts_with("https://") && p.len() <= 2048);

    let mut tx = db::begin(&state.db).await?;
    let linked: Option<i64> =
        sqlx::query_scalar("SELECT user_id FROM user_identities WHERE provider = 'google' AND provider_user_id = $1 FOR UPDATE")
            .bind(&claims.sub)
            .fetch_optional(&mut *tx)
            .await?;

    let user_id = match (linked, link_user_id) {
        // Signing in with an already linked account
        (Some(id), None) => id,
        // Linking an account that is already linked: fine if it is the same user
        (Some(id), Some(me)) if id == me => id,
        (Some(_), Some(_)) => return Err(FlowError::LinkedElsewhere),
        // Linking to the signed-in user
        (None, Some(me)) => {
            link(&mut tx, me, &claims.sub, &email).await?;
            me
        }
        // First sign-in: a new account, unless the email belongs to an existing one
        (None, None) => {
            let existing: Option<(i64, bool, bool)> = sqlx::query_as(
                "SELECT id, password_hash IS NOT NULL, email_verified_at IS NOT NULL FROM users WHERE email = $1 FOR UPDATE",
            )
            .bind(&email)
            .fetch_optional(&mut *tx)
            .await?;
            let id = match existing {
                Some((_, true, true)) => return Err(FlowError::AccountExists),
                // Registered with a password but never verified: Google proves the address,
                // the unproven password and its pending link are discarded
                Some((id, true, false)) => {
                    sqlx::query("UPDATE users SET password_hash = NULL, updated_at = now() WHERE id = $1")
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                    sqlx::query("DELETE FROM email_verification_tokens WHERE user_id = $1").bind(id).execute(&mut *tx).await?;
                    tracing::info!(user_id = id, "unverified registration taken over by its Google owner");
                    id
                }
                // A password-less account (its Google link was removed): Google proves the email
                Some((id, false, _)) => id,
                None => {
                    let created: Option<i64> = sqlx::query_scalar(
                        "INSERT INTO users (name, email, password_hash, role, locale, avatar_url, email_verified_at)
                         VALUES ($1, $2, NULL, $3, $4, $5, now())
                         ON CONFLICT (email) DO NOTHING RETURNING id",
                    )
                    .bind(&name)
                    .bind(&email)
                    .bind(Role::User.as_str())
                    .bind(locale.as_str())
                    .bind(avatar)
                    .fetch_optional(&mut *tx)
                    .await?;
                    // None: registered concurrently with a password a moment ago
                    created.ok_or(FlowError::AccountExists)?
                }
            };
            link(&mut tx, id, &claims.sub, &email).await?;
            id
        }
    };

    sqlx::query(
        "UPDATE user_identities SET last_used_at = now(), updated_at = now() WHERE provider = 'google' AND provider_user_id = $1",
    )
    .bind(&claims.sub)
    .execute(&mut *tx)
    .await?;
    // Fill in a missing avatar, never overwriting the user's. Google vouches for its address:
    // when it is the account's address, the account's address is verified.
    let user: User = sqlx::query_as(concat!(
        "UPDATE users SET avatar_url = COALESCE(avatar_url, $2), last_login_at = now(),
                          email_verified_at = CASE WHEN email = $3 THEN COALESCE(email_verified_at, now())
                                                   ELSE email_verified_at END
          WHERE id = $1 RETURNING ",
        user_columns!()
    ))
    .bind(user_id)
    .bind(avatar)
    .bind(&email)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    if !user.is_active {
        return Err(FlowError::AccountDisabled);
    }
    Ok(user)
}

async fn link(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, user_id: i64, sub: &str, email: &str) -> Result<(), FlowError> {
    // The (user, provider) unique index refuses a second Google account on one user
    let inserted = sqlx::query(
        "INSERT INTO user_identities (user_id, provider, provider_user_id, email) VALUES ($1, 'google', $2, $3)
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(sub)
    .bind(email)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if inserted == 0 { Err(FlowError::LinkedElsewhere) } else { Ok(()) }
}

/// Whether a user has Google linked (account page)
pub async fn is_linked(db: &sqlx::PgPool, user_id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM user_identities WHERE user_id = $1 AND provider = 'google')")
        .bind(user_id)
        .fetch_one(db)
        .await
}

/// Unlinks Google. Refused when it is the only way to sign in (no password).
pub async fn unlink(state: &AppState, user_id: i64) -> AppResult<()> {
    let mut tx = db::begin(&state.db).await?;
    let has_password: bool = sqlx::query_scalar("SELECT password_hash IS NOT NULL FROM users WHERE id = $1 FOR UPDATE")
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFound)?;
    if !has_password {
        return Err(AppError::conflict("auth.oauth.unlink_needs_password"));
    }
    let removed = sqlx::query("DELETE FROM user_identities WHERE user_id = $1 AND provider = 'google'")
        .bind(user_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(AppError::conflict("auth.oauth.not_linked"));
    }
    tx.commit().await?;
    Ok(())
}

/// Step 5: a one-time code the SPA trades for a bearer token
pub async fn issue_login_code(state: &AppState, user_id: i64) -> Result<String, FlowError> {
    let code = tokens::generate().map_err(|_| FlowError::Server)?.plain;
    let mut conn = state.cache.conn();
    redis::cmd("SET")
        .arg(login_code_key(&code))
        .arg(user_id)
        .arg("EX")
        .arg(LOGIN_CODE_TTL_SECS)
        .query_async::<()>(&mut conn)
        .await
        .map_err(|_| FlowError::Server)?;
    Ok(code)
}

/// `POST /auth/google/exchange`: the login code's user (once)
pub async fn redeem_login_code(state: &AppState, code: &str) -> AppResult<i64> {
    let mut conn = state.cache.conn();
    let user_id: Option<i64> =
        redis::cmd("GETDEL").arg(login_code_key(code)).query_async(&mut conn).await.map_err(|_| AppError::Unavailable)?;
    user_id.ok_or(AppError::BadRequest(Msg::new("auth.oauth.code_invalid")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google() -> GoogleConfig {
        GoogleConfig {
            client_id: "client.apps.googleusercontent.com".into(),
            client_secret: "secret".into(),
            redirect_uri: "http://localhost:8080/api/v1/auth/google/callback".into(),
        }
    }

    fn token(claims: serde_json::Value) -> String {
        format!("eyJhbGciOiJSUzI1NiJ9.{}.signature", URL_SAFE_NO_PAD.encode(claims.to_string()))
    }

    fn claims() -> serde_json::Value {
        serde_json::json!({
            "iss": "https://accounts.google.com", "aud": "client.apps.googleusercontent.com",
            "exp": Utc::now().timestamp() + 300, "nonce": "n1", "sub": "1234567890",
            "email": "Someone@Gmail.com", "email_verified": true, "name": "Some One"
        })
    }

    #[test]
    fn accepts_valid_claims_only() {
        assert_eq!(verify_claims(&token(claims()), &google(), "n1").unwrap().sub, "1234567890");

        let mut wrong_aud = claims();
        wrong_aud["aud"] = "someone-else".into();
        assert_eq!(verify_claims(&token(wrong_aud), &google(), "n1").unwrap_err(), FlowError::Provider);

        let mut expired = claims();
        expired["exp"] = (Utc::now().timestamp() - 1).into();
        assert_eq!(verify_claims(&token(expired), &google(), "n1").unwrap_err(), FlowError::Provider);

        assert_eq!(verify_claims(&token(claims()), &google(), "replayed").unwrap_err(), FlowError::Provider);

        let mut issuer = claims();
        issuer["iss"] = "https://evil.example".into();
        assert_eq!(verify_claims(&token(issuer), &google(), "n1").unwrap_err(), FlowError::Provider);

        let mut unverified = claims();
        unverified["email_verified"] = false.into();
        assert_eq!(verify_claims(&token(unverified), &google(), "n1").unwrap_err(), FlowError::EmailUnverified);

        assert_eq!(verify_claims("garbage", &google(), "n1").unwrap_err(), FlowError::Provider);
    }

    #[test]
    fn redirects_stay_inside_the_app() {
        assert_eq!(safe_redirect(Some("/orders/5")), "/orders/5");
        assert_eq!(safe_redirect(Some("//evil.example")), "/");
        assert_eq!(safe_redirect(Some("/\\evil.example")), "/");
        assert_eq!(safe_redirect(Some("https://evil.example")), "/");
        assert_eq!(safe_redirect(Some("/x\r\nSet-Cookie: a=b")), "/");
        assert_eq!(safe_redirect(None), "/");
    }
}
