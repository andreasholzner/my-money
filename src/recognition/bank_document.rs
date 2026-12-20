//! Recognizing a bank document (US-21): any other document of DNB, N26 or
//! DKB than a statement, by its bank, the account it names if any, its date
//! and its type. What it says is not read, only what files it.

use std::sync::LazyLock;

use my_money_types::DocumentType;
use regex::Regex;

use super::Bank;

/// A bank document, as recognized.
#[derive(Debug, Clone, PartialEq)]
pub struct BankDocument {
    pub bank: Bank,
    /// The account it is about, if it names one, and only one.
    pub account: Option<AccountNumber>,
    /// `YYYY-MM-DD`: when it was written, or for a tax summary the last day
    /// of the year it covers.
    pub date: String,
    pub document_type: DocumentType,
}

/// An account's number as a document prints it.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountNumber {
    pub number: String,
    /// Without spaces, where the number is an IBAN.
    pub iban: Option<String>,
}

/// The bank document `lines` are, if they are one of the banks the app
/// knows: of one bank only, no statement, of a date the app can read.
pub fn recognize(lines: &[&str]) -> Option<BankDocument> {
    let bank = bank(lines)?;
    if looks_like_a_statement(lines) {
        return None;
    }
    let document_type = document_type(lines);
    let date = match document_type {
        DocumentType::TaxSummary => year_end(lines).or_else(|| written_on(bank, lines)),
        DocumentType::DepotReport => written_on(bank, lines).or_else(|| depot_date(lines)),
        _ => written_on(bank, lines),
    }?;
    Some(BankDocument {
        bank,
        account: account(bank, lines),
        date,
        document_type,
    })
}

/// The bank that wrote the document, if exactly one of those the app knows
/// is named in it as a sender would be.
fn bank(lines: &[&str]) -> Option<Bank> {
    let has = |marks: &[&str]| lines.iter().any(|l| marks.iter().any(|m| l.contains(m)));
    let banks: Vec<Bank> = [
        (
            Bank::Dnb,
            &["DNB Bank ASA", "dnb.no", "DNB Asset Management"][..],
        ),
        (Bank::N26, &["N26 Bank"][..]),
        (Bank::Dkb, &["Deutsche Kreditbank", "DKB AG", "dkb.de"][..]),
    ]
    .into_iter()
    .filter(|(_, marks)| has(marks))
    .map(|(bank, _)| bank)
    .collect();
    match banks[..] {
        [bank] => Some(bank),
        _ => None,
    }
}

/// Whether the document is a statement the app did not read, such as a
/// credit card's (US-79): never filed as a bank document.
fn looks_like_a_statement(lines: &[&str]) -> bool {
    lines.iter().any(|l| {
        l.starts_with("Kontoutskrift for")
            || l.starts_with("Kontoauszug Nr.")
            || l.starts_with("Kontoauszug Nummer")
            || l.starts_with("Saldo letzte Abrechnung")
            || l.starts_with("Ihre Abrechnung vom")
            || (l.starts_with("Kontostand am") && l.contains("Auszug Nr."))
    })
}

