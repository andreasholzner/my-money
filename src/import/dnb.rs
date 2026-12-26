//! DNB's statements of current accounts (US-23): a table with the columns
//! "Dato" ("Bruk" and "Bokføring"), "Forklarende tekst", "Ut av konto",
//! "Inn på konto", "Rentedato" and "Arkivref.". Each transaction starts with
//! a row holding its dates, the first line of its text and its amount, in
//! the column that says whether money went out or came in; the lines below
//! it, in the text's column, go on with its text, over a page break too.
//! Every page the table goes on over repeats its head; the table ends at "Prislagte
//! tjenester og omkostninger".
//!
//! The money account of the aksjesparekonto is read the same way: DNB
//! labelled it a Brukskonto from March 2025 on. So are the statements of
//! savings accounts (US-24), Sparekonto, Sparekonto Pluss and
//! Fastrenteinnskudd, though they cover up to a year: their table is the
//! same.

use std::sync::LazyLock;

use my_money_types::{Facts, ImportProblem, Money};
use regex::Regex;

use super::layout::{Row, Word};
use super::{PrintedTransaction, Reading, StatementRead};
use crate::recognition::amount;

/// The importer and its version, recorded with every statement it reads:
/// raised whenever what it reads changes (US-28).
pub const IMPORTER: &str = "dnb-2";

/// How far a word may stand from its column's edge, in points.
const SLACK: f64 = 2.0;

/// The kinds of account, as a statement's heading names them, whose
/// statements are read: "sparekonto" takes in "Sparekonto Pluss" and the
/// "Aksjesparekonto" too.
const KINDS: &[&str] = &["brukskonto", "sparekonto", "fastrenteinnskudd"];

/// What `rows` say, if they are a DNB statement of a current or savings
/// account.
pub fn read(rows: &[Row]) -> Option<Reading> {
    if !rows.iter().any(|row| row.text().contains("DNBANOKKXXX")) {
        return None;
    }
    let heading = rows.iter().find_map(|row| {
        row.text()
            .strip_prefix("Kontoutskrift for")
            .map(str::to_lowercase)
    })?;
    if !KINDS.iter().any(|kind| heading.contains(kind)) {
        return None;
    }
    Some(Reading {
        importer: IMPORTER,
        result: read_statement(rows),
    })
}

/// The statement `rows` are, read in full, or why not.
fn read_statement(rows: &[Row]) -> Result<StatementRead, ImportProblem> {
    let texts: Vec<String> = rows.iter().map(Row::text).collect();
    let after = |label: &str| {
        texts
            .iter()
            .find_map(|text| text.strip_prefix(label).map(str::trim))
    };
    let number = after("Utskriftsnummer").and_then(|number| number.parse().ok());
    let closing = after("Ny saldo per")
        .and_then(|rest| balance(rest.split_whitespace().skip(1)))
        .ok_or(ImportProblem::Layout)?;
    let opening = match after("Saldo forrige utskrift") {
        Some(rest) => balance(rest.split_whitespace().skip(1)),
        None => after("Ny konto").and_then(|rest| balance(rest.split_whitespace())),
    }
    .ok_or(ImportProblem::Layout)?;

    // The table starts with its head on the first page, and every page it
    // goes on over repeats its head first.
    let end = texts
        .iter()
        .position(|text| text.starts_with("Prislagte tjenester og omkostninger"))
        .ok_or(ImportProblem::Layout)?;
    let first_page = rows[0].page;
    if !rows[..end]
        .iter()
        .any(|row| row.page == first_page && Columns::of(row).is_some())
    {
        return Err(ImportProblem::Layout);
    }

    // The columns of the last head, and the page it is on.
    let mut columns: Option<(u32, Columns)> = None;
    let mut transactions: Vec<PrintedTransaction> = Vec::new();
    for (row, text) in rows[..end].iter().zip(&texts) {
        if let Some(head) = Columns::of(row) {
            columns = Some((row.page, head));
            continue;
        }
        let Some((page, columns)) = &columns else {
            continue;
        };
        let kind = columns.kind_of(row);
        if *page != row.page {
            // Before the page's head: only its own head and foot.
            match kind {
                Kind::Page => continue,
                _ => return Err(ImportProblem::Layout),
            }
        }
        match kind {
            Kind::Transaction => {
                transactions.push(columns.transaction(row)?);
            }
            Kind::More => match transactions.last_mut() {
                Some(transaction) => {
                    transaction.statement_text.push('\n');
                    transaction.statement_text.push_str(text);
                }
                None if text == NO_TRANSACTIONS => {}
                None => return Err(ImportProblem::Line(text.clone())),
            },
            Kind::Page => {}
            Kind::Unknown => return Err(ImportProblem::Line(text.clone())),
        }
    }
    for transaction in &mut transactions {
        pick_out(transaction, &opening.currency);
    }
    Ok(StatementRead {
        number,
        opening,
        closing,
        transactions,
        holdings: Vec::new(),
    })
}

