//! ING Diba's statements of the Girokonto and the Extra-Konto (US-63), read
//! for the check against KMyMoney only: the app files them (US-84) but does
//! not import them.
//!
//! Both print the same table, on every page headed "Buchung Buchung /
//! Verwendungszweck Betrag (EUR)" over "Valuta". A transaction starts with
//! a row holding its booking date, the kind of transaction with the other
//! party, and its amount, signed; the next row starts with its value date
//! and goes on with its description, and the rows below, in the column of
//! the descriptions, go on with it. The table ends with "Neuer Saldo", the
//! closing balance; the opening balance is the head's "Alter Saldo 1.000,00
//! Euro". A page's foot, and the letters of a code printed upright along
//! its left edge, are no part of the table.

use my_money_types::{Facts, ImportProblem, Money};

use super::layout::{Row, Word};
use super::{PrintedTransaction, Reading, StatementRead};
use crate::recognition::{amount, date};

/// The reader and its version.
pub const READER: &str = "ing-1";

/// How far a word may stand from its column's edge, in points.
const SLACK: f64 = 3.0;

/// What `rows` say, if they are a statement of ING Diba's Girokonto or
/// Extra-Konto.
pub fn read(rows: &[Row]) -> Option<Reading> {
    let texts: Vec<String> = rows.iter().map(Row::text).collect();
    let ours = texts.iter().any(|t| t.starts_with("ING-DiBa AG"))
        && texts
            .iter()
            .any(|t| t.starts_with("Girokonto Nummer") || t.starts_with("Extra-Konto Nummer"));
    if !ours {
        return None;
    }
    Some(Reading {
        importer: READER,
        result: read_statement(rows, &texts),
    })
}

/// The table's columns, from its head.
struct Columns {
    date: f64,
    text: f64,
    /// Where the amounts' column starts: an amount ends at its right edge.
    amount: f64,
}

impl Columns {
    fn of(row: &Row) -> Option<Columns> {
        let words: Vec<&str> = row.words.iter().map(|w| w.text.as_str()).collect();
        let at = |text: &str| words.iter().position(|w| *w == text);
        if !words.starts_with(&["Buchung", "Buchung", "/", "Verwendungszweck"]) {
            return None;
        }
        Some(Columns {
            date: row.words[0].x0,
            text: row.words[1].x0,
            amount: row.words[at("Betrag")?].x0,
        })
    }

    fn at(word: &Word, x: f64) -> bool {
        (word.x0 - x).abs() <= SLACK
    }

    /// The amount of a row, ending in the amounts' column, however far
    /// left a long one starts; a footnote's mark may follow it.
    fn amount(&self, words: &[Word]) -> Option<i64> {
        words
            .iter()
            .filter(|w| w.x1 > self.amount + SLACK)
            .find_map(|w| amount(&w.text))
    }
}

/// The words of `row` that are no code printed upright along the page's
/// left edge.
fn in_page(row: &Row, columns: &Columns) -> Vec<Word> {
    row.words
        .iter()
        .filter(|w| w.x0 >= columns.date - SLACK)
        .cloned()
        .collect()
}

