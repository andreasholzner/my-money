//! Minveo's monthly statement, the "Vermögensübersicht" DAB BNP Paribas
//! prints for the depot (US-82, ADR-0013): the bookings of the depot's cash
//! account, the Verrechnungskonto, and what the depot holds at the month's
//! end.
//!
//! Under the head "Transaktion Instrument/Bezeichnung WKN Valuta Soll
//! Haben", repeated on every page, each booking is a row of its kind
//! ("Kauf", "SEPA-Lastschrift"), the security or the other party, the
//! security's WKN, the value day and the amount, in the column for money
//! out ("Soll") or in ("Haben"); the rows below it go on with its text. The
//! bookings of each day are followed by "Kontostand per 17.02.22", the
//! balance after them: that is their booking day, as the statement is in
//! the order of booking days ("nach Buchungsdatum"), while each row prints
//! its value day.
//!
//! Its "Depotübersicht" lists each security with its units, its cost and
//! its price that day, on two rows: the name and the figures, then "WKN/ISIN"
//! or "ISIN/WKN" with the currency, as DAB printed it until 2023, or the
//! currency after the name, as it has since.

use std::sync::LazyLock;

use my_money_types::{Facts, ImportProblem, Money};
use regex::Regex;

use super::layout::{Row, Word};
use super::{Holding, PrintedTransaction, Reading, StatementRead};
use crate::recognition::amount;

/// The importer and its version.
pub const IMPORTER: &str = "minveo-1";

/// Millionths of a unit, as the ledger counts a security's units.
const MILLIONTHS: i64 = 1_000_000;

/// What `rows` say, if they are one of Minveo's statements.
pub fn read(rows: &[Row]) -> Option<Reading> {
    let texts: Vec<String> = rows.iter().map(Row::text).collect();
    let has = |start: &str| texts.iter().any(|t| t.starts_with(start));
    let booked = texts
        .iter()
        .any(|t| t.starts_with("Verrechnungskonto ") && t.contains("nach Buchungsdatum"));
    if !(has("Vermögensstatus") && booked && has("Kontoübersicht vom")) {
        return None;
    }
    Some(Reading {
        importer: IMPORTER,
        result: statement(rows, &texts),
    })
}

/// The columns of the bookings' table, from its head.
#[derive(Clone, Copy)]
struct Columns {
    /// Where the security or the other party starts: the kind is left of it.
    described: f64,
    /// The right edge of the WKN.
    wkn: f64,
    /// The right edges of the money out and of the money in.
    out: f64,
    into: f64,
}

impl Columns {
    fn of(row: &Row) -> Option<Columns> {
        let word = |text: &str| row.words.iter().find(|w| w.text == text);
        Some(Columns {
            described: word("Instrument/Bezeichnung")?.x0,
            wkn: word("WKN")?.x1,
            out: word("Soll")?.x1,
            into: word("Haben")?.x1,
        })
    }

    /// The amount `words` end with in the column of money out or in,
    /// signed by the column.
    fn amount(&self, words: &[Word]) -> Option<i64> {
        let last = words.last()?;
        let value = amount(&last.text).filter(|_| !last.text.starts_with(['-', '+']))?;
        let near = |edge: f64| (last.x1 - edge).abs() < 6.0;
        if near(self.out) {
            Some(-value)
        } else if near(self.into) {
            Some(value)
        } else {
            None
        }
    }
}

/// A day printed as "17.02.22", as `YYYY-MM-DD`.
fn day(text: &str) -> Option<String> {
    static DAY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d\d)\.(\d\d)\.(\d\d)$").expect("a valid pattern"));
    let found = DAY.captures(text)?;
    let iso = format!("20{}-{}-{}", &found[3], &found[2], &found[1]);
    time::Date::parse(
        &iso,
        time::macros::format_description!("[year]-[month]-[day]"),
    )
    .ok()
    .map(|_| iso)
}

/// Whether `text` is a WKN: six letters or digits, at least one a digit.
fn is_wkn(text: &str) -> bool {
    text.len() == 6
        && text
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && text.bytes().any(|b| b.is_ascii_digit())
}

/// A booking being read: its rows so far.
struct Booking {
    kind: Vec<String>,
    lines: Vec<String>,
    wkn: Option<String>,
    value_date: String,
    amount: i64,
}

