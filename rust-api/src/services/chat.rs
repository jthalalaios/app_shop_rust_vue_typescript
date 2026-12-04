//! Global chat: posting (mute check + per-user cooldown) and moderation.
//!
//! The cooldown ("one message every N seconds") is a Redis `SET NX EX`, atomic across every
//! replica and every connection of the user. Redis is required here: without it the cooldown
//! cannot be enforced, so posting fails closed (503) rather than letting floods through.

use chrono::{Duration as ChronoDuration, Utc};

use crate::{
    http::{middleware::auth::AuthUser, requests::MuteRequest},
    models::chat::{ChatMessage, Mute},
    policies::{Permission, Role, can_moderate},
    services::{
        cache,
        realtime::events::{Event, Topic},
    },
    state::AppState,
    support::{
        db,
        errors::{AppError, AppResult},
        i18n::Msg,
    },
};

fn cooldown_key(user_id: i64) -> String {
    cache::key(format_args!("chat:cooldown:{user_id}"))
}

fn muted_error(mute: &Mute) -> AppError {
    let msg = match mute.expires_at {
        Some(until) => Msg::new("chat.muted_until").arg("until", until.format("%Y-%m-%d %H:%M UTC")),
        None => Msg::new("chat.muted"),
    };
    AppError::Forbidden(msg)
}

/// Posts to the global room and broadcasts it
pub async fn post(state: &AppState, user: &AuthUser, body: &str) -> AppResult<ChatMessage> {
    user.authorize(Permission::ChatPost)?;
    if let Some(mute) = Mute::active_for(&state.db, user.id).await? {
        return Err(muted_error(&mute));
    }

    let cooldown = state.config.chat_cooldown_secs;
    let key = cooldown_key(user.id);
    let mut conn = state.cache.conn();
    let claimed: Option<String> =
        redis::cmd("SET").arg(&key).arg(1).arg("NX").arg("EX").arg(cooldown).query_async(&mut conn).await.map_err(|e| {
            tracing::error!(error = %e, "chat cooldown store unavailable");
            AppError::Unavailable
        })?;
    if claimed.is_none() {
        let ttl: i64 = redis::cmd("TTL").arg(&key).query_async(&mut conn).await.unwrap_or(cooldown as i64);
        let retry_after = u64::try_from(ttl).unwrap_or(cooldown).clamp(1, cooldown);
        return Err(AppError::TooManyRequests {
            retry_after,
            message: Some(Msg::new("chat.cooldown").arg("seconds", retry_after)),
        });
    }

    let message = match ChatMessage::create(&state.db, user.id, body).await {
        Ok(m) => m,
        Err(e) => {
            // Nothing was posted: do not make the user wait for a message that does not exist
            let _: redis::RedisResult<()> = redis::cmd("DEL").arg(&key).query_async(&mut conn).await;
            return Err(e.into());
        }
    };
    state.hub.publish(&Topic::Global, &Event::ChatMessage(message.clone())).await;
    Ok(message)
}

/// Mutes a user in the global chat (moderators; see `policies::can_moderate`)
pub async fn mute(state: &AppState, actor: &AuthUser, req: &MuteRequest) -> AppResult<Mute> {
    actor.authorize(Permission::ChatModerate)?;
    let expires_at = req.minutes.map(|m| Utc::now() + ChronoDuration::minutes(i64::from(m)));

    let mut tx = db::begin(&state.db).await?;
    // Share-locked: the target's role cannot change between the policy check and the mute
    let role: Option<String> =
        sqlx::query_scalar("SELECT role FROM users WHERE id = $1 FOR SHARE").bind(req.user_id).fetch_optional(&mut *tx).await?;
    let role = role.and_then(|r| Role::parse(&r)).ok_or(AppError::NotFound)?;
    can_moderate(actor, req.user_id, role)?;
    let mute = Mute::upsert(&mut tx, req.user_id, actor.id, req.reason.as_deref(), expires_at).await?;
    tx.commit().await?;

    state
        .hub
        .publish(&Topic::User(req.user_id), &Event::ChatMuted { expires_at: mute.expires_at, reason: mute.reason.clone() })
        .await;
    tracing::info!(actor_id = actor.id, target_id = req.user_id, ?expires_at, "chat mute");
    Ok(mute)
}

pub async fn unmute(state: &AppState, actor: &AuthUser, target_id: i64) -> AppResult<()> {
    actor.authorize(Permission::ChatModerate)?;
    let mut tx = db::begin(&state.db).await?;
    let role: Option<String> =
        sqlx::query_scalar("SELECT role FROM users WHERE id = $1 FOR SHARE").bind(target_id).fetch_optional(&mut *tx).await?;
    let role = role.and_then(|r| Role::parse(&r)).ok_or(AppError::NotFound)?;
    can_moderate(actor, target_id, role)?;
    if !Mute::remove(&mut tx, target_id, actor.id).await? {
        return Err(AppError::conflict("chat.not_muted"));
    }
    tx.commit().await?;

    state.hub.publish(&Topic::User(target_id), &Event::ChatUnmuted {}).await;
    tracing::info!(actor_id = actor.id, target_id, "chat unmute");
    Ok(())
}
