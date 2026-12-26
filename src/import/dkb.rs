//! DKB's statements (US-26), in both layouts. Each holds one table, headed
//! by the names of its columns, that may go on over several pages; each
//! page's foot starts with the bank's name.
//!
//! From October 2023: "Kontoauszug 1/2025", a table with the columns
//! "Datum", "Erläuterung", "Betrag Soll EUR" and "Betrag Haben EUR". It
//! starts with the opening balance, "Kontostand am 03.01.2025, Auszug Nr.
//! 9", and ends with the closing one, "Kontostand am 04.04.2025 um 18:05
//! Uhr". A transaction starts with a row holding the booking date, the kind
//! of transaction ("Kartenzahlung", "Überweisung") and the amount, signed,
//! in the column of money out or in; the rows below it, in the column
//! "Erläuterung", go on with its description.
//!
//! Until 2023: "Kontoauszug Nummer 005 / 2008 vom 07.10.2008 bis
//! 13.10.2008", a table with the columns "Bu.Tag", "Wert", "Wir haben für
//! Sie gebucht", "Belastung in EUR" and "Gutschrift in EUR". A transaction
//! starts with a row holding the booking date and the value date, both
//! without their year, the kind of transaction and the amount, unsigned, in
//! the column of money out or in. The table ends with the balances, "ALTER
//! KONTOSTAND 160,09 H EUR" and "NEUER KONTOSTAND 0,00 H EUR", each marked H
//! (credit) or S (debit).
//!
//! The quarter's settlement ("Abrechnung 31.03.2025") is printed as a
//! transaction even when it settles nothing: one of 0,00 moves no money and
//! is left out, as KMyMoney has none either.

use std::sync::LazyLock;

use my_money_types::{Facts, ImportProblem, Money};
use regex::Regex;

use super::layout::{Row, Word};
use super::{PrintedTransaction, Reading, StatementRead};
use crate::recognition::{amount, date};

/// The importer and its version, recorded with every statement it reads:
/// raised whenever what it reads changes (US-28).
pub const IMPORTER: &str = "dkb-2";

/// How far a word may stand from its column's edge, in points.
const SLACK: f64 = 2.0;

/// What `rows` say, if they are a DKB statement.
pub fn read(rows: &[Row]) -> Option<Reading> {
    let texts: Vec<String> = rows.iter().map(Row::text).collect();
    if !texts
        .iter()
        .any(|text| text.starts_with("Deutsche Kreditbank"))
    {
        return None;
    }
    let layout = if texts
        .iter()
        .any(|text| text.starts_with("Kontoauszug Nummer"))
    {
        Layout::Old(old_period(&texts))
    } else if texts.iter().any(|text| text.starts_with("Girokonto")) {
        Layout::New
    } else {
        return None;
    };
    Some(Reading {
        importer: IMPORTER,
        result: read_statement(rows, &texts, &layout),
    })
}

/// Which of DKB's two layouts a statement is in.
enum Layout {
    /// From October 2023.
    New,
    /// Until 2023, with the year its period ends in and the day it ends,
    /// `YYYY-MM-DD`, which give the year of the dates in its table.
    Old(Option<(i32, String)>),
}

/// "Kontoauszug Nummer 005 / 2008 vom 07.10.2008 bis 13.10.2008": the
/// period's end, as its year and its day.
fn old_period(texts: &[String]) -> Option<(i32, String)> {
    let heading = texts
        .iter()
        .find_map(|text| text.strip_prefix("Kontoauszug Nummer"))?;
    let end = date(heading.split(" bis ").nth(1)?.split_whitespace().next()?)?;
    Some((end[..4].parse().ok()?, end))
}

