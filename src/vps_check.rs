//! The check of VPS's documents of the history against KMyMoney (US-55),
//! run on the notebook: the lots, buys and dividends of the documents of
//! up to 2024, which the app does not import, as the history from KMyMoney
//! holds them, each compared with KMyMoney's trades of its security, and
//! the shares each document says are held with KMyMoney's units on its
//! day. What differs is named in a local report; nothing is sent or kept.

use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::Context;

use crate::convert::{money_text, units_text};
use crate::history::{History, LAST_DAY, TradeKind};
use crate::import::{DnbFact, Shares};

/// A VPS document of the owner's folder, as read.
#[derive(Debug, Clone)]
pub struct Document {
    /// Where it is, to name it.
    pub file: String,
    pub facts: Vec<DnbFact>,
}

/// What the check found.
#[derive(Debug, Default, PartialEq)]
pub struct Check {
    /// How many lots and buys, dividends and holdings agree with KMyMoney.
    pub agreeing: usize,
    /// What differs, each in a line, by day.
    pub differences: Vec<String>,
    /// VPS's documents that could not be read in full.
    pub not_read: Vec<String>,
}

/// VPS's documents among the PDFs `pdfs`; those that cannot be read in
/// full are named.
pub fn read(pdfs: &[PathBuf]) -> anyhow::Result<(Vec<Document>, Vec<String>)> {
    let mut documents = Vec::new();
    let mut not_read = Vec::new();
    for path in pdfs {
        let pdf = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let file = path.display().to_string();
        match crate::import::vps_facts(&pdf) {
            None => {}
            Some(None) => not_read.push(file),
            Some(Some(facts)) => documents.push(Document { file, facts }),
        }
    }
    Ok((documents, not_read))
}

/// The security of KMyMoney's whose name is the printed one's, or its
/// first words, as KMyMoney's "Bouvet" is VPS's "BOUVET ASA".
fn security_of(history: &History, printed: &str) -> Option<usize> {
    let printed = printed.to_lowercase();
    history.securities.iter().position(|security| {
        let name = security.name.to_lowercase();
        printed == name || printed.starts_with(&format!("{name} "))
    })
}