/// What the document is about, by the first of its marks found: a line
/// that starts with one, for the marks a document's heading has, else
/// anywhere in it.
fn document_type(lines: &[&str]) -> DocumentType {
    use DocumentType::*;
    let headed = |marks: &[&str]| lines.iter().any(|l| marks.iter().any(|m| l.starts_with(m)));
    let anywhere = |marks: &[&str]| lines.iter().any(|l| marks.iter().any(|m| l.contains(m)));
    if headed(&[
        "Årsoppgave",
        "ÅRSOPPGAVE",
        "BEHOLDNINGSOPPGAVE",
        "Års- og realisasjonsoppgave",
        "Steuerbescheinigung",
        "Erläuterungen zur Steuerbescheinigung",
    ]) {
        TaxSummary
    } else if headed(&[
        "Entgeltaufstellung",
        "Statement of Fees",
        "Oversikt over totale kostnader",
        "Plattformhonorar - returprovisjon",
        "Forklaring av begreper i gebyroppgaven",
    ]) {
        FeeStatement
    } else if headed(&[
        "Halvårsoppgave",
        "Fondsoversikt pr.",
        "ENDRINGSMELDING NR.",
        "Beholdningsoversikt",
        "Kjære fondskunde",
        "Vedlagt følger halvårsrapport",
    ]) && !headed(&["Transaksjonskvittering"])
    {
        DepotReport
    } else if headed(&[
        "M E L D I N G",
        "MELDING OM KREDITERING",
        "MELDING OM UTBETALING",
        "KREDITOPPGAVE",
        "Transaksjonskvittering",
        "Bekreftelse på utbetaling av utbytte",
        "Belastning av plattformhonorar",
    ]) {
        TransactionNotice
    } else if anywhere(&[
        "Vi endrer renten",
        "Ny rente på lånet ditt",
        "die Sollzinssätze anpassen",
    ]) {
        InterestChange
    } else if headed(&[
        "Änderungsangebot",
        "Änderungen im DKB-Cash-Vertrag",
        "NY FINANSAVTALELOV",
    ]) || anywhere(&["ny og enklere prismodell", "Endring – "])
    {
        ChangeOfTerms
    } else if headed(&[
        "Allgemeine Geschäftsbedingungen",
        "Preisliste",
        "PRISLISTE",
        "Informationsbogen für",
        "Grundlegende vorvertragliche Informationen",
        "Unterrichtung von Verbrauchern",
        "AVTALEVILKÅR",
        "Kundeavtale",
    ]) {
        TermsAndConditions
    } else {
        Letter
    }
}

/// Each month's Norwegian and German name, in lower case.
const MONTHS: [[&str; 2]; 12] = [
    ["januar", "januar"],
    ["februar", "februar"],
    ["mars", "märz"],
    ["april", "april"],
    ["mai", "mai"],
    ["juni", "juni"],
    ["juli", "juli"],
    ["august", "august"],
    ["september", "september"],
    ["oktober", "oktober"],
    ["november", "november"],
    ["desember", "dezember"],
];

/// A date as bank documents print it, `07.06.2023`, `2025-05-22` or `14. desember
/// 2022` (Norwegian or German), as `YYYY-MM-DD`.
const DATE: &str = r"(\d{1,2}\.\d{2}\.\d{4}|\d{4}-\d{2}-\d{2}|\d{1,2}\. ?\p{L}+ \d{4})";

/// The day the document was written, as its heading dates it: "Dato:
/// 31.05.2024", "Datum 22.04.2023", "(Version 1.3, Datum: 25.05.2022)",
/// "(Version 1.4, gültig ab 13.01.2022)"; and DNB's "Oslo, 14. desember
/// 2022", or a line that is a date and nothing else. The first such date, as
/// a document has it at its top. DKB's documents have none: the dates on
/// lines of their own there are when a change takes effect.
fn written_on(bank: Bank, lines: &[&str]) -> Option<String> {
    static LABELLED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        patterns(&[
            &format!(r"(?:^|\(|, )(?:Dato|Datum|Date):? {DATE}(?:\)|\s|$)"),
            &format!(r"\(Version [\d.]+, gültig ab {DATE}\)"),
            // A notice of a payment received: "Mottatt dato : 09.11.2022",
            // and from 2025 on "Oppgj.dato :      20251203".
            &format!(r"^Mottatt dato\s*:\s*{DATE}$"),
            r"^Oppgj\.dato\s*:\s*(\d{8})$",
        ])
    });
    static DNB: LazyLock<Vec<Regex>> =
        LazyLock::new(|| patterns(&[&format!(r"^{DATE}$"), &format!(r"^Oslo, {DATE}(?:\s|$)")]));
    let dated: &[Regex] = &LABELLED;
    let found = lines.iter().find_map(|line| {
        let mut patterns = dated.iter().chain(match bank {
            Bank::Dnb => DNB.iter(),
            Bank::N26 | Bank::Dkb => [].iter(),
        });
        patterns
            .find_map(|pattern| pattern.captures(line))
            .and_then(|captures| iso_date(&captures[1]))
    });
    found.or_else(|| vps_date(lines))
}

