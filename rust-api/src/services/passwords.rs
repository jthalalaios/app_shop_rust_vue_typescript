//! Password hashing with Argon2id (OWASP parameters: 19 MiB, t=2, p=1).
//!
//! Hashing is deliberately expensive, so it runs on the blocking pool behind a semaphore: a
//! login flood queues instead of starving the async workers or exhausting memory.

use std::sync::Arc;

use anyhow::anyhow;
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use tokio::sync::Semaphore;

use crate::support::errors::{AppError, AppResult};

pub const MIN_LENGTH: u64 = 10;
/// Upper bound: hashing cost must not be attacker controlled
pub const MAX_LENGTH: u64 = 128;

pub struct Passwords {
    permits: Semaphore,
    /// Verified against when the account does not exist, so a login takes the same time
    /// whether or not the email is registered (no user enumeration by timing)
    dummy_hash: String,
}

fn hash_sync(password: &str) -> anyhow::Result<String> {
    let hash: PasswordHash = Argon2::default().hash_password(password.as_bytes()).map_err(|e| anyhow!("argon2 hash: {e}"))?;
    Ok(hash.to_string())
}

fn verify_sync(password: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok(),
        Err(e) => {
            tracing::error!(error = %e, "stored password hash is not a valid PHC string");
            false
        }
    }
}

impl Passwords {
    pub fn new(concurrency: usize) -> anyhow::Result<Arc<Self>> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|e| anyhow!("OS random generator unavailable: {e}"))?;
        Ok(Arc::new(Self { permits: Semaphore::new(concurrency.max(1)), dummy_hash: hash_sync(&hex::encode(seed))? }))
    }

    pub async fn hash(&self, password: String) -> AppResult<String> {
        let _permit = self.permits.acquire().await.map_err(|e| AppError::Internal(e.into()))?;
        tokio::task::spawn_blocking(move || hash_sync(&password))
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .map_err(AppError::Internal)
    }

    /// `stored = None` (unknown account) still burns one verification and returns false
    pub async fn verify(&self, password: String, stored: Option<String>) -> AppResult<bool> {
        let _permit = self.permits.acquire().await.map_err(|e| AppError::Internal(e.into()))?;
        let known = stored.is_some();
        let hash = stored.unwrap_or_else(|| self.dummy_hash.clone());
        let ok =
            tokio::task::spawn_blocking(move || verify_sync(&password, &hash)).await.map_err(|e| AppError::Internal(e.into()))?;
        Ok(known && ok)
    }

    /// Synchronous hash for CLI seeders
    pub fn hash_blocking(password: &str) -> anyhow::Result<String> {
        hash_sync(password)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hash_and_verify() {
        let p = Passwords::new(2).unwrap();
        let h = p.hash("correct horse battery".into()).await.unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(p.verify("correct horse battery".into(), Some(h.clone())).await.unwrap());
        assert!(!p.verify("wrong".into(), Some(h)).await.unwrap());
        assert!(!p.verify("anything".into(), None).await.unwrap());
    }
}
