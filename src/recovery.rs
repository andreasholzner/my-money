//! Recovery codes (US-4): a few one-time codes that stand in for the second
//! factor's code when the phone is lost.
//!
//! A code is 16 random digits, about 53 bits: far too many to guess online,
//! so a plain SHA-256 of it is enough to keep. Offline, from a copy of the
//! ledger, it would take a lot of computing; that copy holds the TOTP secret
//! anyway, and the password is still needed. Digits only,
//! so it is typed into the same field as a TOTP code, on the phone's number
//! pad.

use sha2::{Digest, Sha256};

/// How many codes are made when the second factor is set up.
pub const COUNT: usize = 8;

/// How many digits a code has.
const DIGITS: usize = 16;

/// One recovery code. No `Debug`, so it cannot end up in a log.
pub struct RecoveryCode(String);

impl RecoveryCode {
    /// A new random code.
    pub fn generate() -> Result<RecoveryCode, getrandom::Error> {
        const RANGE: u64 = 10u64.pow(DIGITS as u32);
        // Draws above the last whole multiple of RANGE are drawn again, so
        // every code is as likely as any other.
        const LIMIT: u64 = u64::MAX - u64::MAX % RANGE;
        loop {
            let mut bytes = [0u8; 8];
            getrandom::getrandom(&mut bytes)?;
            let n = u64::from_le_bytes(bytes);
            if n < LIMIT {
                return Ok(RecoveryCode(format!(
                    "{:0width$}",
                    n % RANGE,
                    width = DIGITS
                )));
            }
        }
    }

    /// `typed` as a recovery code, if it is one: 16 digits, with any spaces
    /// or dashes between them ignored.
    pub fn from_typed(typed: &str) -> Option<RecoveryCode> {
        let digits: String = typed
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect();
        (digits.len() == DIGITS && digits.bytes().all(|b| b.is_ascii_digit()))
            .then_some(RecoveryCode(digits))
    }

    /// The code as shown to write down: four groups of four digits.
    pub fn to_shown(&self) -> String {
        self.0
            .as_bytes()
            .chunks(4)
            .map(|group| std::str::from_utf8(group).expect("digits are ASCII"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// What the ledger keeps of the code.
    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0.as_bytes()).into()
    }
}
