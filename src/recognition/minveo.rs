//! Recognizing Minveo's documents (US-85): the robo-advisor's own, and
//! those of DAB BNP Paribas, the bank that keeps its depot, all under the
//! bank Minveo, as KMyMoney names it. The monthly "Vermögensübersicht" is a
//! statement of the depot's cash account, the Verrechnungskonto, which
//! names the depot beside it (ADR-0013); every other document of the depot
//! is a bank document of the depot, by its number.

use std::sync::LazyLock;

use my_money_types::{DocumentType, Money, Period};
use regex::Regex;

use super::bank_document::{AccountNumber, DATE, iso_date, month_days};
use super::{Bank, Statement, StatementDepot, after, amount, date, iban};

/// DAB's bank code, as the IBAN of the depot's cash account holds it.
const DAB: &str = "70120400";

/// Minveo's monthly statement, the "Vermögensübersicht", headed
/// "Vermögensstatus" on every page: the depot's holdings at the month's
/// end, then the bookings of its cash account over the days of "Kontoübersicht
/// vom 01.02.2021 bis 28.02.2021", starting from "1.686,61Saldovortrag per
/// 31.01.21", the account by "IBAN DE12 7012 0400 …" and "Verrechnungskonto
/// 1234567006 nach Buchungsdatum EUR". Issued on its "Erstellungsdatum:
/// 11.03.2021"; the depot is its "Konto/Depotnummer: 001234567006", printed
/// on its statements even once it holds nothing.
pub(super) fn statement(lines: &[&str]) -> Option<Statement> {
    if !lines.contains(&"Vermögensstatus") {
        return None;
    }
    let iban = iban(after(lines, "IBAN ")?)?;
    if iban.len() != 22 || iban.get(4..12) != Some(DAB) {
        return None;
    }
    let number = after(lines, "Verrechnungskonto")?
        .split_whitespace()
        .next()?
        .to_string();
    let (start, end) = after(lines, "Kontoübersicht vom")?.split_once(" bis ")?;
    let opening = lines
        .iter()
        .find_map(|l| l.split_once("Saldovortrag per"))
        .and_then(|(before, after)| {
            // The PDF reader reads the balance before the words, as DAB
            // writes it first; laid out on the page, it stands after the
            // date.
            let balance = match before.trim() {
                "" => after.split_whitespace().nth(1)?,
                before => before,
            };
            // A debit is marked after it, as DAB prints amounts paid.
            match balance.strip_suffix('-') {
                Some(debit) => amount(debit).map(|debit| -debit),
                None => amount(balance),
            }
        })
        .map(|amount| Money {
            currency: "EUR".into(),
            amount,
        });
    let depot = after(lines, "Konto/Depotnummer:")?.to_string();
    Some(Statement {
        bank: Bank::Minveo,
        number,
        iban,
        period: Period {
            start: Some(date(start)?),
            end: date(end)?,
        },
        opening,
        issued: date(after(lines, "Erstellungsdatum:")?)?,
        account_name: Some("Verrechnungskonto".into()),
        depot: Some(StatementDepot {
            number: depot,
            name: None,
        }),
    })
}

/// What tells Minveo's documents from other banks': Minveo's own name as
/// its letters print it, and DAB's on its notices, reports and terms; DAB's
/// tax papers print neither, only the headings of their layout.
pub(super) const MARKS: &[&str] = &[
    "Minveo AG",
    "BNP Paribas S.A. Niederlassung Deutschland",
    "DAB BNP Paribas",
    "Erträgnisaufstellung - ORIGINAL",
    "Erträgnisaufstellung Summenblatt - ORIGINAL",
    "Hinweise zu privaten Veräußerungsgeschäften nach §23 EStG",
];

/// A form of DAB's, by its print code, "5427 | 11/2021 | DA.03.027_20":
/// one the owner fills in is left to file, unless it comes with a letter of
/// Minveo's asking for it, as the update of the owner's details does.
pub(super) fn is_form(lines: &[&str]) -> bool {
    has_form(lines) && !lines.contains(&"dein Minveo Team")
}

/// Whether a form of DAB's is among `lines`, by its print code.
fn has_form(lines: &[&str]) -> bool {
    static FORM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\d{4}\s*\|\s*\d{2}/\d{4}\s*\|\s*DA\.03\.").expect("a valid pattern")
    });
    lines.iter().any(|l| FORM.is_match(l))
}

/// What a document of Minveo's is about, by the first of its marks found.
pub(super) fn document_type(lines: &[&str]) -> DocumentType {
    use DocumentType::*;
    let headed = |marks: &[&str]| lines.iter().any(|l| marks.iter().any(|m| l.starts_with(m)));
    let anywhere = |marks: &[&str]| lines.iter().any(|l| marks.iter().any(|m| l.contains(m)));
    if headed(&["Aktualisierte AGB"]) {
        ChangeOfTerms
    } else if headed(&["Vorabinformati"])
        || anywhere(&["Deine Minveo Unterlagen"])
        || lines.iter().any(|l| TERMS_PRINTED.is_match(l))
    {
        // As the PDF reader reads "Vorabinformationen", broken by a ligature.
        TermsAndConditions
    } else if headed(&[
        "Steuerbescheinigung",
        "Erträgnisaufstellung",
        "Hinweise zu privaten Veräußerungsgeschäften",
    ]) {
        TaxSummary
    } else if headed(&["Rechnung Minveo-Gebühr", "Gesamtkostenübersicht"])
        || anywhere(&["Verwaltungshonorar"])
    {
        FeeStatement
    } else if headed(&[
        "Jahresdepotauszug",
        "Vermögensstatus zum",
        "Performancebericht",
        "Abgeschlossene Geschäfte",
        // Its year-end reports, the letters with the yearly papers.
        "Ihr Jahresdepotauszug für das Jahr",
        "Ihr Jahresreporting für das Jahr",
        "Ihre Jahressteuerbescheinigung für das Jahr",
    ]) || anywhere(&["Mitteilung zur Wertentwicklung Ihres Depots"])
    {
        DepotReport
    } else if headed(&[
        "Wertpapierabrechnung",
        "Erträgnisgutschrift",
        "Steuerpflichtige Vorabpauschale",
    ]) || lines
        .iter()
        .any(|l| l.starts_with("Depotinhaber") && l.contains("/AVIS"))
    {
        // A fund's notice is told by the code DAB prints after
        // "Depotinhaber", "2.43/AVISKAPMGESH/…".
        TransactionNotice
    } else {
        Letter
    }
}