/// A balance as DNB prints it: "NOK 12.345,67".
fn balance<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<Money> {
    let currency = words.next()?;
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some(Money {
        currency: currency.into(),
        amount: amount(words.next()?)?,
    })
}

/// Where the table's columns start, from its head.
struct Columns {
    date: f64,
    text: f64,
    money_in: f64,
    value_date: f64,
}

/// What a row of the table is.
enum Kind {
    /// The first row of a transaction.
    Transaction,
    /// The transaction's text going on.
    More,
    /// The page's head or foot.
    Page,
    /// Anything else, where only transactions can be.
    Unknown,
}

/// What a page's head and foot start with, in the column of the dates.
const PAGE_HEAD: &[&str] = &[
    "Kontoutskrift for",
    "Dato",
    "Utskriftsnummer",
    "forts.",
    "Bruk",
];

/// What a statement without transactions says in the table.
const NO_TRANSACTIONS: &str = "Ingen transaksjoner denne perioden";

impl Columns {
    /// The columns, if `row` is the table's head.
    fn of(row: &Row) -> Option<Columns> {
        let text = row.text();
        if !(text.contains("Forklarende tekst") && text.contains("Ut av konto")) {
            return None;
        }
        let at = |word: &str| row.words.iter().find(|w| w.text == word).map(|w| w.x0);
        Some(Columns {
            date: at("Dato")?,
            text: at("Forklarende")?,
            money_in: at("Inn")?,
            value_date: at("Rentedato")?,
        })
    }

    /// What `row` is, by where its words stand in the columns.
    fn kind_of(&self, row: &Row) -> Kind {
        let first = &row.words[0];
        let text = row.text();
        if (first.x0 - self.date).abs() <= SLACK {
            if date(&first.text).is_some() {
                return Kind::Transaction;
            }
            if PAGE_HEAD.iter().any(|head| text.starts_with(head)) {
                return Kind::Page;
            }
            return Kind::Unknown;
        }
        let in_text = |word: &Word| word.x0 >= self.text - SLACK && word.x1 < self.money_in;
        if row.words.iter().all(in_text) {
            return Kind::More;
        }
        // Nothing else may stand in the columns of the amounts.
        let amount_there = row.words.iter().any(|word| {
            word.x1 > self.text && word.x1 < self.value_date && amount(&word.text).is_some()
        });
        if amount_there {
            Kind::Unknown
        } else {
            Kind::Page
        }
    }

