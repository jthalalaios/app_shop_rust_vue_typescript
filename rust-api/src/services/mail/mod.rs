//! Outgoing email: a transactional outbox delivered by a background worker over SMTP.
//!
//! * `enqueue` writes the email in the caller's transaction, so it exists exactly when the
//!   change that caused it commits. Nothing talks to SMTP inside a request.
//! * Every replica runs a worker. It claims due rows with `FOR UPDATE SKIP LOCKED` and leases
//!   them by pushing `next_attempt_at` forward, then sends outside any transaction. If a
//!   worker dies mid-send, the lease runs out and another worker retries the row. Delivery is
//!   at least once, which is right for links that can be used only once anyway.
//! * Failures back off exponentially. A permanent SMTP rejection (5xx, except
//!   authentication) or the last attempt gives up and logs an error. Bodies are cleared once
//!   an email is delivered or abandoned, because they can contain verification links.
//! * Transports: `smtp` (Gmail or any provider, STARTTLS/TLS via rustls) and `log`
//!   (development: the email is written to the log, like Laravel's log mailer).
//! * Fallback (development only, `MAIL_FALLBACK_HOST`): when the SMTP provider fails for any
//!   reason, the same message goes to a local catcher (Mailpit) at once. The email is marked
//!   sent, and `last_error` keeps the provider's error, so a broken Gmail setup never blocks
//!   sign-ups while developing.

pub mod template;

use std::{sync::Arc, time::Duration};

use anyhow::Context;
use futures_util::StreamExt;
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, MultiPart},
    transport::smtp::{PoolConfig, authentication::Credentials, extension::ClientId},
};
use sqlx::{PgConnection, PgPool};
use tokio::sync::Notify;

use crate::{
    config::{Config, MailEncryption, MailTransport},
    state::AppState,
};

pub use template::{Rendered, Theme};

/// Emails claimed per round trip, and sent concurrently (also the SMTP pool size)
const BATCH: i64 = 20;
const CONCURRENCY: usize = 4;
/// How long a claimed email belongs to its worker. Far longer than one SMTP exchange.
const LEASE_SECS: f64 = 300.0;
/// Safety net when no wake-up arrives (another replica enqueued, retries came due)
const POLL_EVERY: Duration = Duration::from_secs(10);
pub const MAX_ATTEMPTS: i32 = 8;
/// Finished emails (bodies already cleared) are kept this long for support questions
const KEEP_FINISHED_DAYS: i32 = 30;

/// A rendered email for one recipient, ready for the outbox
pub struct Email {
    /// What it is (`verify_email`), for logs and support
    pub kind: &'static str,
    pub user_id: Option<i64>,
    pub to_email: String,
    pub to_name: Option<String>,
    pub content: Rendered,
}

enum Transport {
    Smtp(AsyncSmtpTransport<Tokio1Executor>),
    Log,
}

/// The development catcher behind the primary SMTP server
struct Fallback {
    smtp: AsyncSmtpTransport<Tokio1Executor>,
    /// `mailpit:1025`, for logs and the outbox row
    label: String,
}

/// Where an email went
enum Delivery {
    Primary,
    /// The provider failed with `primary_error`; the catcher took the email
    Fallback {
        label: String,
        primary_error: String,
    },
}

struct Inner {
    transport: Transport,
    fallback: Option<Fallback>,
    from: Mailbox,
    /// Right-hand side of generated Message-IDs (the app's host)
    domain: String,
    theme: Theme,
    wake: Notify,
}

/// The mail service in `AppState`: theme for rendering, and the worker's wake-up signal
#[derive(Clone)]
pub struct Mail {
    inner: Arc<Inner>,
}

fn app_host(app_url: &str) -> String {
    let authority = app_url.split_once("://").map_or(app_url, |(_, rest)| rest);
    // Strip the port (bracketed IPv6 hosts keep their brackets)
    match authority.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host.to_owned(),
        _ => authority.to_owned(),
    }
}

