//! The statements of the small senders (US-63): BHW's, Bank of Scotland's,
//! ATB's, Wüstenrot's and Postbank's, read for the check against KMyMoney.
//! The app files them (US-89) and imports only BHW's (US-81): the others
//! are of banks the owner no longer uses.
//!
//! Each prints one table under a head of its own. Where it has a column for
//! money out and one for money in, an amount is told by the column whose
//! right edge it stands nearer to; ATB names the side in a column of its
//! own ("Haben", "Soll"), and Postbank prints the sign after the amount.

use std::sync::LazyLock;

use my_money_types::{Facts, ImportProblem, Money};
use regex::Regex;

use super::layout::{Row, Word};
use super::{PrintedTransaction, Reading, StatementRead};
use crate::recognition::{amount, date};

/// The readers and their versions.
pub const BHW: &str = "bhw-1";
pub const BANK_OF_SCOTLAND: &str = "bank-of-scotland-1";
pub const ATB: &str = "atb-1";
pub const WUESTENROT: &str = "wuestenrot-1";
pub const POSTBANK: &str = "postbank-1";

/// A day as these statements print it: "31.12.2021", "31.12.21" or
/// "08.02.", at the start of a word that may go on.
static DAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d\d)\.(\d\d)\.(\d{4}|\d\d)?").expect("a valid regex"));

