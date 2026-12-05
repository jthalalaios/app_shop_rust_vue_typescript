//! Registration with email verification, login (bearer token issuance), logout, password
//! changes and preferences.

use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use sha2::{Digest, Sha256};

use crate::{
    http::{
        middleware::{auth::AuthUser, client::ClientIp},
        requests::{
            ChangePasswordRequest, LoginRequest, RegisterRequest, ResendVerificationRequest, UpdatePreferencesRequest,
            VerifyEmailRequest,
        },
        resources::{MeResource, NoticeResource, ProfileResource, RegisteredResource, TokenResource, UserResource},
    },
    models::{currency::Currency, user::User},
    policies::Role,
    services::{
        auth,
        email_verification::{self, RESEND_COOLDOWN_SECS},
        google,
        rate_limiter::OnError,
    },
    state::AppState,
    support::{
        db,
        errors::{AppError, AppResult},
        i18n::{self, Msg},
        validation::ValidatedJson,
    },
};

pub fn user_agent(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok())
}

/// Rate-limit keys must not hold raw emails (they would sit in Redis in clear text)
fn email_key(email: &str) -> String {
    hex::encode(&Sha256::digest(email.as_bytes())[..16])
}

/// Creates the account and emails a verification link. No session: the user signs in once
/// the address is confirmed.
pub async fn register(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    ValidatedJson(req): ValidatedJson<RegisterRequest>,
) -> AppResult<(StatusCode, Json<RegisteredResource>)> {
    state.limiter.hit(&format!("register:{ip}"), 10, 3600, OnError::Deny).await?;

    if req.password.to_lowercase().contains(&req.email) {
        return Err(AppError::field("password", "auth.password_contains_email"));
    }

    let hash = state.passwords.hash(req.password).await?;
    // The language the account was created in becomes its preference (and the email's)
    let locale = i18n::locale();

    // The currency the visitor was browsing in, if it is offered; else the base currency
    let max_age = state.config.exchange_rates.max_age;
    let currency = match req.currency.as_deref() {
        Some(code) => Currency::find(&state.db, code, max_age).await?.filter(|c| c.available).map(|c| c.code),
        None => None,
    };
    let currency = match currency {
        Some(code) => code,
        None => Currency::base_code(&state.db).await?,
    };

    // Account, verification token and email commit together, or not at all
    let mut tx = db::begin(&state.db).await?;
    let user = User::create(&mut *tx, &req.name, &req.email, &hash, Role::User, locale, &currency)
        .await?
        .ok_or_else(|| AppError::field("email", "auth.email_taken"))?;
    email_verification::issue(&mut tx, &state, &user, locale).await?;
    tx.commit().await?;
    state.mail.wake();
    // Starts the resend cooldown: the first email is already on its way
    let _ =
        state.limiter.hit(&format!("verify-resend:{}", email_key(&user.email)), 1, RESEND_COOLDOWN_SECS, OnError::Allow).await;
    tracing::info!(user_id = user.id, "user registered, verification email queued");

    Ok((
        StatusCode::CREATED,
        Json(RegisteredResource {
            message: Msg::new("auth.registered").arg("email", &user.email).render(locale),
            email: user.email,
            verification_required: true,
            resend_cooldown: RESEND_COOLDOWN_SECS,
        }),
    ))
}

/// Confirms an address from the emailed link (single use). Does not sign in.
pub async fn verify_email(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    ValidatedJson(req): ValidatedJson<VerifyEmailRequest>,
) -> AppResult<Json<NoticeResource>> {
    state.limiter.hit(&format!("verify:ip:{ip}"), 30, 600, OnError::Deny).await?;
    let email = email_verification::verify(&state, &req.token).await?;
    Ok(Json(NoticeResource {
        message: Msg::new("auth.verification.verified").render(i18n::locale()),
        email: Some(email),
        resend_cooldown: None,
    }))
}

/// Sends a fresh verification link. Always 202 with the same message, whether the address
/// exists, is verified already or not (no account enumeration); the limits apply to every
/// address alike.
pub async fn resend_verification(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    ValidatedJson(req): ValidatedJson<ResendVerificationRequest>,
) -> AppResult<(StatusCode, Json<NoticeResource>)> {
    let address = email_key(&req.email);
    state.limiter.hit(&format!("verify-resend:ip:{ip}"), 10, 3600, OnError::Deny).await?;
    // The cooldown first, so impatient clicks do not use up the hourly allowance
    state.limiter.hit(&format!("verify-resend:{address}"), 1, RESEND_COOLDOWN_SECS, OnError::Deny).await.map_err(
        |e| match e {
            AppError::TooManyRequests { retry_after, .. } => {
                AppError::TooManyRequests { retry_after, message: Some(Msg::new("auth.verification.wait")) }
            }
            other => other,
        },
    )?;
    state.limiter.hit(&format!("verify-resend:hour:{address}"), 5, 3600, OnError::Deny).await?;

    let locale = i18n::locale();
    email_verification::resend(&state, &req.email, locale).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(NoticeResource {
            message: Msg::new("auth.verification.sent").render(locale),
            email: None,
            resend_cooldown: Some(RESEND_COOLDOWN_SECS),
        }),
    ))
}