impl Mail {
    pub fn new(config: &Config) -> anyhow::Result<Self> {
        let mail = &config.mail;
        let domain = app_host(&config.app_url);
        let transport = match &mail.transport {
            MailTransport::Log => Transport::Log,
            MailTransport::Smtp(smtp) => {
                let builder = match smtp.encryption {
                    MailEncryption::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&smtp.host)
                        .context("invalid MAIL_HOST for STARTTLS")?,
                    MailEncryption::Tls => {
                        AsyncSmtpTransport::<Tokio1Executor>::relay(&smtp.host).context("invalid MAIL_HOST for TLS")?
                    }
                    MailEncryption::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&smtp.host),
                };
                let mut builder = builder
                    .port(smtp.port)
                    .timeout(Some(smtp.timeout))
                    // EHLO with the app's own name, not the container's random hostname
                    .hello_name(ClientId::Domain(domain.trim_matches(['[', ']']).to_owned()))
                    .pool_config(PoolConfig::new().max_size(CONCURRENCY as u32).idle_timeout(Duration::from_secs(60)));
                if let Some((user, password)) = &smtp.credentials {
                    builder = builder.credentials(Credentials::new(user.clone(), password.clone()));
                }
                Transport::Smtp(builder.build())
            }
        };
        let fallback = mail.fallback.as_ref().map(|f| Fallback {
            // Plain SMTP without login: a local catcher (config refuses this in production)
            smtp: AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&f.host)
                .port(f.port)
                .timeout(Some(Duration::from_secs(10)))
                .hello_name(ClientId::Domain(domain.trim_matches(['[', ']']).to_owned()))
                .pool_config(PoolConfig::new().max_size(CONCURRENCY as u32).idle_timeout(Duration::from_secs(60)))
                .build(),
            label: format!("{}:{}", f.host, f.port),
        });
        let from = Mailbox::new(
            Some(mail.from_name.clone()),
            mail.from_address.parse().with_context(|| format!("MAIL_FROM_ADDRESS {:?} is invalid", mail.from_address))?,
        );
        let theme = Theme::new(&config.app_name, &config.app_url, &mail.brand_color);
        Ok(Self { inner: Arc::new(Inner { transport, fallback, from, domain, theme, wake: Notify::new() }) })
    }

    pub fn theme(&self) -> &Theme {
        &self.inner.theme
    }

    /// Tells this replica's worker that email is waiting. Call after the transaction that
    /// enqueued it has committed.
    pub fn wake(&self) {
        self.inner.wake.notify_one();
    }

    fn message(&self, row: &Claimed) -> Result<Message, Failure> {
        let to_address = row.to_email.parse().map_err(|e| Failure::permanent(format!("invalid recipient: {e}")))?;
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|e| Failure::transient(format!("random generator: {e}")))?;
        Message::builder()
            .from(self.inner.from.clone())
            .to(Mailbox::new(row.to_name.clone(), to_address))
            .subject(row.subject.clone())
            .message_id(Some(format!("<{}@{}>", hex::encode(id), self.inner.domain.trim_matches(['[', ']']))))
            .multipart(MultiPart::alternative_plain_html(row.body_text.clone(), row.body_html.clone()))
            .map_err(|e| Failure::permanent(format!("cannot build the message: {e}")))
    }

    /// Sends through the provider; if that fails and a fallback is configured, to the catcher.
    /// A message that cannot even be built (invalid recipient) is not the provider's fault and
    /// never reaches the fallback.
    async fn send(&self, row: &Claimed) -> Result<Delivery, Failure> {
        let message = self.message(row)?;
        let primary = match self.send_primary(row, message.clone()).await {
            Ok(()) => return Ok(Delivery::Primary),
            Err(failure) => failure,
        };
        let Some(fallback) = &self.inner.fallback else { return Err(primary) };
        match fallback.smtp.send(message).await {
            Ok(_) => {
                tracing::warn!(
                    id = row.id,
                    kind = %row.kind,
                    fallback = %fallback.label,
                    primary_error = %primary.message,
                    "email provider failed; delivered to the development mail catcher instead"
                );
                Ok(Delivery::Fallback { label: fallback.label.clone(), primary_error: primary.message })
            }
            // Both down: retry later, keeping the provider's verdict on permanence
            Err(e) => Err(Failure {
                permanent: primary.permanent,
                message: format!("{}; fallback {}: {e}", primary.message, fallback.label),
            }),
        }
    }

    async fn send_primary(&self, row: &Claimed, message: Message) -> Result<(), Failure> {
        match &self.inner.transport {
            Transport::Log => {
                tracing::info!(
                    id = row.id,
                    kind = %row.kind,
                    to = %row.to_email,
                    subject = %row.subject,
                    body = %row.body_text,
                    "email written to the log (MAIL_MAILER=log), not sent"
                );
                Ok(())
            }
            Transport::Smtp(smtp) => smtp.send(message).await.map(drop).map_err(|e| {
                let code = e.status().map(|c| c.to_string());
                // 530/534/535: authentication problems are configuration, fixable without
                // losing the email; keep retrying. Any other 5xx will not change.
                let auth_problem = code.as_deref().is_some_and(|c| matches!(c, "530" | "534" | "535"));
                let message = format!("{}{}", code.map(|c| format!("[{c}] ")).unwrap_or_default(), e);
                if auth_problem {
                    tracing::error!(error = %message, "SMTP authentication failed: check MAIL_USERNAME / MAIL_PASSWORD");
                }
                if e.is_permanent() && !auth_problem { Failure::permanent(message) } else { Failure::transient(message) }
            }),
        }
    }

    /// Logs whether the SMTP server is reachable (and accepts the credentials) at startup, so a
    /// wrong Gmail App Password shows up in the first log lines, not on the first registration
    pub fn spawn_connection_check(&self) {
        let Transport::Smtp(_) = &self.inner.transport else {
            tracing::warn!("MAIL_MAILER=log: emails are written to the log, not sent");
            return;
        };
        let mail = self.clone();
        tokio::spawn(async move {
            let Transport::Smtp(smtp) = &mail.inner.transport else { return };
            match smtp.test_connection().await {
                Ok(true) => tracing::info!("SMTP server reachable"),
                Ok(false) => tracing::warn!("SMTP server did not answer the connection check"),
                Err(e) if mail.inner.fallback.is_some() => {
                    tracing::warn!(error = %e, "SMTP connection check failed; emails go to the fallback catcher meanwhile")
                }
                Err(e) => tracing::warn!(error = %e, "SMTP connection check failed; emails stay queued until it works"),
            }
            if let Some(fallback) = &mail.inner.fallback {
                match fallback.smtp.test_connection().await {
                    Ok(true) => tracing::info!(fallback = %fallback.label, "fallback mail catcher reachable"),
                    _ => tracing::warn!(fallback = %fallback.label, "fallback mail catcher unreachable"),
                }
            }
        });
    }
}