fn read_statement(rows: &[Row], texts: &[String]) -> Result<StatementRead, ImportProblem> {
    let euro = |label: &str| {
        texts.iter().find_map(|text| {
            let rest = text.split(label).nth(1)?;
            let rest = rest.trim().strip_suffix("Euro")?;
            amount(rest.trim())
        })
    };
    let number = texts.iter().find_map(|text| {
        let rest = text.split("Auszugsnummer").nth(1)?;
        rest.split_whitespace().next()?.parse().ok()
    });
    let opening = euro("Alter Saldo").ok_or(ImportProblem::Layout)?;
    let mut closing = None;
    let mut transactions: Vec<PrintedTransaction> = Vec::new();
    let mut columns: Option<Columns> = None;
    // Whether the table goes on on this page: from its head on.
    let mut on_page = false;
    // Whether the row before started a transaction, so this one holds its
    // value date.
    let mut after_start = false;
    let mut page = 0;
    for (row, text) in rows.iter().zip(texts) {
        if row.page != page {
            page = row.page;
            on_page = false;
        }
        if let Some(head) = Columns::of(row) {
            columns = Some(head);
            on_page = true;
            after_start = false;
            continue;
        }
        let (Some(table), true) = (&columns, on_page) else {
            continue;
        };
        let words = in_page(row, table);
        let Some(first) = words.first() else {
            continue;
        };
        // A footnote's mark that stands a little apart from its amount.
        if words.len() == 1 && first.x0 >= table.amount && first.text.len() == 1 {
            continue;
        }
        let line = || {
            words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let shown = line();
        if let Some(rest) = shown.strip_prefix("Neuer Saldo") {
            closing = amount(rest.trim());
            break;
        }
        if Columns::at(first, table.date) {
            if shown == "Valuta" {
                continue;
            }
            let Some(day) = date(&first.text) else {
                // The page's foot.
                on_page = false;
                continue;
            };
            let rest: Vec<Word> = words[1..].to_vec();
            if let Some(amount) = table.amount(&rest) {
                let text: Vec<&str> = rest
                    .iter()
                    .filter(|w| w.x1 <= table.amount + SLACK)
                    .map(|w| w.text.as_str())
                    .collect();
                transactions.push(PrintedTransaction {
                    booking_date: day,
                    amount,
                    statement_text: text.join(" "),
                    facts: Facts::default(),
                });
                after_start = true;
                continue;
            }
            let transaction = transactions
                .last_mut()
                .filter(|_| after_start)
                .ok_or_else(|| ImportProblem::Line(text.clone()))?;
            transaction.facts.value_date = Some(day);
            let more: Vec<&str> = rest.iter().map(|w| w.text.as_str()).collect();
            if !more.is_empty() {
                transaction.statement_text.push('\n');
                transaction.statement_text.push_str(&more.join(" "));
            }
            after_start = false;
            continue;
        }
        after_start = false;
        if Columns::at(first, table.text) && table.amount(&words).is_none() {
            let transaction = transactions
                .last_mut()
                .ok_or_else(|| ImportProblem::Line(text.clone()))?;
            transaction.statement_text.push('\n');
            transaction.statement_text.push_str(&line());
            continue;
        }
        return Err(ImportProblem::Line(text.clone()));
    }
    let closing = closing.or_else(|| euro("Neuer Saldo"));
    let Some(closing) = closing else {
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
        let reading = read(&rows).expect("an ING Diba statement");
        assert_eq!(reading.importer, READER);
        reading.result.expect("read in full")
    }

    #[test]
    fn a_girokonto_statement_is_read_with_its_balances_and_transactions() {
        let read = read_in_full("ing-giro");

        assert_eq!(read.number, Some(2));
        assert_eq!(read.opening.amount, 1_500_00);
        assert_eq!(read.closing.amount, 2_235_60);
        // Over two pages, the foot of the first and the head of the second
        // left out, and a footnote's mark beside an amount or on a row of
        // its own.
        let amounts: Vec<i64> = read.transactions.iter().map(|t| t.amount).collect();
        assert_eq!(amounts, [1_000_00, -14_00, -250_00, -40]);
        assert_eq!(read.difference(), 0);
        let rent = &read.transactions[2];
        assert_eq!(rent.booking_date, "2021-02-15");
        assert_eq!(rent.facts.value_date.as_deref(), Some("2021-02-15"));
        assert_eq!(rent.statement_text, "Ueberweisung Max Mustermann\nMiete");
        assert_eq!(
            read.transactions[3].statement_text,
            "Entgelt VISA EXAMPLE SHOP\nVISA 1234 XXXX XXXX 0001 1,75%AUSLANDSEINSATZENTGELT\n\
             KREDITKARTE (VISA CARD)"
        );
        assert_eq!(
            read.transactions[1].statement_text,
            "Lastschrift BEISPIEL VERKEHRSBETRIEBE GMBH\nMonatskarte Februar\n\
             Mandat: 1000000001\nReferenz: ABC0000000001"
        );
    }

    #[test]
    fn an_extra_konto_statement_is_read_too() {
        let read = read_in_full("ing-extra");

        assert_eq!(read.opening.amount, 1_000_00);
        assert_eq!(read.closing.amount, 712_34);
        assert_eq!(read.transactions.len(), 2);
        assert_eq!(read.difference(), 0);
    }
}
