//! The check of Union Investment's yearly statements of the history
//! against KMyMoney (US-56), run on the notebook: the bookings of the
//! statements up to 2024, which the app does not import, as the history
//! from KMyMoney holds them, each compared with KMyMoney's trades of its
//! fund, and the units each statement says are held with KMyMoney's on its
//! day. What differs is named in a local report; nothing is sent or kept.
//!
//! KMyMoney dates a booking by the day its money moved, a few days after
//! the day of its price that the statement prints, and puts a buy's load
//! in a category of its own, a few cents up or down: a booking pairs with
//! a trade of its fund and units up to [`DAYS_APART`] days later, and what
//! was paid for a buy is the money its transaction moved.

use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::Context;

use crate::convert::{money_text, units_text};
use crate::history::{History, LAST_DAY, TradeKind};
use crate::import::{UnionBooking, UnionFact};

/// How many days after the day of its price KMyMoney may date a booking.
const DAYS_APART: i64 = 7;

/// A yearly statement of the owner's folder, as read.
#[derive(Debug, Clone)]
pub struct Document {
    /// Where it is, to name it.
    pub file: String,
    pub facts: Vec<UnionFact>,
}

/// What the check found.
#[derive(Debug, Default, PartialEq)]
pub struct Check {
    /// How many bookings and holdings agree with KMyMoney.
    pub agreeing: usize,
    /// What differs, each in a line, by day.
    pub differences: Vec<String>,
    /// The yearly statements that could not be read in full.
    pub not_read: Vec<String>,
}

/// Union Investment's yearly statements among the PDFs `pdfs`; those that
/// cannot be read in full are named.
pub fn read(pdfs: &[PathBuf]) -> anyhow::Result<(Vec<Document>, Vec<String>)> {
    let mut documents = Vec::new();
    let mut not_read = Vec::new();
    for path in pdfs {
        let pdf = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let file = path.display().to_string();
        match crate::import::union_facts(&pdf) {
            None => {}
            Some(None) => not_read.push(file),
            Some(Some(facts)) => documents.push(Document { file, facts }),
        }
    }
    Ok((documents, not_read))
}

/// The security of KMyMoney's whose name is the printed one's, or its
/// first words, as KMyMoney's "UniGlobal" is "UniGlobal Vorsorge".
fn security_of(history: &History, printed: &str) -> Option<usize> {
    let printed = printed.to_lowercase();
    history.securities.iter().position(|security| {
        let name = security.name.to_lowercase();
        printed == name || printed.starts_with(&format!("{name} "))
    })
}

/// The days from `from` to `to`, both `YYYY-MM-DD`.
fn days_between(from: &str, to: &str) -> Option<i64> {
    let from = crate::missing::day(from).ok()?;
    let to = crate::missing::day(to).ok()?;
    Some((to - from).whole_days())
}

/// A trade of KMyMoney's: its day, security, kind, units and the money
/// paid or received for it.
struct Traded {
    day: String,
    security: usize,
    kind: TradeKind,
    units: i64,
    amount: i64,
}