    /// The transaction a row starts: the date of use and the booking date,
    /// the first line of the text, the amount, the value date and the
    /// archive reference.
    fn transaction(&self, row: &Row) -> Result<PrintedTransaction, ImportProblem> {
        let not_understood = || ImportProblem::Line(row.text());
        let words = &row.words;
        let (Some(date_of_use), Some(booking_date)) = (
            date(&words[0].text),
            words.get(1).and_then(|w| date(&w.text)),
        ) else {
            return Err(not_understood());
        };
        let rest = &words[2..];
        let split = rest
            .iter()
            .position(|word| word.x0 >= self.value_date - SLACK)
            .unwrap_or(rest.len());
        let (before, after) = rest.split_at(split);
        let Some((money, text)) = before.split_last() else {
            return Err(not_understood());
        };
        let value = amount(&money.text).ok_or_else(not_understood)?;
        if text.is_empty() || value < 0 || text.iter().any(|w| w.x0 < self.text - SLACK) {
            return Err(not_understood());
        }
        let amount = if money.x1 <= self.money_in {
            -value
        } else {
            value
        };
        let (value_date, archive_reference) = match after {
            [] => (None, None),
            [value_date] => (
                Some(date(&value_date.text).ok_or_else(not_understood)?),
                None,
            ),
            [value_date, reference] => (
                Some(date(&value_date.text).ok_or_else(not_understood)?),
                Some(reference.text.clone()),
            ),
            _ => return Err(not_understood()),
        };
        let words: Vec<&str> = text.iter().map(|w| w.text.as_str()).collect();
        Ok(PrintedTransaction {
            booking_date,
            amount,
            statement_text: words.join(" "),
            facts: Facts {
                date_of_use: Some(date_of_use),
                value_date,
                archive_reference,
                ..Facts::default()
            },
        })
    }
}

/// A date printed as `DD.MM.YY`, as `YYYY-MM-DD`.
fn date(text: &str) -> Option<String> {
    // `time` cannot parse a two-digit year on its own: the century is ours.
    let (day_month, year) = text.rsplit_once('.')?;
    if year.len() != 2 || !year.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let full = format!("{day_month}.20{year}");
    time::Date::parse(
        &full,
        time::macros::format_description!("[day].[month].[year]"),
    )
    .ok()?
    .format(time::macros::format_description!("[year]-[month]-[day]"))
    .ok()
}

/// "ref: 22553607", "Nettbank Ref.: V03851".
static REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bref\.?:\s*(\S+)").expect("a valid pattern"));
/// "Eur 20,22 Ticketingpayments", "Sek 8.700,00".
static ORIGINAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Z][a-z]{2}) +(\d[\d.]*,\d\d)(?: |$)").expect("a valid pattern")
});
/// "Valutakurs: 12,1454".
static RATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Valutakurs: *(\d+),(\d+)$").expect("a valid pattern"));

/// The kinds of transaction whose text says what was paid in another
/// currency: card payments and transfers abroad.
const IN_ANOTHER_CURRENCY: &[&str] = &["Visa", "Overførsel utland"];

/// Picks out of the lines of a transaction's text below its first what they
/// say reliably: a reference, and for a card payment or a transfer abroad
/// the amount in another currency than the account's and the rate it was
/// changed at. DNB's statements of current accounts print no IBAN, BIC or
/// card fee of a transaction.
fn pick_out(transaction: &mut PrintedTransaction, currency: &str) {
    let mut lines = transaction.statement_text.lines();
    let first = lines.next().unwrap_or_default();
    let abroad = IN_ANOTHER_CURRENCY
        .iter()
        .any(|kind| first.starts_with(kind));
    let facts = &mut transaction.facts;
    for line in lines {
        if let Some(found) = REFERENCE.captures(line) {
            facts.reference.get_or_insert_with(|| found[1].to_string());
        }
        if !abroad {
            continue;
        }
        if let Some(found) = ORIGINAL.captures(line) {
            let code = found[1].to_uppercase();
            if code != currency
                && let Some(amount) = amount(&found[2])
            {
                facts.original.get_or_insert(Money {
                    currency: code,
                    amount,
                });
            }
        }
        if let Some(found) = RATE.captures(line) {
            facts
                .exchange_rate
                .get_or_insert_with(|| format!("{}.{}", &found[1], &found[2]));
        }
    }
}