/// The day a depot report shows the holdings of, if it gives none it was
/// written on: "per 30. juni 2023", or the last of the month for
/// "Beholdningsoversikt april 2024."
fn depot_date(lines: &[&str]) -> Option<String> {
    static PER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"\bper {DATE}")).expect("a valid pattern"));
    static MONTH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^Beholdningsoversikt (\p{L}+) (\d{4})\.?$").expect("a valid pattern")
    });
    lines.iter().find_map(|line| {
        if let Some(captures) = PER.captures(line) {
            return iso_date(&captures[1]);
        }
        let captures = MONTH.captures(line)?;
        let month = time::Month::try_from(month_number(&captures[1])?).ok()?;
        let year: i32 = captures[2].parse().ok()?;
        let last = time::Date::from_calendar_date(year, month, month.length(year)).ok()?;
        Some(last.to_string())
    })
}

/// `patterns`, compiled.
fn patterns(patterns: &[&str]) -> Vec<Regex> {
    patterns
        .iter()
        .map(|pattern| Regex::new(pattern).expect("a valid pattern"))
        .collect()
}

/// The date of a notice of the securities register, VPS, that DNB sends:
/// its labels first ("ENDRINGSMELDING NR.", "Verdipapirkonto:", "Dato:"),
/// then their values in turn: "1-2022", "01260 3958757", "07.11.2022".
fn vps_date(lines: &[&str]) -> Option<String> {
    static NUMBERED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d+-\d{4}$").expect("a valid pattern"));
    let at = lines.iter().position(|l| NUMBERED.is_match(l))?;
    iso_date(lines.get(at + 2)?)
}

/// The last day of the year a tax summary covers: "Årsoppgave for 2022",
/// "ÅRSOPPGAVE 2023", "Års- og realisasjonsoppgave pr. 31.12.2024",
/// "für das Kalenderjahr 2016".
fn year_end(lines: &[&str]) -> Option<String> {
    static YEAR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(?:Årsoppgave(?: for| verdipapirer)?|ÅRSOPPGAVE|BEHOLDNINGSOPPGAVE) (\d{4})\b|^Års- og realisasjonsoppgave pr\. \d{2}\.\d{2}\.(\d{4})|Kalenderjahr (\d{4})\b",
        )
        .expect("a valid pattern")
    });
    lines.iter().find_map(|line| {
        let captures = YEAR.captures(line)?;
        let year = captures.iter().skip(1).flatten().next()?.as_str();
        Some(format!("{year}-12-31"))
    })
}

/// `text` as `YYYY-MM-DD`, if it is a date in one of the ways bank documents
/// print it.
fn iso_date(text: &str) -> Option<String> {
    static NUMBERS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(?:(\d{1,2})\.(\d{2})\.(\d{4})|(\d{4})-(\d{2})-(\d{2})|(\d{4})(\d{2})(\d{2}))$",
        )
        .expect("a valid pattern")
    });
    static NAMED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{1,2})\. ?(\p{L}+) (\d{4})$").expect("a valid pattern"));
    let text = text.trim();
    let (year, month, day): (i32, u8, u8) = if let Some(c) = NUMBERS.captures(text) {
        let part = |i: usize| c.get(i).map(|m| m.as_str());
        let (day, month, year) = match (part(1), part(4), part(7)) {
            (Some(day), _, _) => (day, part(2)?, part(3)?),
            (_, Some(year), _) => (part(6)?, part(5)?, year),
            (_, _, year) => (part(9)?, part(8)?, year?),
        };
        (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)
    } else {
        let c = NAMED.captures(text)?;
        (c[3].parse().ok()?, month_number(&c[2])?, c[1].parse().ok()?)
    };
    let date =
        time::Date::from_calendar_date(year, time::Month::try_from(month).ok()?, day).ok()?;
    Some(date.to_string())
}

