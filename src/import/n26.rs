//! N26's statements (US-25): pages headed "Kontoauszug Nr. 01/2025" hold a
//! table with the columns "Beschreibung", "Verbuchungsdatum" and "Betrag";
//! a page headed "Zusammenfassung" holds the balances, "Dein alter
//! Kontostand" and "Dein neuer Kontostand". Each page's foot starts with the
//! owner's name and "Erstellt am".
//!
//! A transaction starts with a row holding the other party, the booking
//! date and the amount, signed. The lines below it, in the description's
//! column, go on with the other party where its name is long, then give the
//! kind of transaction ("Lastschriften", "Gutschriften", "Belastungen" or
//! "Mastercard • Lebensmittel"), the other party's IBAN and BIC, and the
//! reference; the last, "Wertstellung 02.01.2025", gives the value date and
//! ends the transaction.

use std::sync::LazyLock;

use my_money_types::{Facts, ImportProblem, Money};
use regex::Regex;

use super::layout::{Row, Word};
use super::{PrintedTransaction, Reading, StatementRead};
use crate::recognition::{amount, date};

/// The importer and its version, recorded with every statement it reads:
/// raised whenever what it reads changes (US-28).
pub const IMPORTER: &str = "n26-1";

/// How far a word may stand from its column's edge, in points.
const SLACK: f64 = 2.0;

/// N26's BIC, on the foot of every page of its statements.
const BIC: &str = "NTSBDEB1";

/// What the pages of transactions are headed with.
const STATEMENT_PAGE: &str = "Kontoauszug Nr.";

/// What `rows` say, if they are an N26 statement.
pub fn read(rows: &[Row]) -> Option<Reading> {
    let texts: Vec<String> = rows.iter().map(Row::text).collect();
    let n26 = texts
        .iter()
        .any(|text| text.starts_with("IBAN:") && text.contains(BIC));
    if !n26 || !texts.iter().any(|text| text.starts_with(STATEMENT_PAGE)) {
        return None;
    }
    Some(Reading {
        importer: IMPORTER,
        result: read_statement(rows, &texts),
    })
}

/// The statement `rows` are, read in full, or why not.
fn read_statement(rows: &[Row], texts: &[String]) -> Result<StatementRead, ImportProblem> {
    let after = |label: &str| {
        texts
            .iter()
            .find_map(|text| text.strip_prefix(label).map(str::trim))
    };
    // "Kontoauszug Nr. 01/2025": the first of the year.
    let number = after(STATEMENT_PAGE)
        .and_then(|number| number.split_once('/'))
        .and_then(|(number, _)| number.parse().ok());
    let opening = after("Dein alter Kontostand")
        .and_then(euros)
        .ok_or(ImportProblem::Layout)?;
    let closing = after("Dein neuer Kontostand")
        .and_then(euros)
        .ok_or(ImportProblem::Layout)?;

    let mut page = Page::default();
    let mut open: Option<PrintedTransaction> = None;
    let mut transactions = Vec::new();
    for (row, text) in rows.iter().zip(texts) {
        if page.number != Some(row.page) {
            page.end()?;
            page = Page {
                number: Some(row.page),
                ..Page::default()
            };
        }
        if text.starts_with(STATEMENT_PAGE) {
            page.of_transactions = true;
        }
        if let Some(head) = Columns::of(row) {
            page.columns = Some(head);
            continue;
        }
        if text.ends_with("Erstellt am") {
            // The page's foot, to its end.
            page.end()?;
            continue;
        }
        let Some(columns) = &page.columns else {
            continue;
        };
        let not_understood = || ImportProblem::Line(text.clone());
        match columns.kind_of(row) {
            Kind::Start(started) if open.is_none() => open = Some(*started),
            Kind::More => {
                let transaction = open.as_mut().ok_or_else(not_understood)?;
                match text.strip_prefix("Wertstellung ") {
                    Some(value_date) => {
                        transaction.facts.value_date =
                            Some(date(value_date).ok_or_else(not_understood)?);
                        transactions.extend(open.take());
                    }
                    None => {
                        transaction.statement_text.push('\n');
                        transaction.statement_text.push_str(text);
                    }
                }
            }
            // A transaction starting while the last one goes on, or a row
            // not understood.
            Kind::Start(_) | Kind::Unknown => return Err(not_understood()),
        }
    }
    page.end()?;
    if open.is_some() {
        return Err(ImportProblem::Layout);
    }
    for transaction in &mut transactions {
        pick_out(transaction);
    }
    Ok(StatementRead {
        number,
        opening,
        closing,
        transactions,
        holdings: Vec::new(),
    })
}

/// A balance as N26 prints it: "+1.000,00€", or "0,00€" without a sign.
fn euros(text: &str) -> Option<Money> {
    Some(Money {
        currency: "EUR".into(),
        amount: amount(text.strip_suffix('€')?)?,
    })
}

/// An amount in euros with its sign, "-98,00€", in cents.
fn signed(text: &str) -> Option<i64> {
    let text = text.strip_suffix('€')?;
    if !text.starts_with(['+', '-']) {
        return None;
    }
    amount(text)
}

/// Where the table's columns start, from its head.
struct Columns {
    booking_date: f64,
}

