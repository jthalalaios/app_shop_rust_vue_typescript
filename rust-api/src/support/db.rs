//! Transactions for contended writes (checkout, cancellations, queue claims).
//!
//! * `begin` bounds how long a statement may wait for a row lock (and run at all), so a stuck
//!   lock holder turns into a clean, retryable 503 instead of a request hanging until timeout.
//! * `retry` re-runs a whole transaction on deadlock / serialization / lock timeout
//!   (`AppError::Busy`): those are expected under contention and succeed on a second attempt.
//!   Every other error is returned immediately; the closure must be safe to re-run, which a
//!   rolled-back transaction is.

use std::{future::Future, time::Duration};

use sqlx::{PgPool, Postgres, Transaction};

use super::errors::{AppError, AppResult};

const LOCK_TIMEOUT: &str = "3s";
const STATEMENT_TIMEOUT: &str = "10s";
const MAX_ATTEMPTS: u32 = 3;

pub async fn begin(db: &PgPool) -> AppResult<Transaction<'static, Postgres>> {
    let mut tx = db.begin().await?;
    // set_config(..., is_local => true) is SET LOCAL: it ends with the transaction, so the
    // pooled connection goes back with its defaults
    sqlx::query("SELECT set_config('lock_timeout', $1, true), set_config('statement_timeout', $2, true)")
        .bind(LOCK_TIMEOUT)
        .bind(STATEMENT_TIMEOUT)
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

pub async fn retry<T, F, Fut>(operation: &'static str, mut run: F) -> AppResult<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    let mut attempt = 1;
    loop {
        match run().await {
            Err(AppError::Busy) if attempt < MAX_ATTEMPTS => {
                // Exponential backoff with jitter, so the contenders do not collide again in step
                let mut jitter = [0u8; 1];
                let _ = getrandom::fill(&mut jitter);
                let delay = Duration::from_millis(25 * 2u64.pow(attempt) + u64::from(jitter[0] % 50));
                tracing::info!(operation, attempt, ?delay, "retrying after a transient database conflict");
                tokio::time::sleep(delay).await;
                attempt += 1;
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[tokio::test]
    async fn retries_only_transient_errors_and_gives_up() {
        let calls = AtomicU32::new(0);
        let result: AppResult<u32> = retry("test", || async {
            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
            if n < 2 { Err(AppError::Busy) } else { Ok(n) }
        })
        .await;
        assert_eq!(result.unwrap(), 2);

        let calls = AtomicU32::new(0);
        let result: AppResult<()> = retry("test", || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Err(AppError::Busy)
        })
        .await;
        assert!(matches!(result, Err(AppError::Busy)));
        assert_eq!(calls.load(Ordering::SeqCst), MAX_ATTEMPTS);

        let calls = AtomicU32::new(0);
        let result: AppResult<()> = retry("test", || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Err(AppError::NotFound)
        })
        .await;
        assert!(matches!(result, Err(AppError::NotFound)));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
