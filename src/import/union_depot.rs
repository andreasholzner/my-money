//! The UnionDepot of the Riester contract from 2025 on (US-56, ADR-0013),
//! booked from Union Investment's yearly statements
//! ([`super::union_statements`]). None of the contract's money passes
//! through the owner's bank accounts, so it has a cash account of its own
//! beside the depot, without statements, made by the import: a depot fee
//! is a sale of units into it and the fee out of it as spending; an
//! allowance comes into it as income and buys its units, the load in their
//! cost. It is back at 0,00 at the end of each Abrechnung.
//!
//! The units each statement carries over, holds at the end of its
//! Abrechnung and in its Depotauszug are checked against the depot, and
//! what differs is listed among the things to do, as is the cash account
//! where it is not back at 0,00 ([`mismatches`]). The Depotauszug's prices
//! are kept as the funds' prices on its day.
//!
//! All of it is worked out anew at each change, from the statements in the
//! archive, which are read once; the bookings stay as they are while their
//! statements say the same, with what the owner set on them.

use std::collections::{BTreeMap, HashMap, HashSet};

use my_money_types::{DepotMismatch, Mismatched, Money};
use sqlx::SqliteConnection;

use super::depot_mismatch::{self, Listed};
use super::keyed::{self, Booking as Keyed, Table, Trade};
use super::read_once::{self, DocumentReader};
use super::securities;
use super::union_statements::{self, Booking, Fact, READER};
use crate::archive::{self, Placed};
use crate::history::LAST_DAY;
use crate::ledger::Ledger;
use crate::recognition::Bank;

/// Who a depot fee is paid to.
const FEE_PAYEE: &str = "Union Investment";
/// Who pays the state allowance: the Zentrale Zulagenstelle für
/// Altersvermögen.
const ALLOWANCE_PAYEE: &str = "Zentrale Zulagenstelle für Altersvermögen";
/// What the depot's cash account is named after the depot's name.
const CASH_ACCOUNT_SUFFIX: &str = "Verrechnungskonto";

/// Brings the UnionDepots in line with their statements in the archive, at
/// the end of each change, once the statements are imported.
pub(super) async fn catch_up(ledger: &Ledger) -> anyhow::Result<()> {
    let placed = archive::filed(ledger).await?;
    let documents: Vec<&Placed> = placed
        .iter()
        .filter(|placed| placed.document.bank.as_deref() == Some(Bank::UnionInvestment.name()))
        .collect();
    read_once::read::<Reader>(ledger, &documents).await?;
    let filed: Vec<(i64, Option<i64>)> = documents
        .iter()
        .map(|placed| (placed.document.id, placed.account()))
        .collect();
    let mut tx = ledger.pool().begin().await?;
    book(&mut tx, &filed).await?;
    tx.commit().await?;
    Ok(())
}

/// The reader of Union Investment's yearly statements, read from their
/// lines.
struct Reader;

impl DocumentReader for Reader {
    type Fact = Fact;
    const NAME: &'static str = READER;
    const WHAT: &'static str = "a yearly statement of Union Investment's";

    fn read(pdf: &[u8], _: Option<&str>) -> Option<Vec<Fact>> {
        let lines = crate::recognition::lines_of(pdf)?;
        union_statements::read(&lines.iter().map(String::as_str).collect::<Vec<_>>())
    }