/// Compares the facts of up to the history's last day of VPS's
/// `documents` with KMyMoney's trades of `history`. A lot or buy printed
/// on several documents counts once, as does a dividend.
pub fn check(history: &History, documents: &[Document]) -> Check {
    let mut found = Check::default();
    let mut differences: Vec<(String, String)> = Vec::new();
    // KMyMoney's trades: day, security, kind, units, amount; each paired once.
    let mut trades: Vec<(String, usize, TradeKind, i64, i64)> = history
        .transactions
        .iter()
        .flat_map(|transaction| {
            transaction.trades.iter().map(|trade| {
                (
                    transaction.date.clone(),
                    trade.security,
                    trade.kind,
                    trade.units,
                    trade.amount,
                )
            })
        })
        .collect();
    let mut seen: BTreeSet<(String, String, String, i64, i64)> = BTreeSet::new();
    let mut securities: BTreeSet<usize> = BTreeSet::new();
    let mut first_day: Option<String> = None;
    for document in documents {
        for fact in &document.facts {
            match fact {
                DnbFact::Shares {
                    kind,
                    name,
                    isin,
                    day,
                    units,
                    amount,
                    ..
                } if day.as_str() <= LAST_DAY => {
                    if !seen.insert((
                        kind.code().into(),
                        isin.clone(),
                        day.clone(),
                        *units,
                        *amount,
                    )) {
                        continue;
                    }
                    first_day = first_day.min(Some(day.clone())).or(Some(day.clone()));
                    let what = match kind {
                        Shares::Lot => format!(
                            "lot of {} shares for {}",
                            units_text(*units),
                            money_text(*amount)
                        ),
                        Shares::Buy => format!(
                            "buy of {} shares for {}",
                            units_text(*units),
                            money_text(*amount)
                        ),
                        Shares::Dividend => format!("dividend of {}", money_text(*amount)),
                    };
                    let Some(security) = security_of(history, name) else {
                        differences.push((
                            day.clone(),
                            format!("{day} {name}: {what}: KMyMoney has no such security"),
                        ));
                        continue;
                    };
                    securities.insert(security);
                    let wanted = |trade: &(String, usize, TradeKind, i64, i64)| {
                        trade.0 == *day
                            && trade.1 == security
                            && match kind {
                                Shares::Lot | Shares::Buy => {
                                    trade.2 == TradeKind::Buy
                                        && trade.3 == *units
                                        && trade.4 == *amount
                                }
                                Shares::Dividend => {
                                    trade.2 == TradeKind::Dividend && trade.4 == *amount
                                }
                            }
                    };
                    match trades.iter().position(wanted) {
                        Some(at) => {
                            trades.remove(at);
                            found.agreeing += 1;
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
                DnbFact::Held {
                    fund, day, units, ..
                } if day.as_str() <= LAST_DAY => {
                    let Some(security) = security_of(history, fund) else {
                        differences.push((
                            day.clone(),
                            format!("{day} {fund}: KMyMoney has no such security"),
                        ));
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
                                "{day} {fund}: {} shares held, KMyMoney has {} ({})",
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
    // KMyMoney's lots, buys and dividends of the securities the documents
    // print, from their first day on, that no document prints.
    if let Some(first) = first_day {
        let year = format!("{}-01-01", &first[..4]);
        for (day, security, kind, units, amount) in trades {
            let what = match kind {
                TradeKind::Buy => format!(
                    "buy of {} shares for {}",
                    units_text(units),
                    money_text(amount)
                ),
                TradeKind::Dividend => format!("dividend of {}", money_text(amount)),
                _ => continue,
            };
            if securities.contains(&security) && day >= year && day.as_str() <= LAST_DAY {
                let name = &history.securities[security].name;
                differences.push((
                    day.clone(),
                    format!("{day} {name}: KMyMoney's {what} is on no document"),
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
        "{} lots, dividends and holdings agree with KMyMoney, {} differ.\n",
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
    use crate::history::{Security, Trade, Transaction};

    const UNIT: i64 = 1_000_000;

    /// The sample `name`'s facts, as of 2024.
    fn of_2024(name: &str) -> Document {
        let text = std::fs::read_to_string(format!("testdata/documents/{name}.txt"))
            .unwrap()
            .replace("2025", "2024");
        let rows: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        Document {
            file: format!("{name}.pdf"),
            facts: crate::import::dnb_vps_read(&rows).unwrap().unwrap(),
        }
    }

    fn traded(date: &str, kind: TradeKind, units: i64, amount: i64) -> Transaction {
        Transaction {
            date: date.into(),
            payee: None,
            legs: vec![],
            splits: vec![],
            trades: vec![Trade {
                depot: 0,
                security: 0,
                kind,
                units,
                amount,
                currency: "NOK".into(),
            }],
            opening: false,
        }
    }

    fn history(transactions: Vec<Transaction>) -> History {
        History {
            securities: vec![Security {
                name: "Eksempel".into(),
                symbol: None,
                currency: "NOK".into(),
            }],
            transactions,
            ..History::default()
        }
    }

    fn documents() -> Vec<Document> {
        ["dnb-vps-lot", "dnb-vps-dividend", "dnb-vps-year-end"]
            .map(of_2024)
            .to_vec()
    }

    #[test]
    fn lots_dividends_and_holdings_that_agree_with_kmymoney_are_counted() {
        let history = history(vec![
            traded("2023-12-05", TradeKind::Buy, 700 * UNIT, 30_000_00),
            traded("2024-05-20", TradeKind::Dividend, 0, 1_400_00),
            traded("2024-11-25", TradeKind::Buy, 500 * UNIT, 25_000_00),
        ]);
        let check = check(&history, &documents());
        assert_eq!(check.differences, Vec::<String>::new());
        // The lot, the dividend, the shares held after the lot and at the
        // year end.
        assert_eq!(check.agreeing, 4);
    }

    #[test]
    fn what_differs_is_named() {
        let history = history(vec![
            traded("2023-12-05", TradeKind::Buy, 700 * UNIT, 30_000_00),
            // Another amount than VPS's.
            traded("2024-11-25", TradeKind::Buy, 500 * UNIT, 24_000_00),
            traded("2024-11-22", TradeKind::Dividend, 0, 529_00),
        ]);
        let check = check(&history, &documents());
        assert_eq!(
            check.differences,
            [
                "2024-05-20 EKSEMPEL ASA: dividend of 1400.00 is not in KMyMoney (dnb-vps-dividend.pdf)",
                "2024-11-22 Eksempel: KMyMoney's dividend of 529.00 is on no document",
                "2024-11-25 EKSEMPEL ASA: lot of 500 shares for 25000.00 is not in KMyMoney (dnb-vps-lot.pdf)",
                "2024-11-25 Eksempel: KMyMoney's buy of 500 shares for 24000.00 is on no document",
            ]
        );
        assert_eq!(check.agreeing, 2);
    }

    #[test]
    fn documents_after_the_history_are_not_compared() {
        let text = std::fs::read_to_string("testdata/documents/dnb-vps-lot.txt").unwrap();
        let rows: Vec<&str> = text.lines().map(str::trim).collect();
        let document = Document {
            file: "lot.pdf".into(),
            facts: crate::import::dnb_vps_read(&rows).unwrap().unwrap(),
        };
        assert_eq!(check(&history(vec![]), &[document]), Check::default());
    }
}
