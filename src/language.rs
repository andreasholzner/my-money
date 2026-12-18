//! The app's two languages (US-7): German and Norwegian (bokmål), switched by
//! the owner at any time. Every text the app shows exists in both, and dates
//! and numbers follow the chosen one. Bank texts are shown as the bank wrote
//! them, never translated.

use std::convert::Infallible;

use axum::{extract::FromRequestParts, http::request::Parts};
use time::{Date, OffsetDateTime};

use crate::auth;

/// The cookie that keeps the language chosen on a device: each device keeps
/// its own, and the login screen speaks it too.
pub const COOKIE_NAME: &str = "my_money_language";

/// How long a device remembers the language: ten years, as good as for good.
const COOKIE_MAX_AGE_SECS: u64 = 10 * 365 * 24 * 60 * 60;

/// A language of the app. German until the device switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    German,
    Norwegian,
}

impl Language {
    /// The language's tag in HTML's `lang` and in the cookie.
    pub fn code(self) -> &'static str {
        match self {
            Language::German => "de",
            Language::Norwegian => "nb",
        }
    }

    /// The language with the tag `code`, if it is one of the app's.
    pub fn from_code(code: &str) -> Option<Language> {
        match code {
            "de" => Some(Language::German),
            "nb" => Some(Language::Norwegian),
            _ => None,
        }
    }

    /// The language's name in itself, as the switch offers it.
    pub fn name(self) -> &'static str {
        match self {
            Language::German => "Deutsch",
            Language::Norwegian => "Norsk",
        }
    }

    /// The app's other language: the one to switch to.
    pub fn other(self) -> Language {
        match self {
            Language::German => Language::Norwegian,
            Language::Norwegian => Language::German,
        }
    }

    /// `Set-Cookie` that makes the device remember this language, with the
    /// session cookie's attributes: no script needs to read it.
    pub fn set_cookie(self) -> String {
        format!(
            "{COOKIE_NAME}={}; Max-Age={COOKIE_MAX_AGE_SECS}; Path=/; HttpOnly; Secure; SameSite=Lax",
            self.code()
        )
    }

    /// Every text the app shows, in this language.
    pub fn texts(self) -> &'static Texts {
        match self {
            Language::German => &GERMAN,
            Language::Norwegian => &NORWEGIAN,
        }
    }

    /// A date as the language writes it.
    pub fn format_date(self, date: Date) -> String {
        // The same in both: 17.12.2026.
        format!(
            "{:02}.{:02}.{}",
            date.day(),
            u8::from(date.month()),
            date.year()
        )
    }

    /// A moment in UTC to the minute, as the language writes it:
    /// "17.12.2026 um 14:03 UTC", "17.12.2026 kl. 14:03 UTC".
    pub fn format_date_time_utc(self, moment: OffsetDateTime) -> String {
        let moment = moment.to_offset(time::UtcOffset::UTC);
        let at_time = match self {
            Language::German => "um",
            Language::Norwegian => "kl.",
        };
        format!(
            "{} {at_time} {:02}:{:02} UTC",
            self.format_date(moment.date()),
            moment.hour(),
            moment.minute()
        )
    }

    /// A number given as `units` of `10^-scale`, e.g. an amount in cents
    /// with `scale` 2, as the language writes it.
    pub fn format_decimal(self, units: i64, scale: u32) -> String {
        let (minus, group_separator) = match self {
            Language::German => ("-", '.'),
            Language::Norwegian => ("\u{2212}", '\u{a0}'),
        };
        let digits = units.unsigned_abs().to_string();
        let scale = scale as usize;
        let digits = format!("{digits:0>width$}", width = scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - scale);

        let mut formatted = String::new();
        if units < 0 {
            formatted.push_str(minus);
        }
        for (i, digit) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                formatted.push(group_separator);
            }
            formatted.push(digit);
        }
        if !fraction.is_empty() {
            formatted.push(',');
            formatted.push_str(fraction);
        }
        formatted
    }
}

/// The language a request's device has chosen, German if none or one the
/// app does not know.
impl<S: Send + Sync> FromRequestParts<S> for Language {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Language, Infallible> {
        Ok(auth::cookie_value(&parts.headers, COOKIE_NAME)
            .and_then(Language::from_code)
            .unwrap_or_default())
    }
}

/// Every text the app shows, one set per language. Plain text, written into
/// HTML as it is: none holds `<`, `>` or `&`.
pub struct Texts {
    pub ledger_created: &'static str,
    pub log_out_everywhere: &'static str,
    pub password: &'static str,
    pub code_or_recovery_code: &'static str,
    pub log_in: &'static str,
    pub login_failed: &'static str,
    pub second_factor: &'static str,
    pub scan_the_qr_code: &'static str,
    pub key_to_type_in: &'static str,
    /// The label of the field for the second factor's code.
    pub code_label: &'static str,
    pub confirm: &'static str,
    pub code_wrong: &'static str,
    pub recovery_codes: &'static str,
    pub write_down_the_recovery_codes: &'static str,
    pub go_on: &'static str,
    pub settings: &'static str,
    pub service_key: &'static str,
    pub service_key_explained: &'static str,
    pub no_service_key: &'static str,
    /// Followed by the moment it was made.
    pub service_key_made: &'static str,
    pub make_service_key: &'static str,
    pub copy_the_service_key: &'static str,
}