    async fn keep(tx: &mut SqliteConnection, document: i64, fact: Fact) -> sqlx::Result<()> {
        let row = match fact {
            Fact::Booked {
                booking,
                fund,
                day,
                units,
                amount,
                fee,
            } => FactRow {
                kind: booking.code().to_string(),
                fund: Some(fund.name),
                isin: fund.isin,
                day,
                units: Some(units),
                amount: Some(amount),
                fee: Some(fee),
                ..FactRow::default()
            },
            Fact::Held { fund, day, units } => FactRow {
                kind: "held".to_string(),
                fund: Some(fund.name),
                isin: fund.isin,
                day,
                units: Some(units),
                ..FactRow::default()
            },
            Fact::Price {
                fund,
                day,
                numerator,
                denominator,
            } => FactRow {
                kind: "price".to_string(),
                fund: Some(fund.name),
                isin: fund.isin,
                day,
                numerator: Some(numerator),
                denominator: Some(denominator),
                ..FactRow::default()
            },
            Fact::Settled { day } => FactRow {
                kind: "settled".to_string(),
                day,
                ..FactRow::default()
            },
        };
        sqlx::query(
            "INSERT INTO union_fact (document_id, kind, fund, isin, day, units, amount, fee, \
                                     numerator, denominator) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(document)
        .bind(row.kind)
        .bind(row.fund)
        .bind(row.isin)
        .bind(row.day)
        .bind(row.units)
        .bind(row.amount)
        .bind(row.fee)
        .bind(row.numerator)
        .bind(row.denominator)
        .execute(&mut *tx)
        .await?;
        Ok(())
    }
}

/// A fact as kept.
#[derive(sqlx::FromRow, Clone, Default)]
struct FactRow {
    document_id: i64,
    kind: String,
    fund: Option<String>,
    isin: Option<String>,
    day: String,
    units: Option<i64>,
    amount: Option<i64>,
    fee: Option<i64>,
    numerator: Option<i64>,
    denominator: Option<i64>,
}

/// The facts of the statements `documents` read by the current reader,
/// in the order read.
async fn facts_of(tx: &mut SqliteConnection, documents: &[i64]) -> anyhow::Result<Vec<FactRow>> {
    Ok(sqlx::query_as(
        "SELECT union_fact.document_id, kind, fund, isin, day, units, amount, fee, numerator, \
                denominator \
         FROM union_fact JOIN depot_document_read USING (document_id) \
         WHERE reader = ? AND union_fact.document_id IN (SELECT value FROM json_each(?)) \
         ORDER BY union_fact.document_id, union_fact.rowid",
    )
    .bind(READER)
    .bind(serde_json::to_string(documents)?)
    .fetch_all(&mut *tx)
    .await?)
}

/// The statements among `facts` whose Abrechnung is imported: those
/// holding units after the history, of 2025 on.
fn imported(facts: &[FactRow]) -> HashSet<i64> {
    facts
        .iter()
        .filter(|fact| fact.kind == "held" && fact.day.as_str() > LAST_DAY)
        .map(|fact| fact.document_id)
        .collect()
}

/// A UnionDepot of the ledger, with what its bookings need.
struct Depot {
    name: String,
    currency: String,
    cash_account: Option<i64>,
}

/// Books the Abrechnungen from 2025 on of the statements `filed` (each
/// with the account it is filed under) on their depots, in place of those
/// booked before that they no longer print; keeps the Depotauszug's
/// prices; and lists the units the depots do not hold as the statements
/// say.
async fn book(tx: &mut SqliteConnection, filed: &[(i64, Option<i64>)]) -> anyhow::Result<()> {
    depot_mismatch::clear(tx, Bank::UnionInvestment).await?;
    let mut depots: HashMap<i64, Depot> = sqlx::query_as::<_, (i64, String, String, Option<i64>)>(
        "SELECT id, name, currency, cash_account_id FROM account WHERE depot",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(id, name, currency, cash_account)| {
        (
            id,
            Depot {
                name,
                currency,
                cash_account,
            },
        )
    })
    .collect();
    let depot_of: HashMap<i64, i64> = filed
        .iter()
        .filter_map(|&(document, account)| Some((document, account?)))
        .filter(|(_, account)| depots.contains_key(account))
        .collect();
    let ids: Vec<i64> = depot_of.keys().copied().collect();
    let facts = facts_of(tx, &ids).await?;
    let imported = imported(&facts);
    let facts: Vec<&FactRow> = facts
        .iter()
        .filter(|fact| imported.contains(&fact.document_id))
        .collect();

    // The securities the facts name, by depot and fund.
    let mut securities: HashMap<(i64, String), Option<i64>> = HashMap::new();
    let mut wanted: Vec<Keyed> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for fact in &facts {
        let Some(booking) = Booking::of_code(&fact.kind) else {
            continue;
        };
        let (Some(fund), Some(units), Some(amount), Some(fee)) =
            (&fact.fund, fact.units, fact.amount, fact.fee)
        else {
            continue;
        };
        // A booking up to 2024 the history holds, though a statement of
        // 2025 printed it.
        if fact.day.as_str() <= LAST_DAY {
            continue;
        }
        let depot_id = depot_of[&fact.document_id];
        let day = &fact.day;
        // A booking once, however many copies of its statement there are.
        let printed_once = format!(
            "{} {fund} {day} units {units} amount {amount} fee {fee} depot {depot_id}",
            fact.kind
        );
        if !seen.insert(printed_once.clone()) {
            continue;
        }
        let security = match securities.get(&(depot_id, fund.clone())) {
            Some(Some(id)) => *id,
            _ => {
                let depot = &depots[&depot_id];
                let id = securities::find_or_make(
                    tx,
                    depot_id,
                    fund,
                    fact.isin.as_deref(),
                    &depot.currency,
                )
                .await?;
                securities.insert((depot_id, fund.clone()), Some(id));
                id
            }
        };
        let cash = cash_account(tx, depot_id, depots.get_mut(&depot_id).expect("a depot")).await?;
        let currency = depots[&depot_id].currency.clone();
        let key = |what: &str| format!("{printed_once} {what} security {security} cash {cash}");
        let trade = |kind, units, traded| Trade {
            depot: depot_id,
            security,
            kind,
            units,
            amount: traded,
            currency: currency.clone(),
            // The statement prints the units, as a notice does.
            units_from: "notice",
        };
        match booking {
            Booking::Fee => {
                wanted.push(Keyed {
                    key: key("sale"),
                    day: day.clone(),
                    payee: None,
                    leg: Some((cash, amount)),
                    trade: Some(trade("sell", -units, -amount)),
                });
                wanted.push(Keyed {
                    key: key("fee"),
                    day: day.clone(),
                    payee: Some(FEE_PAYEE.to_string()),
                    leg: Some((cash, -fee)),
                    trade: None,
                });
            }
            Booking::Allowance | Booking::Payment => {
                if booking == Booking::Allowance {
                    wanted.push(Keyed {
                        key: key("allowance"),
                        day: day.clone(),
                        payee: Some(ALLOWANCE_PAYEE.to_string()),
                        leg: Some((cash, amount)),
                        trade: None,
                    });
                }
                wanted.push(Keyed {
                    key: key("buy"),
                    day: day.clone(),
                    payee: None,
                    leg: Some((cash, -amount)),
                    trade: Some(trade("buy", units, amount)),
                });
            }
        }
    }
    keyed::keep(tx, Table::Union, &wanted).await?;

    // The Depotauszug's prices, of the funds the ledger has: as a document
    // of the depot's own other than its cash account's statements, as DNB's
    // receipts are, taken out with them at each change by DNB's step, which
    // runs before this one.
    for fact in facts.iter().filter(|fact| fact.kind == "price") {
        let (Some(fund), Some(numerator), Some(denominator)) =
            (&fact.fund, fact.numerator, fact.denominator)
        else {
            continue;
        };
        let depot_id = depot_of[&fact.document_id];
        let Some(security) = security_of(tx, &mut securities, depot_id, fund, fact).await? else {
            continue;
        };
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator, source) \
             VALUES (?, ?, ?, ?, ?, 'receipt') ON CONFLICT DO NOTHING",
        )
        .bind(security)
        .bind(&fact.day)
        .bind(&depots[&depot_id].currency)
        .bind(numerator)
        .bind(denominator)
        .execute(&mut *tx)
        .await?;
    }

    // The units each statement says the depot holds on a day, against what
    // it holds then: each fund it lists, and each security the depot holds
    // that it does not list.
    let mut statements: BTreeMap<(i64, String), Vec<&FactRow>> = BTreeMap::new();
    for fact in facts.iter().filter(|fact| fact.kind == "held") {
        statements
            .entry((fact.document_id, fact.day.clone()))
            .or_default()
            .push(fact);
    }
    for ((document, day), facts) in statements {
        let depot = depot_of[&document];
        let mut listed = Vec::new();
        for fact in facts {
            let (Some(fund), Some(printed)) = (&fact.fund, fact.units) else {
                continue;
            };
            listed.push(Listed {
                name: fund.clone(),
                printed,
                security: security_of(tx, &mut securities, depot, fund, fact).await?,
            });
        }
        depot_mismatch::list_held(tx, document, depot, &day, &listed).await?;
    }
    Ok(())
}

