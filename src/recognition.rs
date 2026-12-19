//! Recognizing an uploaded PDF (US-18): which bank's statement it is, of
//! which account and for which period, read from the text the PDF holds.
//! Statements of DNB, N26 and DKB (both its layouts) for now; anything else
//! is not recognized.

/// A bank whose statements the app recognizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bank {
    Dnb,
    N26,
    Dkb,
}

/// A statement, as recognized.
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub bank: Bank,
    /// The account's number as the statement prints it, or its IBAN where it
    /// prints no other (N26).
    pub number: String,
    /// The account's IBAN, without spaces.
    pub iban: String,
    pub period: Period,
}

use my_money_types::Period;

impl Bank {
    /// The bank's name, as the app shows it.
    pub fn name(self) -> &'static str {
        match self {
            Bank::Dnb => "DNB",
            Bank::N26 => "N26",
            Bank::Dkb => "DKB",
        }
    }
}

/// The statement `pdf` is, if the app recognizes it. Anything that is not a
/// PDF, or one it cannot read, is not recognized either.
pub fn recognize(pdf: &[u8]) -> Option<Statement> {
    let text = text_of(pdf)?;
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    dnb(&lines).or_else(|| n26(&lines)).or_else(|| dkb(&lines))
}

/// The text `pdf` holds, if it can be read. The reader panics on some broken
/// PDFs: that is a PDF it cannot read, not a reason to stop the server.
fn text_of(pdf: &[u8]) -> Option<String> {
    std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(pdf))
        .ok()?
        .ok()
}

/// DNB's statement: "Kontoutskrift for 1226.56.04461 Pluss brukskonto", the
/// IBAN on a line of its own, and its period from the day after the previous
/// statement's ("Saldo forrige utskrift 30.12.2022") up to the new balance's
/// ("Ny saldo per 31.01.2023"). A first statement has "Ny konto" instead of
/// a previous one.
fn dnb(lines: &[&str]) -> Option<Statement> {
    if !lines.iter().any(|l| l.contains("DNBANOKKXXX")) {
        return None;
    }
    let number = after(lines, "Kontoutskrift for")?
        .split_whitespace()
        .next()?
        .to_string();
    let iban = iban(after(lines, "Internasjonalt kontonummer (IBAN)")?)?;
    let end = date(first_word(after(lines, "Ny saldo per")?)?)?;
    let start = match after(lines, "Saldo forrige utskrift") {
        Some(previous) => Some(day_after(first_word(previous)?)?),
        None if lines.iter().any(|l| l.starts_with("Ny konto")) => None,
        None => return None,
    };
    Some(Statement {
        bank: Bank::Dnb,
        number,
        iban,
        period: Period { start, end },
    })
}

/// N26's statement: "Kontoauszug Nr. 01/2023" with its period on the next
/// line, "01.01.2023 bis 31.01.2023"; the account's IBAN is the first on the
/// page, under the owner's address, with N26's BIC.
fn n26(lines: &[&str]) -> Option<Statement> {
    let at = lines
        .iter()
        .position(|l| l.starts_with("Kontoauszug Nr."))?;
    let (start, end) = lines.get(at + 1)?.split_once(" bis ")?;
    let owner = lines.iter().find(|l| l.starts_with("IBAN:"))?;
    let (iban_text, bic) = owner.trim_start_matches("IBAN:").split_once('•')?;
    if !bic.contains("NTSBDEB1") {
        return None;
    }
    let iban = iban(iban_text)?;
    Some(Statement {
        bank: Bank::N26,
        number: iban.clone(),
        iban,
        period: Period {
            start: Some(date(start)?),
            end: date(end)?,
        },
    })
}

/// DKB's statement, in either layout. Until 2023: "Kontoauszug Nummer 005 /
/// 2009 vom 06.05.2009 bis 05.06.2009" and "Kontonummer 1003088091 / IBAN DE81
/// …". From October 2023: "Girokonto 1003088091, DE81 …, DKB-Cash", the
/// opening balance "Kontostand am 04.07.2023, Auszug Nr. 5" and the closing
/// one "Kontostand am 04.10.2023 um 18:05 Uhr"; the period starts the day
/// after the opening balance's, as it ends on the closing balance's.
fn dkb(lines: &[&str]) -> Option<Statement> {
    if !lines.iter().any(|l| l.starts_with("Deutsche Kreditbank")) {
        return None;
    }
    if let Some(heading) = after(lines, "Kontoauszug Nummer") {
        let (_, period) = heading.split_once(" vom ")?;
        let (start, end) = period.split_once(" bis ")?;
        let (number, iban_text) = after(lines, "Kontonummer")?.split_once("/ IBAN")?;
        return Some(Statement {
            bank: Bank::Dkb,
            number: number.trim().to_string(),
            iban: iban(iban_text)?,
            period: Period {
                start: Some(date(start)?),
                end: date(first_word(end)?)?,
            },
        });
    }
    let mut account = after(lines, "Girokonto")?.split(',');
    let number = account.next()?.trim().to_string();
    let iban = iban(account.next()?)?;
    let opening = lines.iter().find_map(|l| {
        l.strip_prefix("Kontostand am")
            .filter(|r| r.contains("Auszug Nr."))
    })?;
    let closing = lines.iter().find_map(|l| {
        l.strip_prefix("Kontostand am")
            .filter(|r| r.contains(" um "))
    })?;
    Some(Statement {
        bank: Bank::Dkb,
        number,
        iban,
        period: Period {
            start: Some(day_after(first_word(opening)?.trim_end_matches(','))?),
            end: date(first_word(closing)?)?,
        },
    })
}