/// The statement `rows` are, read in full, or why not.
fn read_statement(
    rows: &[Row],
    texts: &[String],
    layout: &Layout,
) -> Result<StatementRead, ImportProblem> {
    let number = statement_number(texts, layout);
    // The table's columns, from its last head.
    let mut columns: Option<Columns> = None;
    // Whether the table goes on on this page: from its head to the page's
    // foot. A page it goes on to must have the head again, unless the table
    // ends there with its balances.
    let mut on_page = false;
    let (mut opening, mut closing) = (None, None);
    let mut transactions: Vec<PrintedTransaction> = Vec::new();
    let mut page = 0;
    for (row, text) in rows.iter().zip(texts) {
        if page != row.page {
            page = row.page;
            on_page = false;
        }
        if let Some(head) = Columns::of(row, layout) {
            columns = Some(head);
            on_page = true;
            continue;
        }
        let Some(table) = &columns else {
            continue;
        };
        let not_understood = || ImportProblem::Line(text.clone());
        match layout {
            Layout::New => {
                if let Some(rest) = text.strip_prefix("Kontostand am ") {
                    let balance = table.balance(&row.words).ok_or_else(not_understood)?;
                    if rest.contains("Auszug Nr.") {
                        opening = Some(balance);
                        continue;
                    }
                    if rest.contains(" um ") {
                        closing = Some(balance);
                        break;
                    }
                    return Err(ImportProblem::Layout);
                }
            }
            Layout::Old(_) => {
                if text.starts_with("ALTER KONTOSTAND") {
                    opening = Some(marked(&row.words).ok_or_else(not_understood)?);
                    continue;
                }
                if text.starts_with("NEUER KONTOSTAND") {
                    closing = Some(marked(&row.words).ok_or_else(not_understood)?);
                    break;
                }
            }
        }
        if !on_page {
            if table.is_foot(row, text) {
                // The table went on to this page without its head.
                return Err(ImportProblem::Layout);
            }
            continue;
        }
        if table.is_foot(row, text) {
            on_page = false;
            continue;
        }
        match table.kind_of(row, layout) {
            Kind::Start(transaction) => transactions.push(*transaction),
            Kind::More(line) => {
                let transaction = transactions.last_mut().ok_or_else(not_understood)?;
                transaction.statement_text.push('\n');
                transaction.statement_text.push_str(&line);
            }
            Kind::Unknown => return Err(not_understood()),
        }
    }
    let (Some(opening), Some(closing)) = (opening, closing) else {
        return Err(ImportProblem::Layout);
    };
    transactions.retain(|transaction| transaction.amount != 0);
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

/// The statement's number, the first of the year being 1: "Kontoauszug
/// 1/2025", or "Kontoauszug Nummer 001 / 2023".
fn statement_number(texts: &[String], layout: &Layout) -> Option<i64> {
    texts.iter().find_map(|text| {
        let rest = text.strip_prefix("Kontoauszug ")?;
        let number = match layout {
            Layout::New => rest.split_once('/')?.0,
            Layout::Old(_) => rest.strip_prefix("Nummer ")?.split_whitespace().next()?,
        };
        number.trim().parse().ok()
    })
}

/// A balance of the layout until 2023: "160,09 H EUR", the amount marked H
/// (credit) or S (debit), and its currency, as the row's last words.
fn marked(words: &[Word]) -> Option<Money> {
    let [.., balance, mark, currency] = words else {
        return None;
    };
    let amount = amount(&balance.text)?;
    let amount = match mark.text.as_str() {
        "H" => amount,
        "S" => -amount,
        _ => return None,
    };
    Some(Money {
        currency: currency.text.clone(),
        amount,
    })
}

/// Where the table's columns start, from its head.
struct Columns {
    booking_date: f64,
    /// Until 2023 only.
    value_date: Option<f64>,
    text: f64,
    money_out: f64,
    money_in: f64,
    currency: String,
}

/// The head of the table from October 2023.
const NEW_HEAD: &[&str] = &[
    "Datum",
    "Erläuterung",
    "Betrag",
    "Soll",
    "EUR",
    "Betrag",
    "Haben",
    "EUR",
];

/// The head of the table until 2023.
const OLD_HEAD: &[&str] = &[
    "Bu.Tag",
    "Wert",
    "Wir",
    "haben",
    "für",
    "Sie",
    "gebucht",
    "Belastung",
    "in",
    "EUR",
    "Gutschrift",
    "in",
    "EUR",
];

impl Columns {
    /// The columns, if `row` is the table's head.
    fn of(row: &Row, layout: &Layout) -> Option<Columns> {
        let words: Vec<&str> = row.words.iter().map(|w| w.text.as_str()).collect();
        let x = |at: usize| row.words[at].x0;
        match layout {
            Layout::New if words == NEW_HEAD => Some(Columns {
                booking_date: x(0),
                value_date: None,
                text: x(1),
                money_out: x(2),
                money_in: x(5),
                currency: words[4].to_string(),
            }),
            Layout::Old(_) if words == OLD_HEAD => Some(Columns {
                booking_date: x(0),
                value_date: Some(x(1)),
                text: x(2),
                money_out: x(7),
                money_in: x(10),
                currency: words[9].to_string(),
            }),
            _ => None,
        }
    }

    /// A balance of the layout from October 2023: the amount `words` end
    /// with, in the table's currency.
    fn balance(&self, words: &[Word]) -> Option<Money> {
        let last = words.last().filter(|word| word.x0 >= self.money_out)?;
        Some(Money {
            currency: self.currency.clone(),
            amount: amount(&last.text)?,
        })
    }

    /// Whether `row` starts the page's foot: the bank's name, left of the
    /// descriptions, which may name the bank too.
    fn is_foot(&self, row: &Row, text: &str) -> bool {
        text.to_uppercase().starts_with("DEUTSCHE KREDITBANK")
            && row.words[0].x0 < self.text - SLACK
    }

    /// What `row` is, by where its words stand in the columns.
    fn kind_of(&self, row: &Row, layout: &Layout) -> Kind {
        let at = |word: &Word, x: f64| (word.x0 - x).abs() <= SLACK;
        let Some(first) = row.words.first() else {
            return Kind::Unknown;
        };
        if at(first, self.text) {
            let in_money = |word: &Word| word.x0 >= self.money_out && amount(&word.text).is_some();
            if row.words.iter().any(in_money) {
                return Kind::Unknown;
            }
            return Kind::More(row.text());
        }
        if !at(first, self.booking_date) {
            return Kind::Unknown;
        }
        let [_, middle @ .., money] = row.words.as_slice() else {
            return Kind::Unknown;
        };
        if money.x0 < self.money_out || middle.iter().any(|word| word.x0 >= self.money_out) {
            return Kind::Unknown;
        }
        let money_in = money.x0 >= self.money_in - SLACK;
        let started = match layout {
            Layout::New => self.new_start(first, middle, &money.text, money_in),
            Layout::Old(period) => {
                self.old_start(first, middle, &money.text, money_in, period.as_ref())
            }
        };
        started.map_or(Kind::Unknown, |transaction| {
            Kind::Start(Box::new(transaction))
        })
    }

    /// A transaction's first row from October 2023: "26.03.2025
    /// Zahlungseingang 40.000,00", the kind of transaction at times run
    /// into the date; money out signed, money in not.
    fn new_start(
        &self,
        first: &Word,
        middle: &[Word],
        money: &str,
        money_in: bool,
    ) -> Option<PrintedTransaction> {
        let booking_date = date(first.text.get(..10)?)?;
        let glued = &first.text[10..];
        let mut kind: Vec<&str> = Vec::new();
        if !glued.is_empty() {
            kind.push(glued);
        }
        kind.extend(middle.iter().map(|word| word.text.as_str()));
        if kind.is_empty() || money.starts_with(['-', '+']) == money_in {
            return None;
        }
        Some(PrintedTransaction {
            booking_date,
            amount: amount(money)?,
            statement_text: kind.join(" "),
            facts: Facts::default(),
        })
    }

    /// A transaction's first row until 2023: "05.04. 05.04. Kartenzahlung
    /// 34,71", the amount unsigned in the column of money out or in.
    fn old_start(
        &self,
        first: &Word,
        middle: &[Word],
        money: &str,
        money_in: bool,
        period: Option<&(i32, String)>,
    ) -> Option<PrintedTransaction> {
        let (end_year, end) = period?;
        let [value, kind @ ..] = middle else {
            return None;
        };
        if kind.is_empty() || (value.x0 - self.value_date?).abs() > SLACK {
            return None;
        }
        if money.starts_with(['-', '+']) {
            return None;
        }
        // The booking date is in the period: in the year it ends in, or
        // the one before if that is past its end.
        let mut booking_date = with_year(&first.text, *end_year)?;
        if booking_date > *end {
            booking_date = with_year(&first.text, end_year - 1)?;
        }
        let value_date = value_date(&value.text, &booking_date)?;
        let amount = amount(money)?;
        let kind: Vec<&str> = kind.iter().map(|word| word.text.as_str()).collect();
        Some(PrintedTransaction {
            booking_date,
            amount: if money_in { amount } else { -amount },
            statement_text: kind.join(" "),
            facts: Facts {
                value_date: Some(value_date),
                ..Facts::default()
            },
        })
    }
}

/// "05.04." in `year`, as `YYYY-MM-DD`.
fn with_year(day: &str, year: i32) -> Option<String> {
    if day.len() != 6 || !day.ends_with('.') {
        return None;
    }
    date(&format!("{day}{year}"))
}

/// A value date without its year, "01.01.", next to `booking_date`: in
/// its year, or the one after or before across the turn of a year.
fn value_date(day: &str, booking_date: &str) -> Option<String> {
    let year: i32 = booking_date[..4].parse().ok()?;
    let month = |date: &str| date[5..7].to_string();
    let same = with_year(day, year)?;
    let year = match (month(booking_date).as_str(), month(&same).as_str()) {
        ("12", "01") => year + 1,
        ("01", "12") => year - 1,
        _ => return Some(same),
    };
    with_year(day, year)
}

/// What a row of the table is.
enum Kind {
    /// The first row of a transaction.
    Start(Box<PrintedTransaction>),
    /// The transaction's description going on.
    More(String),
    /// Anything else, where only transactions can be.
    Unknown,
}

/// When a card was used, after its description: "2023-09-30T00:23", or
/// until 2023 "SVWZ+2022-04-03Debitk.35".
static USED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[ +])(\d{4}-\d\d-\d\d)(?:T\d\d:\d\d|Debitk)").expect("a valid pattern")
});

