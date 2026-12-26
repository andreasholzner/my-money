//! HypoVereinsbank's statements of the HVB Giro (US-63), read for the check
//! against KMyMoney only: the app files them (US-87) but does not import
//! them.
//!
//! Every layout from 2007 to 2019 prints one table, on every page under a
//! head that starts with "Buchung": until 2018 "Buchung Wert
//! Buchungsinformation Zu Ihren Lasten Zu Ihren Gunsten", the amounts of
//! money out and in in columns of their own, from 2018 "Buchung/Wert
//! Buchungsinformation Saldo/Umsatz", in one. Every amount carries its sign
//! after it, "400,00-" or "1.500,00+", so its column does not matter.
//!
//! A transaction starts with a row holding its booking date without its
//! year, "30.07.", and its amount; until 2018 its value date stands beside
//! the booking date, from 2018 at the start of the next row. The rows below
//! go on with its description. The table opens with "Ihr alter Kontostand",
//! the opening balance, at times on the row after it, and ends with "Ihr
//! neuer Kontostand", the closing one; "Übertrag" carries the balance from
//! one page to the next and "Saldo per 31.07.2007" shows it at a month's end
//! within the period. A page's foot, the file's name with "Bitte beachten
//! Sie die Hinweise auf der letzten Seite!", and the letters printed upright
//! along the page's left edge are no part of the table. The year of the
//! dates is that of the period, "28.07.2007-20.08.2007", they lie in.

use std::sync::LazyLock;

use my_money_types::{Facts, ImportProblem, Money};
use regex::Regex;

use super::layout::{Row, Word};
use super::{PrintedTransaction, Reading, StatementRead};
use crate::recognition::amount;

/// The reader and its version.
pub const READER: &str = "hvb-1";

/// How far a word may stand from its column's edge, in points.
const SLACK: f64 = 3.0;

/// The statement's period, "28.07.2007-20.08.2007".
static PERIOD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d\d)\.(\d\d)\.(\d{4})-(\d\d)\.(\d\d)\.(\d{4})$").expect("a valid regex")
});

/// A day without its year, "30.07.".
static DAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d\d)\.(\d\d)\.$").expect("a valid regex"));

/// What `rows` say, if they are a statement of HypoVereinsbank.
pub fn read(rows: &[Row]) -> Option<Reading> {
    let texts: Vec<String> = rows.iter().map(Row::text).collect();
    let ours = texts
        .iter()
        .any(|t| t.starts_with("Kontonummer Bankleitzahl Datum"))
        && texts
            .iter()
            .any(|t| t.contains("Vereinsbank") || t.contains("UniCredit Bank"));
    if !ours {
        return None;
    }
    Some(Reading {
        importer: READER,
        result: read_statement(rows, &texts),
    })
}

/// An amount with its sign after it, "1.500,00+" or "400,00-".
fn signed(text: &str) -> Option<i64> {
    let unsigned = |number: &str| amount(number).filter(|_| !number.starts_with(['-', '+']));
    match (text.strip_suffix('+'), text.strip_suffix('-')) {
        (Some(number), _) => unsigned(number),
        (_, Some(number)) => unsigned(number).map(|value| -value),
        _ => None,
    }
}

/// The last word of `words` that is an amount with its sign.
fn amount_of(words: &[Word]) -> Option<i64> {
    words.iter().rev().find_map(|w| signed(&w.text))
}

/// The statement's period, as the year and month it starts and ends in.
struct Period {
    start: (i32, u8),
    end: (i32, u8),
}

impl Period {
    fn of(texts: &[String]) -> Option<Period> {
        texts
            .iter()
            .flat_map(|t| t.split_whitespace())
            .find_map(|word| {
                let found = PERIOD.captures(word)?;
                let number = |i: usize| found[i].parse::<i32>().ok();
                Some(Period {
                    start: (number(3)?, number(2)? as u8),
                    end: (number(6)?, number(5)? as u8),
                })
            })
    }

    /// The day "30.07." of the period, `YYYY-MM-DD`: in the year it starts
    /// in where its month comes after the period's last.
    fn date(&self, day: &str) -> Option<String> {
        let found = DAY.captures(day)?;
        let month: u8 = found[2].parse().ok()?;
        let year = if self.start.0 < self.end.0 && month > self.end.1 {
            self.start.0
        } else {
            self.end.0
        };
        Some(format!("{year}-{}-{}", &found[2], &found[1]))
    }
}

