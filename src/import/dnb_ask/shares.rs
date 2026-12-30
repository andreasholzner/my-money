//! The ASK's shares booked from VPS's documents and DNB's payslips (US-55),
//! from 2025 on, as KMyMoney booked them up to 2024: a lot of the employee
//! share program is salary from the employer of its amount on the ASK's
//! cash account, and a buy of its shares for that amount on the depot;
//! shares bought are a buy paid from the cash account; a dividend is a
//! distribution of the company on the cash account. A dividend that VPS's
//! notice and DNB's payslip both print is booked once.
//!
//! Each booking stays as it is while the documents say the same, so what
//! the owner set on it stays too; one they no longer say is taken out.

use std::collections::HashMap;

use my_money_types::Money;
use sqlx::SqliteConnection;

use super::super::depot_booking::{self, DepotBooking, Importer, Made, Trade, UnitsFrom};
use super::super::dnb_funds::Shares;
use super::super::securities;
use super::FactRow;
use crate::history::LAST_DAY;

/// The legal forms a company's name ends with, which its name as the
/// employer leaves out: KMyMoney's payee of the salary is "Bouvet", the
/// company "Bouvet ASA".
const LEGAL_FORMS: [&str; 2] = ["ASA", "AS"];

/// Shares that came into the depot or paid out, as the documents print
/// them, each once.
struct Printed {
    kind: Shares,
    isin: String,
    day: String,
    units: i64,
    amount: i64,
}

/// Books the shares the facts `facts` print after the history on `depot`
/// and its cash account `cash`, if a document names one, in place of those
/// booked before that they no longer print.
pub(super) async fn book(
    tx: &mut SqliteConnection,
    facts: &[FactRow],
    depot: i64,
    currency: &str,
    cash: Option<i64>,
) -> anyhow::Result<()> {
    // The company's name by ISIN: the longest printed, as DNB's payslip of
    // 2026 prints "BOUVET" for VPS's "BOUVET ASA".
    let mut names: HashMap<String, String> = HashMap::new();
    for fact in facts {
        if let (Some(isin), Some(name)) = (&fact.isin, &fact.fund) {
            let known = names.entry(isin.clone()).or_default();
            if name.len() > known.len() {
                *known = name.clone();
            }
        }
    }
    let mut securities: HashMap<String, i64> = HashMap::new();
    for isin in names.keys() {
        let name = &names[isin];
        let id = securities::find_or_make(tx, depot, name, Some(isin), currency).await?;
        securities.insert(isin.clone(), id);
    }

    let mut wanted: Vec<DepotBooking> = Vec::new();
    for printed in once_each(facts) {
        let security = securities[&printed.isin];
        let company = company(&names[&printed.isin]);
        let bought = || {
            DepotBooking::Made(Made {
                day: printed.day.clone(),
                payee: None,
                leg: cash.map(|cash| (cash, -printed.amount)),
                trade: Some(Trade {
                    depot,
                    security,
                    kind: "buy",
                    units: printed.units,
                    money: Money {
                        amount: printed.amount,
                        currency: currency.to_string(),
                    },
                    units_from: UnitsFrom::Printed,
                }),
            })
        };
        match printed.kind {
            Shares::Lot => {
                if let Some(cash) = cash {
                    wanted.push(DepotBooking::Made(Made {
                        day: printed.day.clone(),
                        payee: Some(employer(&company)),
                        leg: Some((cash, printed.amount)),
                        trade: None,
                    }));
                }
                wanted.push(bought());
            }
            Shares::Buy => wanted.push(bought()),
            Shares::Dividend => wanted.push(DepotBooking::Made(Made {
                day: printed.day.clone(),
                payee: Some(company),
                leg: cash.map(|cash| (cash, printed.amount)),
                trade: Some(Trade {
                    depot,
                    security,
                    kind: "dividend",
                    units: 0,
                    money: Money {
                        amount: printed.amount,
                        currency: currency.to_string(),
                    },
                    units_from: UnitsFrom::None,
                }),
            })),
        }
    }

    depot_booking::keep(tx, Importer::Vps, &wanted).await?;

    Ok(())
}

/// The lots, buys and dividends after the history the facts print, each
/// once: one printed on several documents, as a dividend is on VPS's notice
/// and DNB's payslip, is booked as often as the document printing it most
/// often has it. In the order of their days.
fn once_each(facts: &[FactRow]) -> Vec<Printed> {
    type Key = (&'static str, String, String, i64, i64);
    let mut counted: HashMap<(i64, Key), usize> = HashMap::new();
    let mut order: Vec<Key> = Vec::new();
    for fact in facts {
        let (Some(kind), Some(isin), Some(day), Some(units), Some(amount)) = (
            Shares::from_code(&fact.kind),
            &fact.isin,
            &fact.day,
            fact.units,
            fact.amount,
        ) else {
            continue;
        };
        if day.as_str() <= LAST_DAY {
            continue;
        }
        let key = (kind.code(), isin.clone(), day.clone(), units, amount);
        if !order.contains(&key) {
            order.push(key.clone());
        }
        *counted.entry((fact.document_id, key)).or_default() += 1;
    }
    let mut printed = Vec::new();
    for key in order {
        let times = counted
            .iter()
            .filter(|((_, counted), _)| *counted == key)
            .map(|(_, times)| *times)
            .max()
            .unwrap_or_default();
        for _ in 0..times {
            printed.push(Printed {
                kind: Shares::from_code(key.0).expect("a kind of shares"),
                isin: key.1.clone(),
                day: key.2.clone(),
                units: key.3,
                amount: key.4,
            });
        }
    }
    printed.sort_by(|a, b| a.day.cmp(&b.day));
    printed
}

/// A company's name as printed, "BOUVET ASA", written as a name: "Bouvet
/// ASA", its legal form as it is.
fn company(printed: &str) -> String {
    printed
        .split_whitespace()
        .map(|word| {
            if LEGAL_FORMS.contains(&word.to_uppercase().as_str()) {
                return word.to_uppercase();
            }
            let mut letters = word.chars();
            match letters.next() {
                Some(first) => first
                    .to_uppercase()
                    .chain(letters.flat_map(char::to_lowercase))
                    .collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The company as the employer paying the salary: its name without its
/// legal form.
fn employer(company: &str) -> String {
    let words: Vec<&str> = company.split_whitespace().collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() && LEGAL_FORMS.contains(last) => rest.join(" "),
        _ => company.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_company_is_named_as_a_name_and_as_the_employer_without_its_legal_form() {
        assert_eq!(company("BOUVET ASA"), "Bouvet ASA");
        assert_eq!(company("Bouvet ASA"), "Bouvet ASA");
        assert_eq!(employer(&company("BOUVET ASA")), "Bouvet");
        assert_eq!(employer("Bouvet"), "Bouvet");
    }
}