/// The security of the fund `fund` the fact `fact` names on the depot
/// `depot`, as found before or now; `None` if the ledger has none.
async fn security_of(
    tx: &mut SqliteConnection,
    securities: &mut HashMap<(i64, String), Option<i64>>,
    depot: i64,
    fund: &str,
    fact: &FactRow,
) -> sqlx::Result<Option<i64>> {
    if let Some(&found) = securities.get(&(depot, fund.to_string())) {
        return Ok(found);
    }
    let found = securities::find(tx, depot, fund, fact.isin.as_deref()).await?;
    securities.insert((depot, fund.to_string()), found);
    Ok(found)
}

/// The cash account of the depot `depot`: made, if it has none, as one
/// without statements named after it.
async fn cash_account(
    tx: &mut SqliteConnection,
    id: i64,
    depot: &mut Depot,
) -> anyhow::Result<i64> {
    if let Some(cash) = depot.cash_account {
        return Ok(cash);
    }
    let taken: Vec<String> = sqlx::query_scalar("SELECT name FROM account")
        .fetch_all(&mut *tx)
        .await?;
    let base = format!("{} {CASH_ACCOUNT_SUFFIX}", depot.name);
    let name = (1..)
        .map(|n| match n {
            1 => base.clone(),
            n => format!("{base} {n}"),
        })
        .find(|name| !taken.contains(name))
        .expect("a free name");
    let cash: i64 = sqlx::query_scalar(
        "INSERT INTO account (name, currency, bank, closed, depot, loan, without_statements) \
         VALUES (?, ?, ?, 0, 0, 0, 1) RETURNING id",
    )
    .bind(name)
    .bind(&depot.currency)
    .bind(Bank::UnionInvestment.name())
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE account SET cash_account_id = ? WHERE id = ?")
        .bind(cash)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    depot.cash_account = Some(cash);
    Ok(cash)
}