/// A card payment in another currency: "Original 31,73 USD 1 Euro=1,05555560
/// USD Einsatzentgelt 0,66 EUR", until 2023 at times without some of the
/// spaces, the fee missing in the oldest. Matched in the lines run together,
/// as a line may break off anywhere in it, even within a number.
static ORIGINAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"Original ?(\d[\d.]*,\d\d) ?([A-Z]{3}) ?1 ?Euro=(\d+),(\d+) ?([A-Z]{3})(?: ?Einsatzentgelt ?(\d[\d.]*,\d\d) ?EUR)?",
    )
    .expect("a valid pattern")
});

/// Picks out of a transaction's text what it says reliably: the kind of
/// transaction, its first line without a date that follows; a settlement's
/// value date, where the table has no column for it; for a card
/// payment, when the card was used, and in another currency, the amount
/// there, the rate and DKB's fee.
fn pick_out(transaction: &mut PrintedTransaction) {
    let text = &transaction.statement_text;
    let first = text.lines().next().unwrap_or_default();
    let kind: Vec<&str> = first
        .split(' ')
        .take_while(|word| !word.starts_with(|c: char| c.is_ascii_digit()))
        .collect();
    let facts = &mut transaction.facts;
    facts.kind = Some(kind.join(" "));
    // A settlement from October 2023: "Abrechnung 29.09.2023 / Wert:
    // 01.10.2023".
    if let Some((_, value)) = first.split_once(" / Wert: ")
        && let Some(value_date) = date(value)
    {
        facts.value_date = Some(value_date);
    }
    if !first.starts_with("Kartenzahlung") {
        return;
    }
    let lines: Vec<&str> = text.lines().skip(1).collect();
    facts.date_of_use = USED
        .captures(&lines.join(" "))
        .map(|found| found[1].to_string());
    if let Some(found) = ORIGINAL.captures(&lines.concat())
        && found[2] == found[5]
        && let Some(original) = amount(&found[1])
    {
        facts.original = Some(Money {
            currency: found[2].to_string(),
            amount: original,
        });
        facts.exchange_rate = in_euros(&format!("{}.{}", &found[3], &found[4]));
        facts.card_fee = found.get(6).and_then(|fee| amount(fee.as_str()));
    }
}

/// How many significant digits a rate turned around keeps: far more than
/// any amount needs, the rate as printed staying in the statement text.
const RATE_DIGITS: i32 = 10;

/// DKB's rate, printed as the other currency for one euro ("1.05555560"),
/// turned around into euros for one of the other ("0.9473683812"), as
/// every rate is kept.
fn in_euros(printed: &str) -> Option<String> {
    let printed: f64 = printed.parse().ok()?;
    if printed <= 0.0 {
        return None;
    }
    let rate = 1.0 / printed;
    let decimals = (RATE_DIGITS - 1 - rate.log10().floor() as i32).max(0) as usize;
    let rate = format!("{rate:.decimals$}");
    let rate = rate.trim_end_matches('0').trim_end_matches('.');
    Some(rate.to_string())
}