struct Failure {
    permanent: bool,
    message: String,
}

impl Failure {
    fn permanent(message: String) -> Self {
        Self { permanent: true, message }
    }
    fn transient(message: String) -> Self {
        Self { permanent: false, message }
    }
}

/// Puts an email in the outbox, inside the caller's transaction
pub async fn enqueue(conn: &mut PgConnection, email: &Email) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO outbound_emails (kind, user_id, to_email, to_name, subject, body_html, body_text)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(email.kind)
    .bind(email.user_id)
    .bind(&email.to_email)
    .bind(email.to_name.as_deref().map(|n| n.chars().take(100).collect::<String>()))
    .bind(&email.content.subject)
    .bind(&email.content.html)
    .bind(&email.content.text)
    .fetch_one(&mut *conn)
    .await
}

#[derive(sqlx::FromRow)]
struct Claimed {
    id: i64,
    kind: String,
    to_email: String,
    to_name: Option<String>,
    subject: String,
    body_html: String,
    body_text: String,
    attempts: i32,
}

/// Claims due emails for this worker (lease + attempt count in one statement)
async fn claim(db: &PgPool) -> sqlx::Result<Vec<Claimed>> {
    sqlx::query_as(
        "UPDATE outbound_emails
            SET attempts = attempts + 1, next_attempt_at = now() + make_interval(secs => $2)
          WHERE id IN (SELECT id FROM outbound_emails
                        WHERE sent_at IS NULL AND failed_at IS NULL AND next_attempt_at <= now()
                        ORDER BY next_attempt_at
                        LIMIT $1
                        FOR UPDATE SKIP LOCKED)
      RETURNING id, kind, to_email, to_name, subject, body_html, body_text, attempts",
    )
    .bind(BATCH)
    .bind(LEASE_SECS)
    .fetch_all(db)
    .await
}

/// Seconds to wait after the `attempts`-th failure: 30 s, 1, 2, 4, 8 … minutes, at most 1 h
fn backoff_secs(attempts: i32) -> f64 {
    let exponent = attempts.clamp(1, 16) - 1;
    (30.0 * 2f64.powi(exponent)).min(3600.0)
}

fn truncate(message: &str) -> String {
    message.chars().take(1000).collect()
}