/// The UnionDepots' cash accounts that are not back at 0,00 at the end of
/// an Abrechnung from 2025 on, by statement.
pub(super) async fn mismatches(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>> {
    let placed = archive::filed(ledger).await?;
    let filed: HashMap<i64, i64> = placed
        .iter()
        .filter(|placed| placed.document.bank.as_deref() == Some(Bank::UnionInvestment.name()))
        .filter_map(|placed| Some((placed.document.id, placed.account()?)))
        .collect();
    let settled: Vec<(i64, String)> = sqlx::query_as(
        "SELECT union_fact.document_id, day FROM union_fact \
         JOIN depot_document_read USING (document_id) \
         WHERE reader = ? AND kind = 'settled' AND day > ? ORDER BY document_id, day",
    )
    .bind(READER)
    .bind(LAST_DAY)
    .fetch_all(ledger.pool())
    .await?;
    let mut found = Vec::new();
    for (document, day) in settled {
        let Some(&depot) = filed.get(&document) else {
            continue;
        };
        let cash: Option<(String, String, i64)> = sqlx::query_as(
            "SELECT cash.name, cash.currency, \
                    (SELECT coalesce(sum(leg.amount), 0) \
                     FROM leg JOIN txn ON txn.id = leg.txn_id \
                     WHERE leg.account_id = cash.id AND coalesce(leg.date, txn.date) <= ?) \
             FROM account AS depot JOIN account AS cash ON cash.id = depot.cash_account_id \
             WHERE depot.id = ?",
        )
        .bind(&day)
        .bind(depot)
        .fetch_optional(ledger.pool())
        .await?;
        let Some((account, currency, booked)) = cash else {
            continue;
        };
        if booked != 0 {
            found.push(DepotMismatch {
                document,
                day,
                what: Mismatched::Cash {
                    account,
                    printed: Money {
                        amount: 0,
                        currency: currency.clone(),
                    },
                    booked: Money {
                        amount: booked,
                        currency,
                    },
                },
            });
        }
    }
    Ok(found)
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests;
