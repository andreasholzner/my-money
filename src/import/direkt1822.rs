//! 1822direkt's statements of the Tagesgeld account (US-63), read for the
//! check against KMyMoney only: the app files them (US-88) but does not
//! import them.
//!
//! Both layouts print one table under a head that ends with "Umsatz", the
//! column of the amounts, each with its sign as a word of its own before it:
//! "H 400,00 EUR" (credit) or "S …" (debit) until August 2008, "+ 12,34 €"
//! or "- …" from September 2008. Amounts within a description, such as the
//! balance a settlement of interest names, stand left of that column.
//!
//! Until August 2008 ("1822direkt-MEGA"), the newest booking first: a
//! booking starts with a row holding its day and time,
//! "20080630-193619", and the next row holds its value date, "20080701",
//! and its amount; the table starts with "— Endsaldo —", the closing
//! balance, and ends with "— Anfangssaldo —", the opening one.
//!
//! From September 2008, the oldest first, headed "1822direkt Kontoauszug
//! Dezember 2015 — Konto …" (at first "1822direkt MEGA — Konto …", with
//! "−" for minus, and in September 2008 the newest booking first):
//! "Anfangssaldo vom 01.12.2015 +
//! 1.000,00 €*" opens the table and "Endsaldo vom 30.12.2015 + 1.012,34 €*" closes
//! it; a booking starts with a row holding its booking date, "30.12.2015",
//! and its amount, and the next row starts with its value date. The rows
//! below go on with its description.

use my_money_types::{Facts, ImportProblem, Money};

use super::layout::{Row, Word};
use super::{PrintedTransaction, Reading, StatementRead};
use crate::recognition::{amount, date};

/// The reader and its version.
pub const READER: &str = "1822direkt-1";

/// How far left of the head's "Umsatz" an amount's sign may stand, in
/// points.
const SIGN_BEFORE: f64 = 45.0;

/// How far a word may stand from its column's edge, in points.
const SLACK: f64 = 3.0;

/// What `rows` say, if they are a statement of 1822direkt.
pub fn read(rows: &[Row]) -> Option<Reading> {
    let texts: Vec<String> = rows.iter().map(Row::text).collect();
    let mega = texts.iter().any(|t| t.starts_with("1822direkt-MEGA Konto"));
    let monthly = texts
        .iter()
        .any(|t| t.starts_with("1822direkt ") && t.contains("— Konto"));
    if !mega && !monthly {
        return None;
    }
    Some(Reading {
        importer: READER,
        result: read_statement(rows, &texts, mega),
    })
}

/// The amount in the column of the amounts, with its sign before it.
fn amount_of(words: &[Word], column: f64) -> Option<i64> {
    words.windows(2).find_map(|pair| {
        let [sign, number] = pair else { return None };
        if sign.x0 < column - SIGN_BEFORE {
            return None;
        }
        let value = amount(&number.text).filter(|_| !number.text.starts_with(['-', '+']))?;
        match sign.text.as_str() {
            "H" | "+" => Some(value),
            "S" | "-" | "\u{2212}" => Some(-value),
            _ => None,
        }
    })
}

/// "20080630-193619" or "20080701": its day, `YYYY-MM-DD`.
fn compact_date(text: &str) -> Option<String> {
    let day = text.split('-').next()?;
    if day.len() != 8 || !day.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    date(&format!("{}.{}.{}", &day[6..8], &day[4..6], &day[..4]))
}