pub async fn login(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    headers: HeaderMap,
    ValidatedJson(req): ValidatedJson<LoginRequest>,
) -> AppResult<Json<TokenResource>> {
    // Brute force: per IP, per IP + account, and per account across IPs (distributed guessing).
    // Fail closed: with Redis down nobody can log in, rather than everybody guessing freely.
    let account = email_key(&req.email);
    state.limiter.hit(&format!("login:ip:{ip}"), 20, 60, OnError::Deny).await?;
    state.limiter.hit(&format!("login:pair:{ip}:{account}"), 5, 300, OnError::Deny).await?;
    state.limiter.hit(&format!("login:account:{account}"), 50, 3600, OnError::Deny).await?;

    let user = User::find_by_email(&state.db, &req.email).await?;
    // Unknown email, or a Google-only account (no password), still costs one Argon2
    // verification against a dummy hash: same timing, no enumeration
    let stored = user.as_ref().and_then(|u| u.password_hash.clone());
    let valid = state.passwords.verify(req.password, stored).await?;
    let user = match user {
        Some(user) if valid => user,
        _ => {
            tracing::info!(%ip, "failed login");
            return Err(AppError::InvalidCredentials);
        }
    };
    if !user.is_active {
        return Err(AppError::Forbidden("auth.disabled".into()));
    }
    // Only after the password matched: the answer tells nothing to someone who guesses
    if user.email_verified_at.is_none() {
        return Err(AppError::Forbidden("auth.email_unverified".into()));
    }

    let device = req.device_name.as_deref().unwrap_or("web");
    let token = auth::issue_token(&state, user.id, device, &ip.to_string(), user_agent(&headers)).await?;
    User::record_login(&state.db, user.id).await?;
    tracing::info!(user_id = user.id, "user logged in");

    Ok(Json(TokenResource { token: token.plain, token_type: "Bearer", expires_at: token.expires_at, user: user.into() }))
}

pub async fn me(user: AuthUser) -> Json<MeResource> {
    Json(MeResource::from(&user))
}

/// Full profile from the database (the identity above is cached and minimal)
pub async fn profile(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<ProfileResource>> {
    let record = User::find(&state.db, user.id).await?.ok_or(AppError::Unauthenticated)?;
    let google_linked = google::is_linked(&state.db, user.id).await?;
    Ok(Json(ProfileResource { user: record.into(), google_linked }))
}

pub async fn update_preferences(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedJson(req): ValidatedJson<UpdatePreferencesRequest>,
) -> AppResult<Json<UserResource>> {
    if let Some(code) = &req.currency {
        // Only a currency customers can actually use right now
        let max_age = state.config.exchange_rates.max_age;
        let usable = crate::models::currency::Currency::find(&state.db, code, max_age).await?.is_some_and(|c| c.available);
        if !usable {
            return Err(AppError::field("currency", "currency.unavailable"));
        }
    }
    let updated =
        User::update_preferences(&state.db, user.id, req.locale, req.currency.as_deref()).await.map_err(|e| match &e {
            // Removed between the check and the write
            sqlx::Error::Database(db) if db.is_foreign_key_violation() => AppError::field("currency", "currency.unavailable"),
            _ => e.into(),
        })?;
    Ok(Json(updated.ok_or(AppError::Unauthenticated)?.into()))
}

pub async fn logout(State(state): State<AppState>, user: AuthUser) -> AppResult<StatusCode> {
    auth::revoke_token(&state, user.token_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn logout_all(State(state): State<AppState>, user: AuthUser) -> AppResult<StatusCode> {
    auth::revoke_user_tokens(&state, user.id, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn change_password(
    State(state): State<AppState>,
    user: AuthUser,
    ValidatedJson(req): ValidatedJson<ChangePasswordRequest>,
) -> AppResult<StatusCode> {
    state.limiter.hit(&format!("password:{}", user.id), 5, 900, OnError::Deny).await?;

    let record = User::find(&state.db, user.id).await?.ok_or(AppError::Unauthenticated)?;
    match (&record.password_hash, &req.current_password) {
        (Some(hash), Some(current)) => {
            if !state.passwords.verify(current.clone(), Some(hash.clone())).await? {
                return Err(AppError::field("current_password", "auth.current_password_incorrect"));
            }
            if &req.password == current {
                return Err(AppError::field("password", "auth.password_unchanged"));
            }
        }
        (Some(_), None) => return Err(AppError::field("current_password", "validation.current_password_required")),
        // A Google-only account sets its first password; it is already signed in through Google
        (None, _) => {}
    }
    if req.password.to_lowercase().contains(&record.email) {
        return Err(AppError::field("password", "auth.password_contains_email"));
    }

    let hash = state.passwords.hash(req.password).await?;
    User::update_password(&state.db, user.id, &hash).await?;
    // Every other session is signed out; this one stays
    auth::revoke_user_tokens(&state, user.id, Some(user.token_id)).await?;
    tracing::info!(user_id = user.id, "password changed");
    Ok(StatusCode::NO_CONTENT)
}
