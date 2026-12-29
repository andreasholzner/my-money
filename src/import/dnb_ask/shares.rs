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

use std::collections::{HashMap, HashSet};

use sqlx::SqliteConnection;

use super::super::dnb_funds::Shares;
use super::{FactRow, new_security, security};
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

/// A transaction to book: on its day, with its payee, its legs on the cash
/// account and its trade on the depot.
struct Booking {
    key: String,
    day: String,
    payee: Option<String>,
    leg: Option<(i64, i64)>,
    trade: Option<Trade>,
}

struct Trade {
    security: i64,
    kind: &'static str,
    units: i64,
    amount: i64,
    units_from: &'static str,
}

/// Books the shares the facts `facts` print after the history on `depot`
/// and its cash account `cash`, if a document names one, in place of those
/// booked before that they no longer print; and keeps the prices they
/// print.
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
        let id = match security(tx, depot, name, Some(isin)).await? {
            Some(id) => id,
            None => new_security(tx, name, Some(isin), currency).await?,
        };
        securities.insert(isin.clone(), id);
    }

    let mut wanted: Vec<Booking> = Vec::new();
    let mut times: HashMap<String, usize> = HashMap::new();
    let mut key = |what: String| {
        let nth = times.entry(what.clone()).or_default();
        *nth += 1;
        format!("{what} #{nth}")
    };
    let cash_key = cash.map_or("none".to_string(), |cash| cash.to_string());
    for printed in once_each(facts) {
        let security = securities[&printed.isin];
        let company = company(&names[&printed.isin]);
        let what = format!(
            "{} {} {} {} {} security {security} cash {cash_key}",
            printed.kind.code(),
            printed.isin,
            printed.day,
            printed.units,
            printed.amount
        );
        let bought = |key: String| Booking {
            key,
            day: printed.day.clone(),
            payee: None,
            leg: cash.map(|cash| (cash, -printed.amount)),
            trade: Some(Trade {
                security,
                kind: "buy",
                units: printed.units,
                amount: printed.amount,
                units_from: "notice",
            }),
        };
        match printed.kind {
            Shares::Lot => {
                if let Some(cash) = cash {
                    wanted.push(Booking {
                        key: key(format!("salary of {what}")),
                        day: printed.day.clone(),
                        payee: Some(employer(&company)),
                        leg: Some((cash, printed.amount)),
                        trade: None,
                    });
                }
                wanted.push(bought(key(what)));
            }
            Shares::Buy => wanted.push(bought(key(what))),
            Shares::Dividend => wanted.push(Booking {
                key: key(what),
                day: printed.day.clone(),
                payee: Some(company),
                leg: cash.map(|cash| (cash, printed.amount)),
                trade: Some(Trade {
                    security,
                    kind: "dividend",
                    units: 0,
                    amount: printed.amount,
                    units_from: "none",
                }),
            }),
        }
    }

    // Those booked before that the documents no longer print go.
    let booked: Vec<(i64, String)> = sqlx::query_as("SELECT txn_id, key FROM share_booking")
        .fetch_all(&mut *tx)
        .await?;
    let keys: HashSet<&str> = wanted.iter().map(|booking| booking.key.as_str()).collect();
    let gone: Vec<i64> = booked
        .iter()
        .filter(|(_, key)| !keys.contains(key.as_str()))
        .map(|(txn, _)| *txn)
        .collect();
    let ids = serde_json::to_string(&gone)?;
    sqlx::query("DELETE FROM trade WHERE txn_id IN (SELECT value FROM json_each(?))")
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM leg WHERE txn_id IN (SELECT value FROM json_each(?))")
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
    crate::split::drop_parts(&mut *tx, &gone).await?;
    sqlx::query("DELETE FROM txn WHERE id IN (SELECT value FROM json_each(?))")
        .bind(&ids)
        .execute(&mut *tx)
        .await?;

    let kept: HashSet<&str> = booked.iter().map(|(_, key)| key.as_str()).collect();
    let mut payees = crate::payee::by_key(&mut *tx).await?;
    for booking in wanted.iter().filter(|b| !kept.contains(b.key.as_str())) {
        let payee = match &booking.payee {
            Some(name) => Some(match payees.get(&crate::payee::key(name)) {
                Some(&id) => id,
                None => {
                    let id: i64 =
                        sqlx::query_scalar("INSERT INTO payee (name) VALUES (?) RETURNING id")
                            .bind(name)
                            .fetch_one(&mut *tx)
                            .await?;
                    payees.insert(crate::payee::key(name), id);
                    id
                }
            }),
            None => None,
        };
        let txn: i64 = sqlx::query_scalar(
            "INSERT INTO txn (date, payee_id, payee_derived) VALUES (?, ?, ?) RETURNING id",
        )
        .bind(&booking.day)
        .bind(payee)
        .bind(payee.is_some())
        .fetch_one(&mut *tx)
        .await?;
        if let Some((account, amount)) = booking.leg {
            sqlx::query(
                "INSERT INTO leg (txn_id, account_id, amount, source) VALUES (?, ?, ?, 'notice')",
            )
            .bind(txn)
            .bind(account)
            .bind(amount)
            .execute(&mut *tx)
            .await?;
        }
        if let Some(trade) = &booking.trade {
            sqlx::query(
                "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, currency, \
                                    units_from) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(txn)
            .bind(depot)
            .bind(trade.security)
            .bind(trade.kind)
            .bind(trade.units)
            .bind(trade.amount)
            .bind(currency)
            .bind(trade.units_from)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("INSERT INTO share_booking (txn_id, key) VALUES (?, ?)")
            .bind(txn)
            .bind(&booking.key)
            .execute(&mut *tx)
            .await?;
    }

    // The prices of the lots, the buys and the year-end statements.
    for fact in facts {
        let (Some(isin), Some(day), Some(numerator), Some(denominator)) =
            (&fact.isin, &fact.day, fact.numerator, fact.denominator)
        else {
            continue;
        };
        let Some(&security) = securities.get(isin) else {
            continue;
        };
        if day.as_str() <= LAST_DAY || numerator <= 0 {
            continue;
        }
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator, source) \
             VALUES (?, ?, ?, ?, ?, 'receipt') ON CONFLICT DO NOTHING",
        )
        .bind(security)
        .bind(day)
        .bind(currency)
        .bind(numerator)
        .bind(denominator)
        .execute(&mut *tx)
        .await?;
    }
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
