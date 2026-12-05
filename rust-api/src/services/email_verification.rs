//! Email verification for password registrations.
//!
//! * A registration creates the user, a single-use link token and the email in one
//!   transaction. Only the token's SHA-256 is stored, pinned to the address it went to.
//! * Signing in with a password requires a verified address (checked after the password, so
//!   the answer reveals nothing to someone who does not know it).
//! * Verifying consumes the token (DELETE ... RETURNING): a link works once, even when two
//!   tabs race. It does not sign the user in. A link forwarded or opened by a mail scanner
//!   must not hand out a session.
//! * Resending answers the same way whether the address exists or not (no account
//!   enumeration) and is rate limited per IP and per address, with a cooldown.
//! * Registrations never verified are deleted after a week, so nobody can hold an address
//!   they do not own (the hourly maintenance job).

use chrono::{DateTime, Utc};
use sqlx::{PgConnection, PgPool};

use crate::{
    models::user::User,
    services::{
        mail::{self, Email, template},
        tokens,
    },
    state::AppState,
    support::{
        db,
        errors::{AppError, AppResult},
        i18n::{Locale, Msg},
    },
};

pub const EMAIL_KIND: &str = "verify_email";
/// Minimum seconds between two verification emails to one address (also shown by the SPA)
pub const RESEND_COOLDOWN_SECS: u64 = 60;
/// Never-verified registrations older than this are removed
const UNVERIFIED_RETENTION_DAYS: i32 = 7;

/// Link the SPA's `/verify-email` page handles
fn link(app_url: &str, token: &str) -> String {
    format!("{app_url}/verify-email?token={token}")
}

/// Replaces the user's verification token and queues the email, in the caller's transaction.
/// The caller wakes the mail worker after committing.
pub async fn issue(conn: &mut PgConnection, state: &AppState, user: &User, locale: Locale) -> AppResult<()> {
    let token = tokens::generate()?;
    let ttl = state.config.mail.verification_ttl;
    sqlx::query(
        "INSERT INTO email_verification_tokens (user_id, email, token_hash, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(secs => $4))
         ON CONFLICT (user_id) DO UPDATE
            SET email = EXCLUDED.email, token_hash = EXCLUDED.token_hash,
                expires_at = EXCLUDED.expires_at, created_at = now()",
    )
    .bind(user.id)
    .bind(&user.email)
    .bind(&token.hash[..])
    .bind(ttl.as_secs_f64())
    .execute(&mut *conn)
    .await?;

    let url = link(&state.config.app_url, &token.plain);
    let content = template::verify_email(state.mail.theme(), locale, &user.name, &user.email, &url, ttl.as_secs().div_ceil(60));
    let email = Email {
        kind: EMAIL_KIND,
        user_id: Some(user.id),
        to_email: user.email.clone(),
        to_name: Some(user.name.clone()),
        content,
    };
    mail::enqueue(conn, &email).await?;
    Ok(())
}

/// Consumes a link token and marks the address verified. Returns the verified address.
pub async fn verify(state: &AppState, token: &str) -> AppResult<String> {
    let invalid = || AppError::BadRequest(Msg::new("auth.verification.invalid"));
    if !tokens::is_well_formed(token) {
        return Err(invalid());
    }
    let hash = tokens::hash(token);

    let mut tx = db::begin(&state.db).await?;
    let consumed: Option<(i64, String, DateTime<Utc>)> =
        sqlx::query_as("DELETE FROM email_verification_tokens WHERE token_hash = $1 RETURNING user_id, email, expires_at")
            .bind(&hash[..])
            .fetch_optional(&mut *tx)
            .await?;
    let Some((user_id, email, expires_at)) = consumed else {
        return Err(invalid());
    };
    if expires_at <= Utc::now() {
        // The dead token goes either way; the user asks for a new link
        tx.commit().await?;
        return Err(AppError::BadRequest(Msg::new("auth.verification.expired")));
    }
    // Still the same address (and still an account)
    let verified: Option<String> = sqlx::query_scalar(
        "UPDATE users SET email_verified_at = COALESCE(email_verified_at, now()), updated_at = now()
          WHERE id = $1 AND email = $2
      RETURNING email",
    )
    .bind(user_id)
    .bind(&email)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;

    let email = verified.ok_or_else(invalid)?;
    tracing::info!(user_id, "email verified");
    Ok(email)
}

/// A new link for an unverified password account. Does nothing, silently, for unknown,
/// verified, disabled or Google-only accounts; the caller answers the same in every case.
pub async fn resend(state: &AppState, email: &str, locale: Locale) -> AppResult<()> {
    let Some(user) = User::find_by_email(&state.db, email).await? else { return Ok(()) };
    if user.email_verified_at.is_some() || !user.is_active || user.password_hash.is_none() {
        return Ok(());
    }
    let mut tx = db::begin(&state.db).await?;
    issue(&mut tx, state, &user, locale).await?;
    tx.commit().await?;
    state.mail.wake();
    tracing::info!(user_id = user.id, "verification email re-sent");
    Ok(())
}

/// Hourly maintenance: expired tokens, abandoned registrations, old outbox rows
pub async fn prune(db: &PgPool) -> sqlx::Result<(u64, u64)> {
    sqlx::query("DELETE FROM email_verification_tokens WHERE expires_at < now() - interval '1 day'").execute(db).await?;
    // In batches, so a backlog never holds long locks. Unverified accounts cannot sign in, so
    // they own nothing; the order check is a belt-and-braces guard for the RESTRICT key.
    let users = sqlx::query(
        "DELETE FROM users WHERE id IN (
             SELECT u.id FROM users u
              WHERE u.email_verified_at IS NULL
                AND u.created_at < now() - make_interval(days => $1)
                AND NOT EXISTS (SELECT 1 FROM email_verification_tokens t WHERE t.user_id = u.id AND t.expires_at > now())
                AND NOT EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id)
              ORDER BY u.created_at
              LIMIT 1000)",
    )
    .bind(UNVERIFIED_RETENTION_DAYS)
    .execute(db)
    .await?
    .rows_affected();
    let emails = mail::prune(db).await?;
    Ok((users, emails))
}
