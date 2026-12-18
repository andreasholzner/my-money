//! The service key (US-8): a key for programs the owner runs, such as the
//! backup binary, which cannot type the second factor's code. It opens only
//! the routes made for them.
//!
//! A key is 32 random bytes, 256 bits: no one guesses it, online or from a
//! copy of the ledger, so a plain SHA-256 of it is enough to keep.

use sha2::{Digest, Sha256};

/// One service key. No `Debug`, so it cannot end up in a log.
pub struct ServiceKey(String);

impl ServiceKey {
    /// A new random key, as 64 hex digits.
    pub fn generate() -> Result<ServiceKey, getrandom::Error> {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes)?;
        Ok(ServiceKey(hex::encode(bytes)))
    }

    /// The key as a program sends it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What the ledger keeps of `key`: the hash of the key as sent.
pub fn hash(key: &str) -> [u8; 32] {
    Sha256::digest(key.as_bytes()).into()
}