/// What `rows` say, if they are a statement of one of the small senders.
pub fn read(rows: &[Row]) -> Option<Reading> {
    let texts: Vec<String> = rows.iter().map(Row::text).collect();
    let has = |start: &str| texts.iter().any(|t| t.starts_with(start));
    let contains = |part: &str| texts.iter().any(|t| t.contains(part));
    let (importer, result): (&'static str, _) =
        if has("BHW Bausparkasse AG") && contains("Saldovortrag") {
            (BHW, bhw(rows, &texts))
        } else if contains("Bank of Scotland") && has("Buchungstag Wertstellung Beschreibung") {
            (BANK_OF_SCOTLAND, bank_of_scotland(rows, &texts))
        } else if has("Kontobewegungen") && contains("Amsterdam Trade Bank") {
            (ATB, atb(rows, &texts))
        } else if contains("Wüstenrot Bausparkasse AG") && has("Buchungsvorgang Datum") {
            (WUESTENROT, wuestenrot(rows))
        } else if has("Buch Wert PN-Nummer") {
            (POSTBANK, postbank(rows, &texts))
        } else {
            return None;
        };
    Some(Reading { importer, result })
}

/// What `rows` say, if they are a statement of BHW's, the only one of the
/// small senders whose statements are imported (US-81).
pub fn read_bhw(rows: &[Row]) -> Option<Reading> {
    read(rows).filter(|reading| reading.importer == BHW)
}

/// Where a table's money goes: the right edges of its column of money out
/// and of its column of money in.
#[derive(Clone, Copy)]
struct Sides {
    out: f64,
    into: f64,
}

impl Sides {
    /// From the head's words naming the two columns: the right edge of the
    /// last word of each name.
    fn of(row: &Row, out: &str, into: &str) -> Option<Sides> {
        let edge = |name: &str| {
            let at = row.words.iter().position(|w| w.text == name)?;
            // "Lastschrift in €": the name goes on to the currency.
            let last = row.words[at..]
                .iter()
                .take(3)
                .take_while(|w| w.text == name || w.text == "in" || is_currency(&w.text))
                .last()?;
            Some(last.x1)
        };
        Some(Sides {
            out: edge(out)?,
            into: edge(into)?,
        })
    }

    /// The amount on `words` that stands in one of the two columns, signed
    /// by the column it stands in.
    fn amount(&self, words: &[Word]) -> Option<i64> {
        let leftmost = self.out.min(self.into) - 90.0;
        words.iter().rev().find_map(|w| {
            if w.x1 < leftmost {
                return None;
            }
            let value = amount(&w.text).filter(|_| !w.text.starts_with(['-', '+']))?;
            let out = (w.x1 - self.out).abs() < (w.x1 - self.into).abs();
            Some(if out { -value } else { value })
        })
    }
}

fn is_currency(text: &str) -> bool {
    matches!(text, "€" | "EUR")
}

/// The words of `row` left of `x`, as text.
fn left_of(words: &[Word], x: f64) -> String {
    words
        .iter()
        .filter(|w| w.x1 < x)
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `DD.MM.YYYY`, `DD.MM.YY` (this century) or `DD.MM.` in `year`, at the
/// start of `text`, as `YYYY-MM-DD`; and what follows it.
fn day(text: &str, year: Option<i32>) -> Option<(String, &str)> {
    let found = DAY.captures(text)?;
    let year = match found.get(3).map(|m| m.as_str()) {
        Some(y) if y.len() == 4 => y.parse().ok()?,
        Some(y) => 2000 + y.parse::<i32>().ok()?,
        None => year?,
    };
    let rest = &text[found.get(0)?.end()..];
    Some((date(&format!("{}.{}.{year}", &found[1], &found[2]))?, rest))
}

/// The first amount after `label` on any of `texts`, unsigned.
fn after_label(texts: &[String], label: &str) -> Option<i64> {
    texts.iter().find_map(|text| {
        let rest = text.split(label).nth(1)?;
        rest.split_whitespace().find_map(amount)
    })
}

fn euros(
    number: Option<i64>,
    opening: i64,
    closing: i64,
    mut transactions: Vec<PrintedTransaction>,
) -> StatementRead {
    transactions.retain(|t| t.amount != 0);
    let money = |amount| Money {
        currency: "EUR".into(),
        amount,
    };
    StatementRead {
        number,
        opening: money(opening),
        closing: money(closing),
        transactions,
        holdings: Vec::new(),
    }
}

/// Appends a row of a transaction's description to the last one read.
fn go_on(transactions: &mut [PrintedTransaction], line: String) {
    if let Some(transaction) = transactions.last_mut()
        && !line.is_empty()
    {
        transaction.statement_text.push('\n');
        transaction.statement_text.push_str(&line);
    }
}

/// BHW's yearly statement of a Bausparvertrag: under "Wertstellung *
/// Buchungstext Lastschrift in € Gutschrift in €" a row for each booking,
/// "29.01.21 Einzahlung durch Lastschrifteinzug 100,00", from "Saldovortrag",
/// the opening balance, to "Kontostand per 31.12.2021", the closing one. A
/// cancelled booking is marked "S" in the column after the date.
fn bhw(rows: &[Row], texts: &[String]) -> Result<StatementRead, ImportProblem> {
    let mut sides = None;
    let (mut opening, mut closing) = (None, None);
    let mut transactions = Vec::new();
    for (row, text) in rows.iter().zip(texts) {
        if text.starts_with("Wertstellung") && text.contains("Gutschrift") {
            sides = Some(Sides::of(row, "Lastschrift", "Gutschrift").ok_or(ImportProblem::Layout)?);
            continue;
        }
        let Some(sides) = sides else { continue };
        let money = sides.amount(&row.words);
        let shown = left_of(&row.words, sides.out.min(sides.into) - 90.0);
        if text.starts_with("Kontostand per") {
            closing = money;
            break;
        }
        let Some((booking_date, _)) = day(text, None) else {
            continue;
        };
        let described = shown
            .split_once(' ')
            .map(|(_, rest)| rest.trim_start_matches("S ").to_string())
            .unwrap_or_default();
        let amount = money.ok_or_else(|| ImportProblem::Line(text.clone()))?;
        if described.starts_with("Saldovortrag") {
            opening = Some(amount);
            continue;
        }
        transactions.push(PrintedTransaction {
            booking_date,
            amount,
            statement_text: described,
            facts: Facts::default(),
        });
    }
    let (Some(opening), Some(closing)) = (opening, closing) else {
        return Err(ImportProblem::Layout);
    };
    Ok(euros(None, opening, closing, transactions))
}

/// Bank of Scotland's yearly statement of its Tagesgeld account: "Alter
/// Saldo:" and "Neuer Saldo:" in the box beside the address, and under
/// "Buchungstag Wertstellung Beschreibung Belastungen Gutschriften" a row
/// for each booking with both dates, run together until 2012
/// ("19.02.201023.02.2010Einzug"), up to "Gesamtsummen".
fn bank_of_scotland(rows: &[Row], texts: &[String]) -> Result<StatementRead, ImportProblem> {
    let opening = after_label(texts, "Alter Saldo:").ok_or(ImportProblem::Layout)?;
    let closing = after_label(texts, "Neuer Saldo:").ok_or(ImportProblem::Layout)?;
    let mut sides = None;
    let mut transactions = Vec::new();
    for (row, text) in rows.iter().zip(texts) {
        if text.starts_with("Buchungstag Wertstellung Beschreibung") {
            sides =
                Some(Sides::of(row, "Belastungen", "Gutschriften").ok_or(ImportProblem::Layout)?);
            continue;
        }
        let Some(sides) = sides else { continue };
        if text.starts_with("Gesamtsummen") {
            break;
        }
        let shown = left_of(&row.words, sides.out.min(sides.into) - 50.0);
        let Some((booking_date, rest)) = day(&shown, None) else {
            go_on(&mut transactions, shown);
            continue;
        };
        let (value_date, described) =
            day(rest.trim_start(), None).ok_or_else(|| ImportProblem::Line(text.clone()))?;
        let described = described.trim_start().to_string();
        let amount = sides
            .amount(&row.words)
            .ok_or_else(|| ImportProblem::Line(text.clone()))?;
        transactions.push(PrintedTransaction {
            booking_date,
            amount,
            statement_text: described,
            facts: Facts {
                value_date: Some(value_date),
                ..Facts::default()
            },
        });
    }
    Ok(euros(None, opening, closing, transactions))
}

/// ATB's list of an account's transactions ("Kontobewegungen"), the newest
/// first: "Anfangssaldo" and "Endsaldo" beside the period, and under
/// "Buchungsdatum Valutadatum Art Verwendungszweck Betrag Kontostand" a row
/// for each booking, its side named in the column "Art", "Haben" or "Soll",
/// with the balance after it.
fn atb(rows: &[Row], texts: &[String]) -> Result<StatementRead, ImportProblem> {
    let opening = after_label(texts, "Anfangssaldo").ok_or(ImportProblem::Layout)?;
    let closing = after_label(texts, "Endsaldo").ok_or(ImportProblem::Layout)?;
    let mut balance_at = None;
    let mut transactions = Vec::new();
    for (row, text) in rows.iter().zip(texts) {
        if text.starts_with("Buchungsdatum Valutadatum Art") {
            balance_at = row
                .words
                .iter()
                .find(|w| w.text == "Kontostand")
                .map(|w| w.x0);
            continue;
        }
        let Some(balance_at) = balance_at else {
            continue;
        };
        let words: Vec<Word> = row
            .words
            .iter()
            .filter(|w| w.x1 < balance_at)
            .cloned()
            .collect();
        let Some((booking_date, _)) = day(text, None) else {
            if text.starts_with("Spareinlagen") {
                break;
            }
            go_on(&mut transactions, left_of(&words, balance_at - 60.0));
            continue;
        };
        let value_date = words
            .get(1)
            .and_then(|w| day(&w.text, None))
            .map(|(d, _)| d);
        let side = words.get(2).map(|w| w.text.as_str());
        let value = words
            .iter()
            .skip(3)
            .rev()
            .find_map(|w| amount(&w.text))
            .ok_or_else(|| ImportProblem::Line(text.clone()))?;
        let amount = match side {
            Some("Haben") => value,
            Some("Soll") => -value,
            _ => return Err(ImportProblem::Line(text.clone())),
        };
        transactions.push(PrintedTransaction {
            booking_date,
            amount,
            statement_text: words[3..]
                .iter()
                .filter(|w| crate::recognition::amount(&w.text).is_none() && !is_currency(&w.text))
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            facts: Facts {
                value_date,
                ..Facts::default()
            },
        });
    }
    transactions.reverse();
    Ok(euros(None, opening, closing, transactions))
}

/// Wüstenrot's yearly statement of a Bausparvertrag, on one of the pages of
/// its yearly letter: under "Buchungsvorgang Datum Lastschriften EUR
/// Gutschriften EUR" a row for each booking, its date in the column
/// "Datum", from "Guthaben", the opening balance, to "Ihr Guthaben", the
/// closing one.
fn wuestenrot(rows: &[Row]) -> Result<StatementRead, ImportProblem> {
    // Where the descriptions start: left of them, the letters of a code
    // printed upright along the page's edge.
    let mut columns: Option<(f64, f64, Sides)> = None;
    let (mut opening, mut closing) = (None, None);
    let mut transactions = Vec::new();
    for row in rows {
        let text = row.text();
        if text.starts_with("Buchungsvorgang Datum") {
            let dated = row.words.iter().find(|w| w.text == "Datum").map(|w| w.x0);
            let sides = Sides::of(row, "Lastschriften", "Gutschriften");
            columns = dated
                .zip(sides)
                .map(|(dated, sides)| (row.words[0].x0, dated, sides));
            continue;
        }
        let Some((left, dated, sides)) = columns else {
            continue;
        };
        let row = &Row {
            page: row.page,
            words: row
                .words
                .iter()
                .filter(|w| w.x0 >= left - 3.0)
                .cloned()
                .collect(),
        };
        let text = row.text();
        let words: Vec<&Word> = row.words.iter().filter(|w| w.x0 >= dated - 60.0).collect();
        let Some(at) = words
            .iter()
            .position(|w| (w.x0 - dated).abs() < 40.0 && day(&w.text, None).is_some())
        else {
            continue;
        };
        let (booking_date, _) = day(&words[at].text, None).expect("a day");
        let described = left_of(&row.words, words[at].x0);
        let amount = sides
            .amount(&row.words)
            .ok_or_else(|| ImportProblem::Line(text.clone()))?;
        if described == "Ihr Guthaben" {
            closing = Some(amount);
            break;
        }
        if described == "Guthaben" && opening.is_none() && transactions.is_empty() {
            opening = Some(amount);
            continue;
        }
        transactions.push(PrintedTransaction {
            booking_date,
            amount,
            statement_text: described,
            facts: Facts::default(),
        });
    }
    let (Some(opening), Some(closing)) = (opening, closing) else {
        return Err(ImportProblem::Layout);
    };
    Ok(euros(None, opening, closing, transactions))
}

/// Postbank's statement of its Girokonto: "Alter Kontostand Euro 1.234,56 +"
/// and "Neuer Kontostand Euro 2.134,56 +" beside the address, and under "Buch
/// Wert PN-Nummer Vorgang/Buchungsinformation Umsatz in EUR" a row for each
/// booking, "08.02. 08.02. 3913 Lastschrift 100,00 -", its sign after its
/// amount; the dates are of the year it is dated in ("Datum 08.02.2007"),
/// or of the year before for a month after its own.
fn postbank(rows: &[Row], texts: &[String]) -> Result<StatementRead, ImportProblem> {
    let balance = |label: &str| {
        texts.iter().find_map(|text| {
            let rest = text.split(label).nth(1)?;
            let words: Vec<&str> = rest.split_whitespace().collect();
            let at = words.iter().position(|w| amount(w).is_some())?;
            signed(amount(words[at])?, words.get(at + 1)?)
        })
    };
    let opening = balance("Alter Kontostand").ok_or(ImportProblem::Layout)?;
    let closing = balance("Neuer Kontostand").ok_or(ImportProblem::Layout)?;
    let issued = texts
        .iter()
        .find_map(|t| {
            t.split("Datum ")
                .nth(1)?
                .split_whitespace()
                .next()
                .and_then(date)
        })
        .ok_or(ImportProblem::Layout)?;
    let (issued_year, issued_month): (i32, u8) = (
        issued[..4].parse().map_err(|_| ImportProblem::Layout)?,
        issued[5..7].parse().map_err(|_| ImportProblem::Layout)?,
    );
    let year_of = |text: &str| -> Option<i32> {
        let month: u8 = text.get(3..5)?.parse().ok()?;
        Some(if month > issued_month {
            issued_year - 1
        } else {
            issued_year
        })
    };
    let number = texts.iter().find_map(|t| {
        let rest = t.split("Auszug ").nth(1)?;
        rest.split_whitespace().next()?.parse().ok()
    });
    let mut left: Option<f64> = None;
    let mut on_page = false;
    let mut page = 0;
    let mut transactions = Vec::new();
    for (row, text) in rows.iter().zip(texts) {
        if row.page != page {
            page = row.page;
            on_page = false;
        }
        if text.starts_with("Buch Wert PN-Nummer") {
            left = row.words.iter().find(|w| w.text == "Umsatz").map(|w| w.x0);
            on_page = true;
            continue;
        }
        let (Some(money_at), true) = (left, on_page) else {
            continue;
        };
        let first = &row.words[0];
        let started = (first.x0 < 70.0)
            .then(|| year_of(&first.text).and_then(|year| day(&first.text, Some(year))))
            .flatten()
            .filter(|(_, rest)| rest.is_empty());
        let money = row.words.windows(2).find_map(|pair| {
            let [number, sign] = pair else { return None };
            (number.x0 >= money_at - 50.0)
                .then(|| signed(amount(&number.text)?, &sign.text))
                .flatten()
        });
        match (started, money) {
            (Some((booking_date, _)), Some(amount)) => {
                let value_date = row
                    .words
                    .get(1)
                    .and_then(|w| day(&w.text, year_of(&w.text)))
                    .map(|(d, _)| d);
                let described: Vec<&str> = row.words[2..]
                    .iter()
                    .filter(|w| w.x1 < money_at - 50.0)
                    .map(|w| w.text.as_str())
                    .collect();
                transactions.push(PrintedTransaction {
                    booking_date,
                    amount,
                    statement_text: described.join(" "),
                    facts: Facts {
                        value_date,
                        ..Facts::default()
                    },
                });
            }
            (None, None) if first.x0 > 140.0 => go_on(&mut transactions, text.clone()),
            // The page's foot.
            (None, None) if text.starts_with("Postbank") => on_page = false,
            // The settlement of the quarter, "Abschlusssaldo per 31.12.06
            // Haben 1.000,00 Euro", within the table.
            (None, None) => {}
            _ => return Err(ImportProblem::Line(text.clone())),
        }
    }
    Ok(euros(number, opening, closing, transactions))
}

/// `value` signed by "+" or "-" after it.
fn signed(value: i64, sign: &str) -> Option<i64> {
    match sign {
        "+" => Some(value),
        "-" => Some(-value),
        _ => None,
    }
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;
    use crate::test_app::sample;

    /// What the reader named `importer` reads of the sample `name`.
    fn read_in_full(name: &str, importer: &str) -> StatementRead {
        let rows = crate::import::layout::rows(&sample(name)).unwrap();
        let reading = read(&rows).expect("a statement of a small sender");
        assert_eq!(reading.importer, importer);
        let read = reading.result.expect("read in full");
        assert_eq!(read.difference(), 0, "{name} adds up");
        read
    }

    fn amounts(read: &StatementRead) -> Vec<i64> {
        read.transactions.iter().map(|t| t.amount).collect()
    }

    #[test]
    fn bhw_tells_money_out_from_money_in_by_its_column() {
        let read = read_in_full("bhw-2021", BHW);

        assert_eq!(read.opening.amount, 1_234_56);
        assert_eq!(read.closing.amount, 1_346_90);
        // A cancelled booking, marked "S", is money out.
        assert_eq!(amounts(&read), [100_00, 100_00, -100_00, 12_34]);
        assert_eq!(read.transactions[0].booking_date, "2021-01-29");
        assert_eq!(
            read.transactions[2].statement_text,
            "Einzahlung durch Lastschrifteinzug"
        );
    }

    #[test]
    fn bank_of_scotland_is_read_with_its_dates_run_together_or_not() {
        let read = read_in_full("bos-2013", BANK_OF_SCOTLAND);

        assert_eq!(read.opening.amount, 1_000_00);
        assert_eq!(read.closing.amount, 1_012_34);
        assert_eq!(amounts(&read), [500_00, -500_00, 12_34]);
        let deposit = &read.transactions[0];
        assert_eq!(deposit.booking_date, "2013-02-19");
        assert_eq!(deposit.facts.value_date.as_deref(), Some("2013-02-23"));
        assert_eq!(
            deposit.statement_text,
            "Einzug Referenzkonto\nÜbertrag Tagesgeld"
        );

        let read = read_in_full("bos-2015", BANK_OF_SCOTLAND);
        assert_eq!(amounts(&read), [-2_00, 9_66]);
        assert_eq!(read.transactions[0].booking_date, "2015-08-18");
    }

    #[test]
    fn atb_names_the_side_and_lists_the_newest_first() {
        let read = read_in_full("atb-transactions", ATB);

        assert_eq!(read.opening.amount, 2_000_00);
        assert_eq!(read.closing.amount, 2_007_53);
        assert_eq!(amounts(&read), [-1_00, 2_00, 6_53]);
        assert_eq!(read.transactions[0].booking_date, "2018-06-15");
        assert_eq!(
            read.transactions[1].statement_text,
            "Max Mustermann\nDE34500105170123456789\n9001-123456-100"
        );
    }

    #[test]
    fn wuestenrot_is_read_from_the_dates_column() {
        let read = read_in_full("wuestenrot", WUESTENROT);

        assert_eq!(read.opening.amount, 1_000_00);
        assert_eq!(read.closing.amount, 1_326_77);
        assert_eq!(amounts(&read), [-12_00, 338_77]);
        assert_eq!(read.transactions[1].booking_date, "2019-12-31");
        assert_eq!(
            read.transactions[1].statement_text,
            "Zinsen für Sparguthaben"
        );
    }

    #[test]
    fn postbank_signs_each_amount_after_it_and_dates_it_by_the_statement() {
        let read = read_in_full("postbank", POSTBANK);

        assert_eq!(read.number, Some(2));
        assert_eq!(read.opening.amount, 1_234_56);
        assert_eq!(read.closing.amount, 2_134_56);
        assert_eq!(amounts(&read), [-100_00, 1_000_00]);
        assert_eq!(read.transactions[0].booking_date, "2007-01-11");
    }

    #[test]
    fn days_are_read_with_their_year_long_short_or_given() {
        assert_eq!(day("31.12.2021", None), Some(("2021-12-31".into(), "")));
        assert_eq!(day("31.12.21", None), Some(("2021-12-31".into(), "")));
        assert_eq!(day("08.02.", Some(2007)), Some(("2007-02-08".into(), "")));
        assert_eq!(
            day("19.02.201023.02.2010Einzug", None),
            Some(("2010-02-19".into(), "23.02.2010Einzug"))
        );
        assert_eq!(day("08.02.", None), None);
    }
}