async fn deliver(db: &PgPool, mail: &Mail, row: Claimed) {
    let outcome = mail.send(&row).await;
    let result = match &outcome {
        Ok(delivery) => {
            // Sent; after a fallback, the row remembers that the provider did not take it
            let note = match delivery {
                Delivery::Primary => {
                    tracing::info!(id = row.id, kind = %row.kind, attempts = row.attempts, "email sent");
                    None
                }
                Delivery::Fallback { label, primary_error } => {
                    Some(truncate(&format!("delivered to the fallback {label}; provider error: {primary_error}")))
                }
            };
            sqlx::query(
                "UPDATE outbound_emails SET sent_at = now(), body_html = NULL, body_text = NULL, last_error = $2
                  WHERE id = $1 AND sent_at IS NULL AND failed_at IS NULL",
            )
            .bind(row.id)
            .bind(note)
            .execute(db)
            .await
        }
        Err(failure) if failure.permanent || row.attempts >= MAX_ATTEMPTS => {
            tracing::error!(id = row.id, kind = %row.kind, attempts = row.attempts, error = %failure.message, "email abandoned");
            sqlx::query(
                "UPDATE outbound_emails SET failed_at = now(), body_html = NULL, body_text = NULL, last_error = $2
                  WHERE id = $1 AND sent_at IS NULL AND failed_at IS NULL",
            )
            .bind(row.id)
            .bind(truncate(&failure.message))
            .execute(db)
            .await
        }
        Err(failure) => {
            let wait = backoff_secs(row.attempts);
            tracing::warn!(id = row.id, kind = %row.kind, attempts = row.attempts, retry_in_secs = wait, error = %failure.message, "email delivery failed, will retry");
            sqlx::query(
                "UPDATE outbound_emails SET next_attempt_at = now() + make_interval(secs => $2), last_error = $3
                  WHERE id = $1 AND sent_at IS NULL AND failed_at IS NULL",
            )
            .bind(row.id)
            .bind(wait)
            .bind(truncate(&failure.message))
            .execute(db)
            .await
        }
    };
    // The lease covers this: the row is retried when it runs out (a duplicate at worst)
    if let Err(e) = result {
        tracing::error!(id = row.id, error = %e, "could not record the email's delivery state");
    }
}

/// Sends everything due, batch after batch; returns how many emails were handled
async fn drain(db: &PgPool, mail: &Mail) -> sqlx::Result<usize> {
    let mut handled = 0;
    loop {
        let batch = claim(db).await?;
        if batch.is_empty() {
            return Ok(handled);
        }
        handled += batch.len();
        futures_util::stream::iter(batch).for_each_concurrent(CONCURRENCY, |row| deliver(db, mail, row)).await;
    }
}

/// The outbox worker of this replica
pub fn spawn_worker(state: &AppState) {
    let db = state.db.clone();
    let mail = state.mail.clone();
    mail.spawn_connection_check();
    tokio::spawn(async move {
        loop {
            if let Err(e) = drain(&db, &mail).await {
                tracing::warn!(error = %e, "email outbox unavailable");
            }
            tokio::select! {
                _ = mail.inner.wake.notified() => {}
                _ = tokio::time::sleep(POLL_EVERY) => {}
            }
        }
    });
}

/// Drops finished outbox rows past their retention (the hourly maintenance job)
pub async fn prune(db: &PgPool) -> sqlx::Result<u64> {
    Ok(sqlx::query(
        "DELETE FROM outbound_emails
          WHERE (sent_at IS NOT NULL OR failed_at IS NOT NULL) AND created_at < now() - make_interval(days => $1)",
    )
    .bind(KEEP_FINISHED_DAYS)
    .execute(db)
    .await?
    .rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_is_capped() {
        assert_eq!(backoff_secs(1), 30.0);
        assert_eq!(backoff_secs(2), 60.0);
        assert_eq!(backoff_secs(5), 480.0);
        assert_eq!(backoff_secs(8), 3600.0);
        assert_eq!(backoff_secs(100), 3600.0);
        assert_eq!(backoff_secs(0), 30.0);
    }

    #[test]
    fn host_of_the_app_url() {
        assert_eq!(app_host("https://shop.example.com"), "shop.example.com");
        assert_eq!(app_host("http://localhost:8080"), "localhost");
        assert_eq!(app_host("http://[::1]:8080"), "[::1]");
    }

    #[test]
    fn error_messages_are_bounded() {
        assert_eq!(truncate(&"ω".repeat(5000)).chars().count(), 1000);
    }
}