fn read_statement(rows: &[Row], texts: &[String]) -> Result<StatementRead, ImportProblem> {
    let period = Period::of(texts).ok_or(ImportProblem::Layout)?;
    let number = texts.iter().zip(rows).find_map(|(text, row)| {
        PERIOD
            .is_match(text.split_whitespace().nth(5)?)
            .then(|| row.words.get(6)?.text.parse().ok())?
    });
    let (mut opening, mut closing) = (None, None);
    // The opening balance's amount stands on the row after its words.
    let mut opening_follows = false;
    let mut transactions: Vec<PrintedTransaction> = Vec::new();
    // Where the table's dates start, from its head; whether the table goes
    // on on this page.
    let mut left: Option<f64> = None;
    let mut on_page = false;
    // Whether the row before started a transaction from 2018, so this one
    // holds its value date.
    let mut after_start = false;
    let mut page = 0;
    for (row, text) in rows.iter().zip(texts) {
        if row.page != page {
            page = row.page;
            on_page = false;
        }
        if text.starts_with("Buchung") && text.contains("Buchungsinformation") {
            left = Some(row.words[0].x0);
            on_page = true;
            after_start = false;
            continue;
        }
        let (Some(left), true) = (left, on_page) else {
            continue;
        };
        let words: Vec<Word> = row
            .words
            .iter()
            .filter(|w| w.x0 >= left - SLACK)
            .cloned()
            .collect();
        let Some(first) = words.first() else {
            continue;
        };
        let line = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if line.contains("Bitte beachten Sie die Hinweise") {
            on_page = false;
            continue;
        }
        if opening_follows {
            opening_follows = false;
            opening = Some(amount_of(&words).ok_or_else(|| ImportProblem::Line(text.clone()))?);
            continue;
        }
        if line.starts_with("Ihr alter Kontostand") {
            match amount_of(&words) {
                Some(amount) => opening = Some(amount),
                None => opening_follows = true,
            }
            continue;
        }
        if line.starts_with("Ihr neuer Kontostand") {
            closing = Some(amount_of(&words).ok_or_else(|| ImportProblem::Line(text.clone()))?);
            break;
        }
        if line.starts_with("Übertrag") || line.starts_with("Saldo per") {
            after_start = false;
            continue;
        }
        let dated = (first.x0 - left).abs() <= SLACK && DAY.is_match(&first.text);
        let amount = amount_of(&words);
        match (dated, amount) {
            (true, Some(amount)) => {
                let booking_date = period
                    .date(&first.text)
                    .ok_or_else(|| ImportProblem::Line(text.clone()))?;
                let mut rest = &words[1..];
                let mut facts = Facts::default();
                // Until 2018 the value date stands beside the booking date.
                if let Some(value) = rest.first().filter(|w| DAY.is_match(&w.text)) {
                    facts.value_date = period.date(&value.text);
                    rest = &rest[1..];
                }
                let described: Vec<&str> = rest
                    .iter()
                    .filter(|w| signed(&w.text).is_none())
                    .map(|w| w.text.as_str())
                    .collect();
                after_start = facts.value_date.is_none();
                transactions.push(PrintedTransaction {
                    booking_date,
                    amount,
                    statement_text: described.join(" "),
                    facts,
                });
            }
            (true, None) if after_start => {
                let transaction = transactions.last_mut().expect("a transaction started");
                transaction.facts.value_date = period.date(&first.text);
                let more: Vec<&str> = words[1..].iter().map(|w| w.text.as_str()).collect();
                if !more.is_empty() {
                    transaction.statement_text.push('\n');
                    transaction.statement_text.push_str(&more.join(" "));
                }
                after_start = false;
            }
            (false, None) => {
                after_start = false;
                let transaction = transactions
                    .last_mut()
                    .ok_or_else(|| ImportProblem::Line(text.clone()))?;
                transaction.statement_text.push('\n');
                transaction.statement_text.push_str(&line);
            }
            _ => return Err(ImportProblem::Line(text.clone())),
        }
    }
    let (Some(opening), Some(closing)) = (opening, closing) else {
        return Err(ImportProblem::Layout);
    };
    let euros = |amount| Money {
        currency: "EUR".into(),
        amount,
    };
    Ok(StatementRead {
        number,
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
        let reading = read(&rows).expect("a HypoVereinsbank statement");
        assert_eq!(reading.importer, READER);
        reading.result.expect("read in full")
    }

    #[test]
    fn a_statement_until_2018_is_read_over_its_pages() {
        let read = read_in_full("hvb-giro-2007");

        assert_eq!(read.number, Some(5));
        assert_eq!(read.opening.amount, 1_000_00);
        assert_eq!(read.closing.amount, 2_083_44);
        // The balance at the month's end and the one carried over to the
        // next page are no transactions.
        let amounts: Vec<i64> = read.transactions.iter().map(|t| t.amount).collect();
        assert_eq!(amounts, [-400_00, 1_500_00, -16_56]);
        assert_eq!(read.difference(), 0);
        let rent = &read.transactions[0];
        assert_eq!(rent.booking_date, "2007-07-30");
        assert_eq!(rent.facts.value_date.as_deref(), Some("2007-07-30"));
        assert_eq!(
            rent.statement_text,
            "DAUERAUFTRAG-NR 00002 AN\nERIKA MUSTERMANN\nMIETE"
        );
    }

    #[test]
    fn an_opening_balance_on_the_row_after_its_words_is_read() {
        let read = read_in_full("hvb-giro-2010");

        assert_eq!(read.opening.amount, -1_234_56);
        assert_eq!(read.closing.amount, -1_259_56);
        assert_eq!(read.difference(), 0);
    }

    #[test]
    fn from_2018_the_value_date_stands_on_the_row_after_the_booking_date() {
        let read = read_in_full("hvb-giro-2018");

        assert_eq!(read.opening.amount, 12_345_67);
        assert_eq!(read.closing.amount, 12_320_67);
        let [order] = read.transactions.as_slice() else {
            panic!("{:?}", read.transactions)
        };
        assert_eq!(order.booking_date, "2018-11-05");
        assert_eq!(order.facts.value_date.as_deref(), Some("2018-11-05"));
        assert_eq!(order.amount, -25_00);
        assert!(
            order
                .statement_text
                .starts_with("DAUERAUFTRAG (AUSFÜHRUNG)\nEMPFAENGER MUSTERMANN MAX"),
            "{}",
            order.statement_text
        );
    }

    #[test]
    fn amounts_carry_their_sign_after_them() {
        assert_eq!(signed("1.500,00+"), Some(1_500_00));
        assert_eq!(signed("400,00-"), Some(-400_00));
        assert_eq!(signed("400,00"), None);
        assert_eq!(signed("-400,00-"), None);
    }

    #[test]
    fn days_take_the_year_of_the_period_they_lie_in() {
        let period = Period {
            start: (2007, 12),
            end: (2008, 1),
        };
        assert_eq!(period.date("28.12.").as_deref(), Some("2007-12-28"));
        assert_eq!(period.date("02.01.").as_deref(), Some("2008-01-02"));
    }
}