/// The rest of the first line that starts with `label`.
fn after<'a>(lines: &[&'a str], label: &str) -> Option<&'a str> {
    lines
        .iter()
        .find_map(|l| l.strip_prefix(label))
        .map(str::trim)
}

/// The first word of `text`, such as a date before what follows it.
fn first_word(text: &str) -> Option<&str> {
    text.split_whitespace().next()
}

/// An IBAN as printed, in groups or not, without its spaces; `None` if it
/// is not shaped like one.
fn iban(text: &str) -> Option<String> {
    let iban: String = text.split_whitespace().collect();
    let shaped = iban.len() >= 15
        && iban.len() <= 34
        && iban[..2].bytes().all(|b| b.is_ascii_uppercase())
        && iban[2..].bytes().all(|b| b.is_ascii_alphanumeric());
    shaped.then_some(iban)
}

const PRINTED: &[time::format_description::FormatItem<'static>] =
    time::macros::format_description!("[day].[month].[year]");
const ISO: &[time::format_description::FormatItem<'static>] =
    time::macros::format_description!("[year]-[month]-[day]");

/// A date printed as `DD.MM.YYYY`, as `YYYY-MM-DD`.
fn date(text: &str) -> Option<String> {
    time::Date::parse(text.trim(), PRINTED)
        .ok()?
        .format(ISO)
        .ok()
}

/// The day after a date printed as `DD.MM.YYYY`, as `YYYY-MM-DD`.
fn day_after(text: &str) -> Option<String> {
    time::Date::parse(text.trim(), PRINTED)
        .ok()?
        .next_day()?
        .format(ISO)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> Vec<u8> {
        let path = format!(
            "{}/testdata/statements/{name}.pdf",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    fn period(start: &str, end: &str) -> Period {
        Period {
            start: Some(start.into()),
            end: end.into(),
        }
    }

    #[test]
    fn a_dnb_current_account_statement_is_recognized() {
        assert_eq!(
            recognize(&sample("dnb-current")),
            Some(Statement {
                bank: Bank::Dnb,
                number: "1234.56.78903".into(),
                iban: "NO1212345678903".into(),
                period: period("2025-01-01", "2025-01-31"),
            })
        );
    }

    #[test]
    fn a_dnb_savings_account_statement_is_recognized() {
        assert_eq!(
            recognize(&sample("dnb-savings")),
            Some(Statement {
                bank: Bank::Dnb,
                number: "1234.60.11112".into(),
                iban: "NO3412346011112".into(),
                period: period("2025-01-01", "2025-12-31"),
            })
        );
    }

    #[test]
    fn a_dnb_statement_labelled_only_sparekonto_is_recognized() {
        assert_eq!(
            recognize(&sample("dnb-sparekonto")),
            Some(Statement {
                bank: Bank::Dnb,
                number: "1234.60.33334".into(),
                iban: "NO7812346033334".into(),
                period: period("2025-01-01", "2025-12-31"),
            })
        );
    }

    #[test]
    fn a_first_statement_names_no_previous_balance_and_so_no_start() {
        assert_eq!(
            recognize(&sample("dnb-first")),
            Some(Statement {
                bank: Bank::Dnb,
                number: "1234.70.22223".into(),
                iban: "NO5612347022223".into(),
                period: Period {
                    start: None,
                    end: "2025-12-01".into(),
                },
            })
        );
    }

    #[test]
    fn an_n26_statement_is_of_the_owners_iban_not_of_another_n26_account_on_it() {
        assert_eq!(
            recognize(&sample("n26")),
            Some(Statement {
                bank: Bank::N26,
                number: "DE11100110012600000001".into(),
                iban: "DE11100110012600000001".into(),
                period: period("2025-01-01", "2025-01-31"),
            })
        );
    }

    #[test]
    fn a_dkb_statement_in_the_layout_until_2023_is_recognized() {
        assert_eq!(
            recognize(&sample("dkb-old")),
            Some(Statement {
                bank: Bank::Dkb,
                number: "1012345678".into(),
                iban: "DE22120300001012345678".into(),
                period: period("2022-12-31", "2023-01-24"),
            })
        );
    }

    #[test]
    fn a_dkb_statement_in_the_layout_from_october_2023_is_recognized() {
        assert_eq!(
            recognize(&sample("dkb-new")),
            Some(Statement {
                bank: Bank::Dkb,
                number: "1012345678".into(),
                iban: "DE22120300001012345678".into(),
                period: period("2023-07-05", "2023-10-04"),
            })
        );
    }

    #[test]
    fn anything_else_is_not_recognized() {
        assert_eq!(recognize(b"not a PDF at all"), None);
        assert_eq!(recognize(b"%PDF-1.4 cut short"), None);
        // A PDF, but no statement: the generator's own description.
        let letter = std::fs::read(format!(
            "{}/testdata/documents/letter.pdf",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert_eq!(recognize(&letter), None);
    }
}