impl Columns {
    /// The columns, if `row` is the table's head.
    fn of(row: &Row) -> Option<Columns> {
        let words: Vec<&str> = row.words.iter().map(|w| w.text.as_str()).collect();
        if words != ["Beschreibung", "Verbuchungsdatum", "Betrag"] {
            return None;
        }
        Some(Columns {
            booking_date: row.words[1].x0,
        })
    }

    /// What `row` is, by where its words stand in the columns.
    fn kind_of(&self, row: &Row) -> Kind {
        let beyond = |word: &Word| word.x1 >= self.booking_date;
        if !row.words.iter().any(beyond) {
            return Kind::More;
        }
        let [party @ .., booking_date, money] = row.words.as_slice() else {
            return Kind::Unknown;
        };
        if party.is_empty()
            || party.iter().any(beyond)
            || booking_date.x0 < self.booking_date - SLACK
        {
            return Kind::Unknown;
        }
        let (Some(booking_date), Some(amount)) = (date(&booking_date.text), signed(&money.text))
        else {
            return Kind::Unknown;
        };
        let party: Vec<&str> = party.iter().map(|w| w.text.as_str()).collect();
        Kind::Start(Box::new(PrintedTransaction {
            booking_date,
            amount,
            statement_text: party.join(" "),
            facts: Facts::default(),
        }))
    }
}

/// What a row of the table is.
enum Kind {
    /// The first row of a transaction: the other party, the booking date
    /// and the amount.
    Start(Box<PrintedTransaction>),
    /// The transaction's description going on, or its value date.
    More,
    /// Anything else, where only transactions can be.
    Unknown,
}

/// A page, as far as it has been read.
#[derive(Default)]
struct Page {
    number: Option<u32>,
    /// Whether it is headed as a page of transactions, which must have the
    /// table's head.
    of_transactions: bool,
    /// The columns of the table's head, until the page's foot.
    columns: Option<Columns>,
}

impl Page {
    /// Ends the table at the page's foot or end: a page of transactions
    /// without the table's head is a layout the importer does not know.
    fn end(&mut self) -> Result<(), ImportProblem> {
        if self.of_transactions && self.columns.is_none() {
            return Err(ImportProblem::Layout);
        }
        self.of_transactions = false;
        self.columns = None;
        Ok(())
    }
}

/// "IBAN: DE22100100100000012345 • BIC: PBNKDEFFXXX".
static IBAN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^IBAN: (\S+) • BIC: (\S+)$").expect("a valid pattern"));
/// "Ursprungsbetrag 348.15 NOK | Wechselkurs 0.08514", below a card payment.
static ORIGINAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Ursprungsbetrag (\d+)\.(\d\d) ([A-Z]{3}) \| Wechselkurs (\d+\.\d+)$")
        .expect("a valid pattern")
});

/// The kinds of transaction other than a card payment, as N26 names them.
const KINDS: &[&str] = &["Lastschriften", "Gutschriften", "Belastungen"];

/// A card payment's kind and the bank's category: "Mastercard •
/// Lebensmittel".
const CARD: &str = "Mastercard";

/// The line with the kind of transaction, below the other party: where it
/// is, the kind, and for a card payment the bank's category.
fn kind_line<'a>(lines: &[&'a str]) -> Option<(usize, &'a str, Option<&'a str>)> {
    lines.iter().enumerate().skip(1).find_map(|(at, line)| {
        if KINDS.contains(line) {
            return Some((at, *line, None));
        }
        let category = line.strip_prefix(CARD)?.strip_prefix(" • ")?;
        Some((at, CARD, Some(category)))
    })
}

/// The other party, over the `lines` of a transaction's text down to the
/// kind of transaction: without a kind, only the first line is surely
/// the other party's.
pub(crate) fn other_party(lines: &[&str]) -> String {
    let party_lines = kind_line(lines).map_or(1, |(at, _, _)| at);
    lines[..party_lines.min(lines.len())].join(" ")
}

/// Picks out of a transaction's text what it says reliably: the other
/// party, over the lines down to the kind of transaction; the kind, and for
/// a card payment the bank's category; the other party's IBAN and BIC, and
/// the reference, all of the lines below them; for a card payment in
/// another currency, the amount there and the rate it was changed at.
fn pick_out(transaction: &mut PrintedTransaction) {
    let lines: Vec<&str> = transaction.statement_text.lines().collect();
    let facts = &mut transaction.facts;
    let kind = kind_line(&lines);
    facts.other_party = Some(other_party(&lines));
    if let Some((_, kind, category)) = kind {
        facts.kind = Some(kind.to_string());
        facts.bank_category = category.map(str::to_string);
    }
    if let Some(at) = lines.iter().position(|line| IBAN.is_match(line)) {
        let found = IBAN.captures(lines[at]).expect("a match");
        facts.iban = Some(found[1].to_string());
        facts.bic = Some(found[2].to_string());
        let reference = lines[at + 1..].join(" ");
        facts.reference = (!reference.is_empty()).then_some(reference);
    }
    let card = facts.kind.as_deref() == Some(CARD);
    if card
        && let Some(found) = lines.iter().find_map(|line| ORIGINAL.captures(line))
        && let Some(amount) = amount(&format!("{},{}", &found[1], &found[2]))
    {
        facts.original = Some(Money {
            currency: found[3].to_string(),
            amount,
        });
        facts.exchange_rate = Some(found[4].to_string());
    }
}