fn read_statement(
    rows: &[Row],
    texts: &[String],
    mega: bool,
) -> Result<StatementRead, ImportProblem> {
    let (mut opening, mut closing) = (None, None);
    let mut transactions: Vec<PrintedTransaction> = Vec::new();
    // Where the dates and the amounts stand, from the table's head.
    let mut columns: Option<(f64, f64)> = None;
    // Until August 2008: the day of the booking the rows go on with, until
    // its amount is read.
    let mut booked: Option<(String, Vec<String>)> = None;
    // From September 2008: whether the row before started a booking, so
    // this one holds its value date.
    let mut after_start = false;
    let mut ended = false;
    // In September 2008 the bookings come newest first in this layout too,
    // between "Endsaldo" and "Anfangssaldo".
    let mut newest_first = mega;
    for (row, text) in rows.iter().zip(texts) {
        if let Some(last) = row.words.last()
            && last.text == "Umsatz"
            && row.words[0].text == "Buchung"
        {
            columns = Some((row.words[0].x0, last.x0));
            continue;
        }
        let Some((left, column)) = columns else {
            continue;
        };
        if ended || text.starts_with("1822direkt") || text.starts_with("Wertstellung") {
            continue;
        }
        let words = &row.words;
        let Some(first) = words.first() else {
            continue;
        };
        let at_left = (first.x0 - left).abs() <= SLACK;
        let money = amount_of(words, column);
        let line = || {
            words
                .iter()
                .filter(|w| w.x0 < column - SIGN_BEFORE)
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        // The row's description, after the date it starts with.
        let after_date = || {
            words[1..]
                .iter()
                .filter(|w| w.x0 < column - SIGN_BEFORE)
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        if mega {
            if text.contains("— Endsaldo —") {
                closing = money;
                continue;
            }
            if text.contains("— Anfangssaldo —") {
                opening = money;
                ended = true;
                continue;
            }
            let day = at_left.then(|| compact_date(&first.text)).flatten();
            match (day, money) {
                (Some(day), None) if first.text.contains('-') => {
                    booked = Some((day, vec![after_date()]));
                }
                (Some(value_date), Some(amount)) => {
                    let (booking_date, mut lines) = booked
                        .take()
                        .ok_or_else(|| ImportProblem::Line(text.clone()))?;
                    lines.push(after_date());
                    transactions.push(PrintedTransaction {
                        booking_date,
                        amount,
                        statement_text: lines.join("\n"),
                        facts: Facts {
                            value_date: Some(value_date),
                            ..Facts::default()
                        },
                    });
                }
                (_, None) => {
                    if let Some((_, lines)) = booked.as_mut() {
                        lines.push(line());
                    } else if let Some(transaction) = transactions.last_mut() {
                        transaction.statement_text.push('\n');
                        transaction.statement_text.push_str(&line());
                    }
                }
                _ => return Err(ImportProblem::Line(text.clone())),
            }
            continue;
        }
        if text.starts_with("Anfangssaldo") {
            opening = money;
            ended = closing.is_some();
            newest_first = ended;
            continue;
        }
        if text.starts_with("Endsaldo") {
            closing = money;
            ended = opening.is_some();
            continue;
        }
        let day = at_left.then(|| date(&first.text)).flatten();
        match (day, money) {
            (Some(booking_date), Some(amount)) => {
                transactions.push(PrintedTransaction {
                    booking_date,
                    amount,
                    statement_text: words[1..]
                        .iter()
                        .filter(|w| w.x0 < column - SIGN_BEFORE)
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" "),
                    facts: Facts::default(),
                });
                after_start = true;
                continue;
            }
            (Some(value_date), None) if after_start => {
                let transaction = transactions.last_mut().expect("a booking started");
                transaction.facts.value_date = Some(value_date);
                let more: Vec<&str> = words[1..].iter().map(|w| w.text.as_str()).collect();
                if !more.is_empty() {
                    transaction.statement_text.push('\n');
                    transaction.statement_text.push_str(&more.join(" "));
                }
            }
            (_, None) => {
                if let Some(transaction) = transactions.last_mut() {
                    transaction.statement_text.push('\n');
                    transaction.statement_text.push_str(&line());
                }
            }
            _ => return Err(ImportProblem::Line(text.clone())),
        }
        after_start = false;
    }
    if booked.is_some() {
        return Err(ImportProblem::Layout);
    }
    let (Some(opening), Some(closing)) = (opening, closing) else {
        return Err(ImportProblem::Layout);
    };
    if newest_first {
        transactions.reverse();
    }
    // A notice to the customer, or a settlement of no interest, moves no
    // money.
    transactions.retain(|transaction| transaction.amount != 0);
    let euros = |amount| Money {
        currency: "EUR".into(),
        amount,
    };
    Ok(StatementRead {
        number: None,
        opening: euros(opening),
        closing: euros(closing),
        transactions,
        holdings: Vec::new(),
    })
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;
    use crate::test_app::sample;

    fn read_in_full(name: &str) -> StatementRead {
        let rows = crate::import::layout::rows(&sample(name)).unwrap();
        let reading = read(&rows).expect("a statement of 1822direkt");
        assert_eq!(reading.importer, READER);
        reading.result.expect("read in full")
    }

    #[test]
    fn until_august_2008_a_booking_is_read_from_its_day_down_to_its_amount() {
        let read = read_in_full("1822-mega-2008");

        assert_eq!(read.opening.amount, 1_000_00);
        assert_eq!(read.closing.amount, 1_400_00);
        let [deposit] = read.transactions.as_slice() else {
            panic!("{:?}", read.transactions)
        };
        assert_eq!(deposit.booking_date, "2008-01-15");
        assert_eq!(deposit.facts.value_date.as_deref(), Some("2008-01-16"));
        // The balance its description names is no amount of its own.
        assert_eq!(deposit.amount, 400_00);
        assert_eq!(
            deposit.statement_text,
            "3324 (21031) DTA EINZAHLUNG AUF\nvon 0612345678 / 70020270 TAGESGELDKONTO \
             1.000,00H\nStand15.01.2008"
        );
    }

    #[test]
    fn from_september_2008_the_bookings_come_between_the_two_balances() {
        let read = read_in_full("1822-2016");

        assert_eq!(read.opening.amount, 2_345_67);
        assert_eq!(read.closing.amount, 2_345_68);
        let amounts: Vec<i64> = read.transactions.iter().map(|t| t.amount).collect();
        assert_eq!(amounts, [1, -100_00, 100_00]);
        assert_eq!(read.difference(), 0);
        let interest = &read.transactions[0];
        assert_eq!(interest.booking_date, "2015-12-30");
        assert_eq!(interest.facts.value_date.as_deref(), Some("2016-01-01"));
        assert!(interest.statement_text.starts_with("Rechnungsabschluss"));
        assert_eq!(read_in_full("1822-2014").difference(), 0);
    }

    #[test]
    fn a_day_is_read_with_or_without_its_time() {
        assert_eq!(
            compact_date("20080630-193619").as_deref(),
            Some("2008-06-30")
        );
        assert_eq!(compact_date("20080701").as_deref(), Some("2008-07-01"));
        assert_eq!(compact_date("2008070"), None);
    }
}