/// A month's number by its Norwegian or German name, in any case.
fn month_number(name: &str) -> Option<u8> {
    let name = name.trim().to_lowercase();
    MONTHS
        .iter()
        .position(|names| names.contains(&name.as_str()))
        .map(|index| index as u8 + 1)
}

/// The account the document is about: the only one it names, as its bank
/// prints account numbers. None if it names none, or several, as a tax
/// summary of all accounts does.
fn account(bank: Bank, lines: &[&str]) -> Option<AccountNumber> {
    static DNB: LazyLock<Regex> = LazyLock::new(|| {
        // "1227.08.00643", or "konto : 12265604461" in a notice of a payment
        // received, whose payer's "Fra konto" is not the owner's.
        Regex::new(r"\b(\d{4}\.\d{2}\.\d{5})\b|^(?:Til )?konto\s*:\s*(\d{11})\b")
            .expect("a valid pattern")
    });
    static IBAN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(DE\d{20})\b").expect("a valid pattern"));
    // A notice of a payment names the owner's account first of all as
    // theirs: "har vi overført til deres konto: 1227.08.00643".
    static OWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)deres konto\s*:\s*(\d{4}\.\d{2}\.\d{5})\b").expect("a valid pattern")
    });
    if bank == Bank::Dnb
        && let Some(own) = lines.iter().find_map(|line| OWN.captures(line))
    {
        return Some(AccountNumber {
            number: own[1].to_string(),
            iban: None,
        });
    }
    let mut numbers: Vec<AccountNumber> = Vec::new();
    let zero = |n: &AccountNumber| n.number.bytes().all(|b| b == b'0' || b == b'.');
    for line in lines {
        let found: Vec<AccountNumber> = match bank {
            Bank::Dnb => DNB
                .captures_iter(line)
                .filter_map(|c| c.iter().skip(1).flatten().next())
                .map(|m| AccountNumber {
                    number: m.as_str().to_string(),
                    iban: None,
                })
                .collect(),
            Bank::N26 | Bank::Dkb => IBAN
                .captures_iter(line)
                .map(|c| AccountNumber {
                    number: c[1].to_string(),
                    iban: Some(c[1].to_string()),
                })
                .collect(),
        };
        for number in found.into_iter().filter(|n| !zero(n)) {
            let digits = |n: &AccountNumber| n.number.replace('.', "");
            if !numbers.iter().any(|known| digits(known) == digits(&number)) {
                numbers.push(number);
            }
        }
    }
    match <[_; 1]>::try_from(numbers) {
        Ok([only]) => Some(only),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_as_bank_documents_print_them() {
        assert_eq!(iso_date("14. desember 2022").as_deref(), Some("2022-12-14"));
        assert_eq!(iso_date("1. März 2025").as_deref(), Some("2025-03-01"));
        assert_eq!(iso_date("24.februar 2025").as_deref(), Some("2025-02-24"));
        assert_eq!(iso_date("07.06.2023").as_deref(), Some("2023-06-07"));
        assert_eq!(iso_date("2025-05-22").as_deref(), Some("2025-05-22"));
        assert_eq!(iso_date("20251203").as_deref(), Some("2025-12-03"));
        assert_eq!(iso_date("31.02.2025"), None);
        assert_eq!(iso_date("12. Brumaire 2025"), None);
    }

    #[test]
    fn a_document_naming_several_accounts_is_about_none_of_them() {
        let lines = [
            "1226.56.04461 Pluss brukskonto 1.000,00",
            "1227.08.00643 Sparekonto 2.000,00",
        ];
        assert_eq!(account(Bank::Dnb, &lines), None);
        assert_eq!(
            account(Bank::Dnb, &lines[..1]),
            Some(AccountNumber {
                number: "1226.56.04461".into(),
                iban: None
            })
        );
    }

    #[test]
    fn a_payers_account_is_not_the_owners() {
        let lines = [
            "Til konto  :      12265604461",
            "Fra konto  :      46125910467",
        ];
        assert_eq!(
            account(Bank::Dnb, &lines).map(|a| a.number),
            Some("12265604461".into())
        );
    }
}