impl Booking {
    fn into_transaction(self, booking_date: &str) -> PrintedTransaction {
        static IBAN: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^An IBAN: ([A-Z]{2}\d{2}[A-Z0-9]+)(?: BIC: ([A-Z0-9]{8,11}))?")
                .expect("a valid pattern")
        });
        let paid_to = self.lines.iter().find_map(|line| IBAN.captures(line));
        let other_party = match self.wkn {
            // The security, which the WKN names.
            Some(_) => None,
            None => self.lines.first().cloned(),
        };
        PrintedTransaction {
            booking_date: booking_date.to_string(),
            amount: self.amount,
            statement_text: self.lines.join("\n"),
            facts: Facts {
                value_date: Some(self.value_date),
                kind: Some(self.kind.join(" ")),
                other_party,
                iban: paid_to.as_ref().map(|found| found[1].to_string()),
                bic: paid_to
                    .as_ref()
                    .and_then(|found| found.get(2))
                    .map(|bic| bic.as_str().to_string()),
                security: self.wkn,
                ..Facts::default()
            },
        }
    }
}

fn statement(rows: &[Row], texts: &[String]) -> Result<StatementRead, ImportProblem> {
    let holdings = holdings(texts)?;
    let mut columns: Option<Columns> = None;
    let mut page = 0;
    // Past the end of the page's table.
    let mut columns_end = false;
    let (mut opening, mut closing) = (None, None);
    let mut transactions = Vec::new();
    // The bookings since the last balance, waiting for their booking day.
    let mut pending: Vec<Booking> = Vec::new();
    for (row, text) in rows.iter().zip(texts) {
        if row.page != page {
            // Each page heads its table anew.
            page = row.page;
            columns = None;
            columns_end = false;
        }
        if text.starts_with("Transaktion ") && text.contains("Haben") {
            columns = Some(Columns::of(row).ok_or(ImportProblem::Layout)?);
            continue;
        }
        let Some(columns) = columns else { continue };
        if text.starts_with("Geldkonto nach Valutadatum") {
            break;
        }
        if text.starts_with("Kursangaben") {
            // The page's table ends: the bank's address and register follow.
            columns_end = true;
        }
        if columns_end || text.starts_with("Verwendungszweck") || text.contains(" > ") {
            continue;
        }
        let money = columns.amount(&row.words);
        if let Some(rest) = text.strip_prefix("Saldovortrag per ") {
            opening = Some(money.ok_or_else(|| ImportProblem::Line(text.clone()))?);
            let _ = rest;
            continue;
        }
        if let Some(rest) = text.strip_prefix("Kontostand per ") {
            let date = rest
                .split_whitespace()
                .next()
                .and_then(day)
                .ok_or_else(|| ImportProblem::Line(text.clone()))?;
            closing = Some(money.ok_or_else(|| ImportProblem::Line(text.clone()))?);
            transactions.extend(pending.drain(..).map(|b| b.into_transaction(&date)));
            continue;
        }
        let value_date = row
            .words
            .iter()
            .filter(|w| w.x0 > columns.wkn)
            .find_map(|w| day(&w.text));
        match (money, value_date) {
            (Some(amount), Some(value_date)) => {
                let kind = row
                    .words
                    .iter()
                    .filter(|w| w.x1 < columns.described)
                    .map(|w| w.text.clone())
                    .collect();
                let described: Vec<&Word> = row
                    .words
                    .iter()
                    .filter(|w| w.x0 >= columns.described - 1.0 && w.x1 <= columns.wkn + 1.0)
                    .collect();
                let wkn = described
                    .last()
                    .filter(|w| (w.x1 - columns.wkn).abs() < 2.0 && is_wkn(&w.text))
                    .map(|w| w.text.clone());
                let line = described
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                pending.push(Booking {
                    kind,
                    lines: vec![line],
                    wkn,
                    value_date,
                    amount,
                });
            }
            (None, _) => {
                let Some(booking) = pending.last_mut() else {
                    return Err(ImportProblem::Line(text.clone()));
                };
                if row.words.first().is_some_and(|w| w.x1 < columns.described) {
                    // The kind goes on: "Dividende /" "Ausschüttung".
                    booking.kind.push(text.clone());
                } else {
                    booking.lines.push(text.clone());
                }
            }
            (Some(_), None) => return Err(ImportProblem::Line(text.clone())),
        }
    }
    if !pending.is_empty() {
        return Err(ImportProblem::Layout);
    }
    let (Some(opening), Some(closing)) = (opening, closing) else {
        return Err(ImportProblem::Layout);
    };
    let euros = |amount| Money {
        currency: "EUR".into(),
        amount,
    };
    Ok(StatementRead {
        number: None,
        opening: euros(opening),
        closing: euros(closing),
        transactions,
        holdings,
    })
}

