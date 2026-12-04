//! Opaque bearer tokens: `shop_` + 43 chars of base64url (256 bits from the OS CSPRNG).
//! The client gets the plain token once; the database keeps its SHA-256 only.

use anyhow::anyhow;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

pub const PREFIX: &str = "shop_";
const RANDOM_BYTES: usize = 32;
/// 32 bytes -> 43 base64url characters (no padding)
const ENCODED_LEN: usize = 43;

pub struct NewToken {
    pub plain: String,
    pub hash: [u8; 32],
}

pub fn generate() -> anyhow::Result<NewToken> {
    let mut bytes = [0u8; RANDOM_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("OS random generator unavailable: {e}"))?;
    let plain = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes));
    let hash = hash(&plain);
    Ok(NewToken { plain, hash })
}

pub fn hash(plain: &str) -> [u8; 32] {
    Sha256::digest(plain.as_bytes()).into()
}

/// Cheap shape check before any Redis / database lookup
pub fn is_well_formed(candidate: &str) -> bool {
    candidate.len() == PREFIX.len() + ENCODED_LEN
        && candidate.starts_with(PREFIX)
        && candidate[PREFIX.len()..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_unique_and_well_formed() {
        let a = generate().unwrap();
        let b = generate().unwrap();
        assert_ne!(a.plain, b.plain);
        assert!(is_well_formed(&a.plain));
        assert_eq!(hash(&a.plain), a.hash);
        assert!(!is_well_formed("shop_short"));
        assert!(!is_well_formed(&a.plain.replacen("shop_", "evil_", 1)));
    }
}