/// The print code of DAB's terms and price lists, "5581 | 02/2023 |
/// DA.80.004_23", an en space either side of each bar: the month they were
/// printed.
static TERMS_PRINTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\d{4}\s*\|\s*(\d{2})/(\d{4})\s*\|\s*DA\.80\.").expect("a valid pattern")
});

/// The day a document of Minveo's was written: as in Munich, "München,
/// 01.12.2020" or "München, den 12.03.2021"; else its "Erstellung
/// 19.03.2024"; else, for DAB's terms, the first day of the month of their
/// print code; else its "Stand 01.04.2023"; else a date on a line of its
/// own, unless a form is among its pages, where such a date may be the
/// owner's birth date; else the first day of the month of its "Stand Juli
/// 2019".
pub(super) fn written_on(lines: &[&str]) -> Option<String> {
    static DATED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            format!(r"^München, (?:den )?{DATE}$"),
            format!(r"^Erstellung(?:sdatum)?(?:/-zeit)?:? {DATE}(?:\s|$)"),
        ]
        .iter()
        .map(|pattern| Regex::new(pattern).expect("a valid pattern"))
        .collect()
    });
    static STAND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"^Stand:? {DATE}(?:,|\s|$)")).expect("a valid pattern")
    });
    static ALONE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{2}\.\d{2}\.\d{4})$").expect("a valid pattern"));
    static STAND_MONTH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^Stand:? (\p{L}+) (\d{4})$").expect("a valid pattern"));
    let first = |pattern: &Regex| {
        lines
            .iter()
            .find_map(|line| iso_date(&pattern.captures(line)?[1]))
    };
    let first_of_month = |pattern: &Regex, month: usize, year: usize| {
        lines.iter().find_map(|line| {
            let captures = pattern.captures(line)?;
            let (first, _) = month_days(&captures[month], &captures[year])?;
            Some(first.to_string())
        })
    };
    DATED
        .iter()
        .find_map(first)
        .or_else(|| {
            lines.iter().find_map(|line| {
                let captures = TERMS_PRINTED.captures(line)?;
                let (first, _) =
                    super::month_days(captures[2].parse().ok()?, captures[1].parse().ok()?)?;
                Some(first.to_string())
            })
        })
        .or_else(|| first(&STAND))
        .or_else(|| (!has_form(lines)).then(|| first(&ALONE)).flatten())
        .or_else(|| first_of_month(&STAND_MONTH, 1, 2))
}

/// The depot a document of Minveo's is about: "Depot-Nr." with the number
/// after it, on the same line or the next, as DAB's notices print it, or
/// "Konto/Depotnummer: 001234567006", as its reports do. Its others name
/// the customer's or the portfolio's number, and are under the bank.
pub(super) fn account(lines: &[&str]) -> Option<AccountNumber> {
    static LABELLED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:Depot-Nr\.|Konto/Depotnummer:|Konto-/Depotnummer) *(\d{10,12})$")
            .expect("a valid pattern")
    });
    let number = lines.iter().enumerate().find_map(|(at, line)| {
        if let Some(captures) = LABELLED.captures(line) {
            return Some(captures[1].to_string());
        }
        let next = lines.get(at + 1).filter(|_| *line == "Depot-Nr.")?;
        (next.len() >= 10 && next.bytes().all(|b| b.is_ascii_digit())).then(|| next.to_string())
    })?;
    Some(AccountNumber {
        number,
        iban: None,
        depot: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DAB's print code as the PDF reader reads it, an en space either
    /// side of each bar.
    const FORM_CODE: &str =
        "5427\u{2002}|\u{2002}11/2021\u{2002}|\u{2002}DA.03.025_20\u{2002}|\u{2002} 100151";

    #[test]
    fn a_form_is_told_by_its_print_code_however_it_is_spaced() {
        assert!(is_form(&["Konto-/Depotschließung", FORM_CODE]));
        assert!(!is_form(&[
            "Aktualisierung deiner Angaben.",
            "dein Minveo Team",
            FORM_CODE
        ]));
    }

    #[test]
    fn dabs_price_list_is_terms_of_the_month_of_its_print_code() {
        let lines = [
            "Preis- und",
            "5581\u{2002}|\u{2002}02/2023\u{2002}|\u{2002}DA.80.004_23\u{2002}|\u{2002}100829",
        ];
        assert_eq!(document_type(&lines), DocumentType::TermsAndConditions);
        assert_eq!(written_on(&lines).as_deref(), Some("2023-02-01"));
    }

    #[test]
    fn a_letter_with_a_form_is_not_dated_by_a_date_on_the_form() {
        // The owner's birth date, on a line of its own on the form.
        let lines = [
            "Aktualisierung deiner Angaben.",
            "dein Minveo Team",
            FORM_CODE,
            "08.12.1970",
        ];
        assert_eq!(written_on(&lines), None);
    }
}