/// Compares the facts of up to the history's last day of the yearly
/// `documents` with KMyMoney's trades of `history`. A booking or holding
/// printed on several statements counts once.
pub fn check(history: &History, documents: &[Document]) -> Check {
    let mut found = Check::default();
    let mut differences: Vec<(String, String)> = Vec::new();
    let mut trades: Vec<Traded> = history
        .transactions
        .iter()
        .flat_map(|transaction| {
            let moved: i64 = transaction.legs.iter().map(|leg| leg.amount).sum();
            transaction.trades.iter().map(move |trade| Traded {
                day: transaction.date.clone(),
                security: trade.security,
                kind: trade.kind,
                units: trade.units,
                // What the money moved, the load in it; a sale for the fee
                // moves none.
                amount: if moved == 0 { trade.amount } else { moved }.abs(),
            })
        })
        .collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut securities: BTreeSet<usize> = BTreeSet::new();
    let mut first_day: Option<String> = None;
    for document in documents {
        for fact in &document.facts {
            match fact {
                UnionFact::Booked {
                    booking,
                    fund,
                    day,
                    units,
                    amount,
                    fee,
                } if day.as_str() <= LAST_DAY => {
                    if !seen.insert(format!("{fact:?}")) {
                        continue;
                    }
                    first_day = first_day.min(Some(day.clone())).or(Some(day.clone()));
                    let name = &fund.name;
                    let what = match booking {
                        UnionBooking::Fee => format!(
                            "sale of {} units for the fee of {}",
                            units_text(*units),
                            money_text(*fee)
                        ),
                        UnionBooking::Allowance => format!(
                            "allowance of {} buying {} units",
                            money_text(*amount),
                            units_text(*units)
                        ),
                        UnionBooking::Payment => format!(
                            "payment of {} buying {} units",
                            money_text(*amount),
                            units_text(*units)
                        ),
                    };
                    let Some(security) = security_of(history, name) else {
                        differences.push((
                            day.clone(),
                            format!("{day} {name}: {what}: KMyMoney has no such security"),
                        ));
                        continue;
                    };
                    securities.insert(security);
                    let (kind, units) = match booking {
                        UnionBooking::Fee => (TradeKind::Sell, -units),
                        UnionBooking::Allowance | UnionBooking::Payment => (TradeKind::Buy, *units),
                    };
                    // KMyMoney's trade of the fund and units, the nearest
                    // after the day first.
                    let paired = trades
                        .iter()
                        .enumerate()
                        .filter(|(_, trade)| {
                            trade.security == security && trade.kind == kind && trade.units == units
                        })
                        .filter_map(|(at, trade)| {
                            let apart = days_between(day, &trade.day)?;
                            (0..=DAYS_APART).contains(&apart).then_some((apart, at))
                        })
                        .min();
                    match paired {
                        Some((_, at)) => {
                            let trade = trades.remove(at);
                            if trade.amount == *amount {
                                found.agreeing += 1;
                            } else {
                                differences.push((
                                    day.clone(),
                                    format!(
                                        "{day} {name}: {what}: KMyMoney has {} on {} ({})",
                                        money_text(trade.amount),
                                        trade.day,
                                        document.file
                                    ),
                                ));
                            }
                        }
                        None => differences.push((
                            day.clone(),
                            format!(
                                "{day} {name}: {what} is not in KMyMoney ({})",
                                document.file
                            ),
                        )),
                    }
                }
                UnionFact::Held { fund, day, units } if day.as_str() <= LAST_DAY => {
                    if !seen.insert(format!("held {} {day} {units}", fund.name)) {
                        continue;
                    }
                    let name = &fund.name;
                    let Some(security) = security_of(history, name) else {
                        if *units != 0 {
                            differences.push((
                                day.clone(),
                                format!("{day} {name}: KMyMoney has no such security"),
                            ));
                        }
                        continue;
                    };
                    let held: i64 = history
                        .transactions
                        .iter()
                        .filter(|transaction| transaction.date <= *day)
                        .flat_map(|transaction| &transaction.trades)
                        .filter(|trade| trade.security == security)
                        .map(|trade| trade.units)
                        .sum();
                    if held == *units {
                        found.agreeing += 1;
                    } else {
                        differences.push((
                            day.clone(),
                            format!(
                                "{day} {name}: {} units held, KMyMoney has {} ({})",
                                units_text(*units),
                                units_text(held),
                                document.file
                            ),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    // KMyMoney's trades of the funds the statements print, from the year of
    // their first booking on, that no statement prints.
    if let Some(first) = first_day {
        let year = format!("{}-01-01", &first[..4]);
        for trade in trades {
            let what = match trade.kind {
                TradeKind::Buy => format!(
                    "buy of {} units for {}",
                    units_text(trade.units),
                    money_text(trade.amount)
                ),
                TradeKind::Sell => format!(
                    "sale of {} units for {}",
                    units_text(-trade.units),
                    money_text(trade.amount)
                ),
                _ => continue,
            };
            if securities.contains(&trade.security)
                && trade.day >= year
                && trade.day.as_str() <= LAST_DAY
            {
                let name = &history.securities[trade.security].name;
                differences.push((
                    trade.day.clone(),
                    format!("{} {name}: KMyMoney's {what} is on no statement", trade.day),
                ));
            }
        }
    }
    differences.sort();
    found.differences = differences.into_iter().map(|(_, line)| line).collect();
    found
}

/// The check as the owner reads it.
pub fn report(check: &Check) -> String {
    let mut text = String::new();
    for file in &check.not_read {
        text.push_str(&format!("not read in full: {file}\n"));
    }
    for line in &check.differences {
        text.push_str(&format!("{line}\n"));
    }
    text.push_str(&format!(
        "{} bookings and holdings agree with KMyMoney, {} differ.\n",
        check.agreeing,
        check.differences.len()
    ));
    text
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;
    use crate::history::{Leg, Security, Trade, Transaction};

    const UNIT: i64 = 1_000_000;

    /// The sample `name`'s facts, two years earlier: of 2024 and 2023
    /// for the statement of 2026, the allowance's.
    fn of_two_years_before(name: &str) -> Document {
        let text = std::fs::read_to_string(format!("testdata/documents/{name}.txt"))
            .unwrap()
            .replace("2024", "2022")
            .replace("2025", "2023")
            .replace("2026", "2024");
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        Document {
            file: format!("{name}.pdf"),
            facts: crate::import::union_statement_facts(&lines)
                .unwrap()
                .unwrap(),
        }
    }

    /// A trade of KMyMoney's of `units` on `date`, the money `moved` on an
    /// account in its transaction.
    fn traded(date: &str, kind: TradeKind, units: i64, amount: i64, moved: i64) -> Transaction {
        Transaction {
            date: date.into(),
            payee: None,
            legs: if moved == 0 {
                vec![]
            } else {
                vec![Leg {
                    account: 0,
                    amount: moved,
                    statement_text: None,
                }]
            },
            splits: vec![],
            trades: vec![Trade {
                depot: 1,
                security: 0,
                kind,
                units,
                amount,
                currency: "EUR".into(),
            }],
            opening: false,
        }
    }

    fn history(transactions: Vec<Transaction>) -> History {
        History {
            securities: vec![Security {
                name: "Beispiel Global".into(),
                symbol: Some("BEISPIEL".into()),
                currency: "EUR".into(),
            }],
            transactions,
            ..History::default()
        }
    }

    fn documents() -> Vec<Document> {
        ["union-year-end-fee", "union-year-end-allowance"]
            .map(of_two_years_before)
            .to_vec()
    }

    /// KMyMoney's history as the statements of 2023 and 2024 have it: the
    /// fees booked on the day after, the allowance's load in a category of
    /// its own.
    fn as_kmymoney_has_it() -> Vec<Transaction> {
        vec![
            traded(
                "2022-06-10",
                TradeKind::Buy,
                100 * UNIT,
                30_000_00,
                -30_000_00,
            ),
            traded("2023-12-24", TradeKind::Sell, -30_000, -9_00, 0),
            traded("2024-05-20", TradeKind::Buy, 484_000, 142_86, -150_00),
            traded("2024-12-24", TradeKind::Sell, -28_000, -9_00, 0),
        ]
    }

    #[test]
    fn bookings_and_holdings_that_agree_with_kmymoney_are_counted() {
        let check = check(&history(as_kmymoney_has_it()), &documents());
        assert_eq!(check.differences, Vec::<String>::new());
        // The fee, the allowance, the fee; the units carried over into
        // 2023, held at the end of each Abrechnung and in each
        // Depotauszug, those of 2023's end once.
        assert_eq!(check.agreeing, 3 + 5);
    }

    #[test]
    fn what_differs_is_named() {
        let mut transactions = as_kmymoney_has_it();
        // Another amount than the statement's, and an allowance not booked.
        transactions[1] = traded("2023-12-24", TradeKind::Sell, -30_000, -8_86, 0);
        transactions.remove(2);
        transactions.push(traded("2024-03-01", TradeKind::Sell, -1_000, -3_00, 0));
        let check = check(&history(transactions), &documents());
        assert_eq!(
            check.differences,
            [
                "2023-12-22 Beispiel Global Vorsorge: sale of 0.03 units for the fee of 9.00: \
                 KMyMoney has 8.86 on 2023-12-24 (union-year-end-fee.pdf)",
                "2024-03-01 Beispiel Global: KMyMoney's sale of 0.001 units for 3.00 is on no \
                 statement",
                "2024-05-15 Beispiel Global Vorsorge: allowance of 150.00 buying 0.484 units is \
                 not in KMyMoney (union-year-end-allowance.pdf)",
                "2024-12-24 Beispiel Global Vorsorge: 100.426 units held, KMyMoney has 99.941 \
                 (union-year-end-allowance.pdf)",
                "2024-12-31 Beispiel Global Vorsorge: 100.426 units held, KMyMoney has 99.941 \
                 (union-year-end-allowance.pdf)",
            ]
        );
    }

    #[test]
    fn statements_after_the_history_are_not_compared() {
        let text =
            std::fs::read_to_string("testdata/documents/union-year-end-allowance.txt").unwrap();
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let document = Document {
            file: "2026.pdf".into(),
            facts: crate::import::union_statement_facts(&lines)
                .unwrap()
                .unwrap(),
        };
        assert_eq!(check(&history(vec![]), &[document]), Check::default());
    }
}