/// A number printed with a decimal comma, "1.091,000" or "24,9840", as an
/// exact fraction.
fn decimal(text: &str) -> Option<(i64, i64)> {
    let (whole, fraction) = text.split_once(',')?;
    let whole: String = whole.chars().filter(|c| *c != '.').collect();
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let denominator = 10_i64.checked_pow(fraction.len() as u32)?;
    let numerator =
        whole.parse::<i64>().ok()?.checked_mul(denominator)? + fraction.parse::<i64>().ok()?;
    Some((numerator, denominator))
}

/// What the depot holds at the month's end, as its "Depotübersicht" lists
/// it, checked against the total it prints: a statement read wrong there is
/// not read.
fn holdings(texts: &[String]) -> Result<Vec<Holding>, ImportProblem> {
    static FIGURES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(.+?) ([\d.]+,\d+) ([\d.]+,\d+) ([\d.]+,\d+) (-?[\d.]+,\d\d) ([\d.]+,\d\d)$")
            .expect("a valid pattern")
    });
    static NUMBERS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(?:([A-Z0-9]{6})/([A-Z]{2}[A-Z0-9]{9}\d)|([A-Z]{2}[A-Z0-9]{9}\d)/([A-Z0-9]{6}))",
            r"(?: ([A-Z]{2,3}))?(?: \d\d\.\d\d\.\d{4})? [\d.]+,\d+ [\d.]+,\d+$"
        ))
        .expect("a valid pattern")
    });
    static TOTAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^Depotwerte? gesamt (?:\d+ in EUR -?[\d.]+,\d\d )?([\d.]+,\d\d)$")
            .expect("a valid pattern")
    });
    let mut holdings = Vec::new();
    let mut value = 0;
    let mut total = None;
    for (at, text) in texts.iter().enumerate() {
        if let Some(found) = TOTAL.captures(text) {
            // The overview's last, by the depot, wins over the summary's.
            total = amount(&found[1]);
            continue;
        }
        let Some(figures) = FIGURES.captures(text) else {
            continue;
        };
        let Some(numbers) = texts.get(at + 1).and_then(|next| NUMBERS.captures(next)) else {
            continue;
        };
        let line = |text: &str| ImportProblem::Line(text.to_string());
        let (wkn, isin) = match (numbers.get(1), numbers.get(3)) {
            (Some(wkn), _) => (wkn.as_str(), &numbers[2]),
            (None, Some(isin)) => (&numbers[4], isin.as_str()),
            (None, None) => return Err(line(text)),
        };
        // Until 2023 the currency is on the second row; since, it follows
        // the name, and the second row names where the security is kept.
        let (name, currency) = match numbers.get(5).filter(|c| c.as_str().len() == 3) {
            Some(currency) => (figures[1].to_string(), currency.as_str().to_string()),
            None => {
                let (name, currency) = figures[1].rsplit_once(' ').ok_or_else(|| line(text))?;
                if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
                    return Err(line(text));
                }
                (name.to_string(), currency.to_string())
            }
        };
        let (units, per) = decimal(&figures[2]).ok_or_else(|| line(text))?;
        let (numerator, denominator) = decimal(&figures[4]).ok_or_else(|| line(text))?;
        value += amount(&figures[6]).ok_or_else(|| line(text))?;
        holdings.push(Holding {
            isin: isin.to_string(),
            wkn: wkn.to_string(),
            name,
            units: units * MILLIONTHS / per,
            currency,
            price: (numerator, denominator),
        });
    }
    if total.unwrap_or(0) != value {
        return Err(ImportProblem::Layout);
    }
    Ok(holdings)
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;
    use crate::test_app::sample;

    fn read_in_full(name: &str) -> StatementRead {
        let rows = super::super::layout::rows(&sample(name)).expect("rows");
        let reading = read(&rows).expect("Minveo's");
        assert_eq!(reading.importer, IMPORTER);
        reading.result.expect("read in full")
    }

    fn euros(amount: i64) -> Money {
        Money {
            currency: "EUR".into(),
            amount,
        }
    }

    #[test]
    fn a_statement_is_read_with_its_balances_and_adds_up() {
        let read = read_in_full("minveo");
        assert_eq!(read.opening, euros(1_686_61));
        assert_eq!(read.closing, euros(1_577_06));
        assert_eq!(read.transactions.len(), 12);
        assert_eq!(read.difference(), 0);
    }

    #[test]
    fn each_booking_takes_the_day_of_the_balance_after_it_and_keeps_its_value_day() {
        let read = read_in_full("minveo");
        let deposit = &read.transactions[2];
        assert_eq!(deposit.booking_date, "2021-02-04");
        assert_eq!(deposit.facts.value_date.as_deref(), Some("2021-02-05"));
        assert_eq!(deposit.amount, 250_00);
        assert_eq!(deposit.facts.kind.as_deref(), Some("SEPA-Lastschrift"));
        assert_eq!(deposit.facts.other_party.as_deref(), Some("Max Mustermann"));
        assert_eq!(
            deposit.statement_text,
            "Max Mustermann\nSEPA-Lastschrift\n1001234567006-30583 Einzug Minveo\n\
             SEPA EndToEndId: SEPA-EINZUG\nGläubiger-ID: DE00ZZZ00000000000\nMandatsref.: 10030583"
        );
    }

    #[test]
    fn money_out_and_in_are_told_by_their_column() {
        let read = read_in_full("minveo");
        let amounts: Vec<(&str, i64)> = read
            .transactions
            .iter()
            .map(|t| (t.facts.kind.as_deref().unwrap_or(""), t.amount))
            .collect();
        assert_eq!(
            amounts,
            [
                ("Belastung", -21),
                ("Belastung", -1_11),
                ("SEPA-Lastschrift", 250_00),
                ("Kauf", -500_00),
                ("Kauf", -111_92),
                ("Dividende / Ausschüttung", 3_17),
                ("Steuergutschrift", 9_47),
                ("Verkauf", 400_00),
                ("SEPA-Lastschrift", -58_41),
                ("Gebühr", -56),
                ("Gutschrift", 2),
                ("SEPA-Überweisung", -100_00),
            ]
        );
    }

    #[test]
    fn a_trade_or_a_distribution_names_its_security_by_its_wkn() {
        let read = read_in_full("minveo");
        let securities: Vec<Option<&str>> = read
            .transactions
            .iter()
            .map(|t| t.facts.security.as_deref())
            .collect();
        assert_eq!(
            securities,
            [
                None,
                None,
                None,
                Some("A0AAAA"),
                Some("A0BBBB"),
                Some("A0CCCC"),
                None,
                Some("A0CCCC"),
                None,
                None,
                None,
                None
            ]
        );
        let buy = &read.transactions[3];
        assert_eq!(buy.statement_text, "BEISPIEL MSCI WORLD ETF A0AAAA");
        assert_eq!(buy.facts.other_party, None);
        assert_eq!(buy.booking_date, "2021-02-10");
        assert_eq!(buy.facts.value_date.as_deref(), Some("2021-02-12"));
    }

    #[test]
    fn a_payout_names_the_iban_it_went_to() {
        let read = read_in_full("minveo");
        let payout = read.transactions.last().unwrap();
        assert_eq!(payout.facts.iban.as_deref(), Some("DE00123456780000000000"));
        assert_eq!(payout.facts.bic.as_deref(), Some("TESTDEFFXXX"));
        assert_eq!(payout.facts.other_party.as_deref(), Some("MAX MUSTERMANN"));
    }

    #[test]
    fn the_depot_at_the_months_end_is_read_with_units_prices_and_currencies() {
        let read = read_in_full("minveo");
        let holding =
            |isin: &str, wkn: &str, name: &str, units: i64, price, currency: &str| Holding {
                isin: isin.into(),
                wkn: wkn.into(),
                name: name.into(),
                units,
                currency: currency.into(),
                price,
            };
        assert_eq!(
            read.holdings,
            [
                holding(
                    "IE0000000001",
                    "A0AAAA",
                    "BEISPIEL MSCI WORLD ETF",
                    16_000_000,
                    (321_011, 10_000),
                    "EUR"
                ),
                holding(
                    "LU0000000004",
                    "A0DDDD",
                    "BEISPIEL CHINA FONDS",
                    2_000_000,
                    (1_555_000, 10_000),
                    "USD"
                ),
                holding(
                    "DE000A0BBBB0",
                    "A0BBBB",
                    "BEISPIEL GOLD ZERTIFIKAT",
                    2_000_000,
                    (560_000, 10_000),
                    "EUR"
                ),
            ]
        );
    }
}
