//! Registration, login (bearer token issuance), logout and password changes.

use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use sha2::{Digest, Sha256};

use crate::{
    http::{
        middleware::{auth::AuthUser, client::ClientIp},
        requests::{ChangePasswordRequest, LoginRequest, RegisterRequest},
        resources::{MeResource, TokenResource, UserResource},
    },
    models::user::User,
    policies::Role,
    services::{auth, rate_limiter::OnError},
    state::AppState,
    support::{
        errors::{AppError, AppResult},
        validation::ValidatedJson,
    },
};

fn user_agent(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok())
}

/// Rate-limit keys must not hold raw emails (they would sit in Redis in clear text)
fn email_key(email: &str) -> String {
    hex::encode(&Sha256::digest(email.as_bytes())[..16])
}

pub async fn register(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    headers: HeaderMap,
    ValidatedJson(req): ValidatedJson<RegisterRequest>,
) -> AppResult<(StatusCode, Json<TokenResource>)> {
    state.limiter.hit(&format!("register:{ip}"), 10, 3600, OnError::Deny).await?;

    if req.password.to_lowercase().contains(&req.email) {
        return Err(AppError::field("password", "The password must not contain your email address."));
    }

    let hash = state.passwords.hash(req.password).await?;
    let user = User::create(&state.db, &req.name, &req.email, &hash, Role::User)
        .await?
        .ok_or_else(|| AppError::field("email", "The email has already been taken."))?;

    let token = auth::issue_token(&state, user.id, "web", &ip.to_string(), user_agent(&headers)).await?;
    User::record_login(&state.db, user.id).await?;
    tracing::info!(user_id = user.id, "user registered");

    Ok((
        StatusCode::CREATED,
        Json(TokenResource { token: token.plain, token_type: "Bearer", expires_at: token.expires_at, user: user.into() }),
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
    // Unknown email still costs one Argon2 verification: same timing, no enumeration
    let valid = state.passwords.verify(req.password, user.as_ref().map(|u| u.password_hash.clone())).await?;
    let user = match user {
        Some(user) if valid => user,
        _ => {
            tracing::info!(%ip, "failed login");
            return Err(AppError::InvalidCredentials);
        }
    };
    if !user.is_active {
        return Err(AppError::Forbidden("This account has been disabled."));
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
pub async fn profile(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<UserResource>> {
    let user = User::find(&state.db, user.id).await?.ok_or(AppError::Unauthenticated)?;
    Ok(Json(user.into()))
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
    if !state.passwords.verify(req.current_password.clone(), Some(record.password_hash)).await? {
        return Err(AppError::field("current_password", "The current password is incorrect."));
    }
    if req.password == req.current_password {
        return Err(AppError::field("password", "The new password must be different from the current one."));
    }
    if req.password.to_lowercase().contains(&record.email) {
        return Err(AppError::field("password", "The password must not contain your email address."));
    }

    let hash = state.passwords.hash(req.password).await?;
    User::update_password(&state.db, user.id, &hash).await?;
    // Every other session is signed out; this one stays
    auth::revoke_user_tokens(&state, user.id, Some(user.token_id)).await?;
    tracing::info!(user_id = user.id, "password changed");
    Ok(StatusCode::NO_CONTENT)
}