const GERMAN: Texts = Texts {
    ledger_created: "Haushaltsbuch angelegt am",
    log_out_everywhere: "Auf allen Geräten abmelden",
    password: "Passwort",
    code_or_recovery_code: "Code oder Wiederherstellungscode",
    log_in: "Anmelden",
    login_failed: "Anmeldung fehlgeschlagen.",
    second_factor: "Zweiter Faktor",
    scan_the_qr_code: "Den QR-Code mit der Authenticator-App scannen und den Code bestätigen, den sie zeigt.",
    key_to_type_in: "Schlüssel zum Eintippen",
    code_label: "Code",
    confirm: "Bestätigen",
    code_wrong: "Der Code stimmt nicht.",
    recovery_codes: "Wiederherstellungscodes",
    write_down_the_recovery_codes: "Der zweite Faktor ist eingerichtet. Diese Codes jetzt aufschreiben und getrennt vom Handy aufbewahren: Sie werden nur dieses eine Mal gezeigt. Ist das Handy verloren, ersetzt jeder Code den Code der Authenticator-App für genau eine Anmeldung.",
    go_on: "Weiter",
    settings: "Einstellungen",
    service_key: "Dienstschlüssel",
    service_key_explained: "Mit dem Dienstschlüssel holt das Sicherungsprogramm auf dem Notebook die Sicherung ab, ohne Anmeldung. Er öffnet nichts anderes. Ein neuer Dienstschlüssel beendet den alten.",
    no_service_key: "Kein Dienstschlüssel vorhanden.",
    service_key_made: "Dienstschlüssel erstellt am",
    make_service_key: "Neuen Dienstschlüssel erstellen",
    copy_the_service_key: "Diesen Dienstschlüssel jetzt in die Einstellungen des Sicherungsprogramms kopieren: Er wird nur dieses eine Mal gezeigt.",
};

const NORWEGIAN: Texts = Texts {
    ledger_created: "Husholdningsregnskapet opprettet",
    log_out_everywhere: "Logg ut på alle enheter",
    password: "Passord",
    code_or_recovery_code: "Kode eller gjenopprettingskode",
    log_in: "Logg inn",
    login_failed: "Innloggingen mislyktes.",
    second_factor: "Andre faktor",
    scan_the_qr_code: "Skann QR-koden med autentiseringsappen og bekreft koden den viser.",
    key_to_type_in: "Nøkkel for å skrive inn",
    code_label: "Kode",
    confirm: "Bekreft",
    code_wrong: "Koden stemmer ikke.",
    recovery_codes: "Gjenopprettingskoder",
    write_down_the_recovery_codes: "Den andre faktoren er satt opp. Skriv ned disse kodene nå og oppbevar dem atskilt fra telefonen: De vises bare denne ene gangen. Hvis telefonen er borte, erstatter hver kode koden fra autentiseringsappen for nøyaktig én innlogging.",
    go_on: "Videre",
    settings: "Innstillinger",
    service_key: "Tjenestenøkkel",
    service_key_explained: "Med tjenestenøkkelen henter sikkerhetskopiprogrammet på den bærbare datamaskinen sikkerhetskopien, uten innlogging. Den åpner ingenting annet. En ny tjenestenøkkel avslutter den gamle.",
    no_service_key: "Ingen tjenestenøkkel ennå.",
    service_key_made: "Tjenestenøkkel opprettet",
    make_service_key: "Lag ny tjenestenøkkel",
    copy_the_service_key: "Kopier denne tjenestenøkkelen inn i innstillingene til sikkerhetskopiprogrammet nå: Den vises bare denne ene gangen.",
};

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn both_languages_write_a_date_day_first_with_dots() {
        assert_eq!(
            Language::German.format_date(date!(2026 - 12 - 17)),
            "17.12.2026"
        );
        assert_eq!(
            Language::Norwegian.format_date(date!(2026 - 03 - 05)),
            "05.03.2026"
        );
    }

    #[test]
    fn a_moment_is_written_with_the_languages_word_for_at() {
        let moment = time::macros::datetime!(2026-12-17 14:03:59 UTC);
        assert_eq!(
            Language::German.format_date_time_utc(moment),
            "17.12.2026 um 14:03 UTC"
        );
        assert_eq!(
            Language::Norwegian.format_date_time_utc(moment),
            "17.12.2026 kl. 14:03 UTC"
        );
    }

    #[test]
    fn german_groups_thousands_with_dots_and_writes_a_decimal_comma() {
        let german = Language::German;
        assert_eq!(german.format_decimal(123_456_789, 2), "1.234.567,89");
        assert_eq!(german.format_decimal(-123_456, 2), "-1.234,56");
        assert_eq!(german.format_decimal(5, 2), "0,05");
        assert_eq!(german.format_decimal(999, 0), "999");
        assert_eq!(german.format_decimal(1_000, 0), "1.000");
    }

    #[test]
    fn norwegian_groups_thousands_with_spaces_and_writes_a_minus_sign() {
        // As Norwegian typesets them: a space that does not break between
        // the groups, and the true minus sign.
        let norwegian = Language::Norwegian;
        assert_eq!(
            norwegian.format_decimal(123_456_789, 2),
            "1\u{a0}234\u{a0}567,89"
        );
        assert_eq!(
            norwegian.format_decimal(-123_456, 2),
            "\u{2212}1\u{a0}234,56"
        );
        assert_eq!(norwegian.format_decimal(-5, 2), "\u{2212}0,05");
    }

    #[test]
    fn the_smallest_number_formats_too() {
        assert_eq!(
            Language::German.format_decimal(i64::MIN, 2),
            "-92.233.720.368.547.758,08"
        );
    }
}
