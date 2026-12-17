//! TOTP (RFC 6238) as authenticator apps make it by default: HMAC-SHA1, six
//! digits, a new code every 30 seconds (US-3).

use data_encoding::BASE32_NOPAD;

/// The shared secret between the app and the authenticator app. No `Debug`,
/// so it cannot end up in a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Vec<u8>);

impl Secret {
    /// A new random secret of 160 bits, the length RFC 4226 recommends.
    pub fn generate() -> Result<Secret, getrandom::Error> {
        let mut bytes = vec![0u8; 20];
        getrandom::getrandom(&mut bytes)?;
        Ok(Secret(bytes))
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Secret {
        Secret(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The secret as typed into an authenticator app: base32, without
    /// padding, as the `otpauth` URL carries it.
    pub fn to_base32(&self) -> String {
        BASE32_NOPAD.encode(&self.0)
    }

    pub fn from_base32(text: &str) -> Option<Secret> {
        let text: String = text.split_whitespace().collect::<String>().to_uppercase();
        BASE32_NOPAD.decode(text.as_bytes()).ok().map(Secret)
    }

    /// What the QR code holds: the `otpauth` URL authenticator apps read
    /// (Google's Key Uri Format), with the defaults of RFC 6238 left implied.
    pub fn otpauth_url(&self) -> String {
        format!(
            "otpauth://totp/my-money?secret={}&issuer=my-money",
            self.to_base32()
        )
    }

    /// The QR code of [`Secret::otpauth_url`], as an `<svg>` element to put
    /// into a page.
    pub fn qr_svg(&self) -> String {
        let svg = qrcode::QrCode::new(self.otpauth_url().as_bytes())
            .expect("an otpauth URL fits into a QR code")
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(200, 200)
            .build();
        // Without the XML declaration in front, which has no place in HTML.
        match svg.find("<svg") {
            Some(start) => svg[start..].to_string(),
            None => svg,
        }
    }
}

/// Now, in seconds since the epoch, as [`code_at`] and [`matching_step`] take
/// it.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is past 1970")
        .as_secs()
}

/// The code for `secret` at `unix_time` (seconds since the epoch).
pub fn code_at(secret: &Secret, unix_time: u64) -> String {
    code_for_step(secret, unix_time / STEP_SECS)
}

/// The time step `typed` is the code of, if it is the code for `unix_time`
/// or the step just before or after: a phone's clock may be a little off, and
/// a code typed in its last seconds arrives in the next step. Spaces are
/// ignored, as apps show codes as `123 456`.
pub fn matching_step(secret: &Secret, typed: &str, unix_time: u64) -> Option<u64> {
    use subtle::ConstantTimeEq;
    let typed: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    if typed.len() != 6 || !typed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let now = unix_time / STEP_SECS;
    [now.saturating_sub(1), now, now + 1]
        .into_iter()
        .find(|&step| {
            bool::from(
                code_for_step(secret, step)
                    .as_bytes()
                    .ct_eq(typed.as_bytes()),
            )
        })
}

/// How long one code lasts.
const STEP_SECS: u64 = 30;

/// HOTP (RFC 4226) for the counter `step`: dynamic truncation of the
/// HMAC-SHA1, to six digits.
fn code_for_step(secret: &Secret, step: u64) -> String {
    use hmac::{Hmac, Mac};
    let mut mac =
        Hmac::<sha1::Sha1>::new_from_slice(&secret.0).expect("HMAC takes a key of any length");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = usize::from(hash[19] & 0x0f);
    let truncated = u32::from_be_bytes(hash[offset..offset + 4].try_into().unwrap()) & 0x7fff_ffff;
    format!("{:06}", truncated % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The secret of RFC 6238's SHA-1 test vectors.
    fn rfc_secret() -> Secret {
        Secret::from_bytes(b"12345678901234567890".to_vec())
    }

    #[test]
    fn codes_match_the_rfc_6238_test_vectors() {
        // RFC 6238, appendix B, SHA-1: the last six of its eight digits.
        let cases = [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ];
        for (time, code) in cases {
            assert_eq!(code_at(&rfc_secret(), time), code, "at {time}");
        }
    }

    #[test]
    fn a_code_is_accepted_one_step_either_side() {
        // 1_111_111_111 is in step 37_037_037, which runs from 1_111_111_110.
        let now = 1_111_111_111;
        let this = code_at(&rfc_secret(), now);
        let before = code_at(&rfc_secret(), now - 30);
        let after = code_at(&rfc_secret(), now + 30);

        assert_eq!(matching_step(&rfc_secret(), &this, now), Some(37_037_037));
        assert_eq!(matching_step(&rfc_secret(), &before, now), Some(37_037_036));
        assert_eq!(matching_step(&rfc_secret(), &after, now), Some(37_037_038));
    }

    #[test]
    fn a_code_further_off_is_refused() {
        let now = 1_111_111_111;
        let stale = code_at(&rfc_secret(), now - 60);
        let early = code_at(&rfc_secret(), now + 60);

        assert_eq!(matching_step(&rfc_secret(), &stale, now), None);
        assert_eq!(matching_step(&rfc_secret(), &early, now), None);
    }

    #[test]
    fn a_code_may_be_typed_with_spaces() {
        assert_eq!(
            matching_step(&rfc_secret(), " 050 471 ", 1_111_111_111),
            Some(37_037_037)
        );
    }

    #[test]
    fn anything_but_six_digits_is_refused() {
        // "50471" would be the right code without its leading zero.
        for typed in ["", "50471", "0050471", "05047a", "-50471"] {
            assert_eq!(
                matching_step(&rfc_secret(), typed, 1_111_111_111),
                None,
                "{typed:?}"
            );
        }
    }
}
