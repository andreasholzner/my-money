//! ING DiBa's Direkt-Depot from 2025 on (US-93, ADR-0013), booked from
//! ING's notices ([`super::ing_notices`]), as its cash account's last
//! statement exists only on paper: each buy and sale is a trade of its
//! security and units on the depot the notice is filed under, on its day
//! of execution, its "Endbetrag", the commission in it, on the account its
//! IBAN names, Diba Extra; income paid out is a distribution of its
//! security on that account. A trade is booked once however many copies of
//! its notice there are, and not at all once a cancellation takes its
//! order back. That account stays one without imported statements: its
//! transfers stay derived (US-80), and these bookings stand beside them.
//!
//! What a depot statement says the depot holds on its day is checked
//! against it, from the year end of the history on: what differs is listed
//! among the things to do.
//!
//! All of it is worked out anew at each change, from the documents in the
//! archive, which are read once; the bookings stay as they are while their
//! notices say the same, with what the owner set on them.

use std::collections::{BTreeMap, HashMap, HashSet};

use sqlx::SqliteConnection;

use super::ing_notices::{self, Fact, READER};
use super::keyed::{self, Booking, Table, Trade};
use crate::archive::{self, Placed};
use crate::history::LAST_DAY;
use crate::ledger::Ledger;
use crate::recognition::Bank;

/// Brings the ING DiBa depots in line with their documents in the archive,
/// at the end of each change, once the statements are imported.
pub(super) async fn catch_up(ledger: &Ledger) -> anyhow::Result<()> {
    let placed = archive::filed(ledger).await?;
    let documents: Vec<&Placed> = placed
        .iter()
        .filter(|placed| placed.document.bank.as_deref() == Some(Bank::IngDiba.name()))
        .collect();
    read_documents(ledger, &documents).await?;
    let filed: Vec<(i64, Option<i64>)> = documents
        .iter()
        .map(|placed| (placed.document.id, placed.account()))
        .collect();
    let mut tx = ledger.pool().begin().await?;
    book(&mut tx, &filed).await?;
    tx.commit().await?;
    Ok(())
}

/// Reads what ING DiBa's `documents` say of a depot, each not read by this
/// reader yet. One that cannot be read from the archive is left for the
/// next time; one of these documents that cannot be read in full says
/// nothing, and is logged.
async fn read_documents(ledger: &Ledger, documents: &[&Placed]) -> anyhow::Result<()> {
    let read: HashSet<i64> =
        sqlx::query_scalar("SELECT document_id FROM depot_document_read WHERE reader = ?")
            .bind(READER)
            .fetch_all(ledger.pool())
            .await?
            .into_iter()
            .collect();
    for placed in documents {
        let document = &placed.document;
        if read.contains(&document.id) {
            continue;
        }
        let path = ledger.archive_dir().join(&document.path);
        let pdf = match tokio::task::spawn_blocking(move || std::fs::read(path)).await? {
            Ok(pdf) => pdf,
            Err(error) => {
                tracing::error!(
                    "Reading {} from the archive failed: {error:#}",
                    document.path
                );
                continue;
            }
        };
        let facts = tokio::task::spawn_blocking(move || {
            let lines = crate::recognition::lines_of(&pdf)?;
            Some(ing_notices::read(
                &lines.iter().map(String::as_str).collect::<Vec<_>>(),
            ))
        })
        .await?;
        let facts = match facts {
            Some(Some(facts)) => facts,
            Some(None) => {
                tracing::error!(
                    "{} is a depot document of ING's that could not be read in full",
                    document.path
                );
                Vec::new()
            }
            None => Vec::new(),
        };
        let mut tx = ledger.pool().begin().await?;
        sqlx::query("DELETE FROM depot_document_read WHERE document_id = ?")
            .bind(document.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO depot_document_read (document_id, reader) VALUES (?, ?)")
            .bind(document.id)
            .bind(READER)
            .execute(&mut *tx)
            .await?;
        for fact in facts {
            insert_fact(&mut tx, document.id, fact).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

async fn insert_fact(tx: &mut SqliteConnection, document: i64, fact: Fact) -> sqlx::Result<()> {
    let row = match fact {
        Fact::Trade {
            sale,
            order,
            security,
            units,
            day,
            amount,
            iban,
        } => FactRow {
            kind: if sale { "sell" } else { "buy" }.to_string(),
            order_number: Some(order),
            isin: Some(security.isin),
            name: Some(security.name),
            currency: security.currency,
            day: Some(day),
            units: Some(units),
            amount: Some(amount),
            iban: Some(iban),
            ..FactRow::default()
        },
        Fact::Income {
            security,
            day,
            amount,
            iban,
        } => FactRow {
            kind: "income".to_string(),
            isin: Some(security.isin),
            name: Some(security.name),
            currency: security.currency,
            day: Some(day),
            amount: Some(amount),
            iban: Some(iban),
            ..FactRow::default()
        },
        Fact::Cancelled { order } => FactRow {
            kind: "cancelled".to_string(),
            order_number: Some(order),
            ..FactRow::default()
        },
        Fact::Held {
            security,
            day,
            units,
        } => FactRow {
            kind: "held".to_string(),
            isin: Some(security.isin),
            name: Some(security.name),
            currency: security.currency,
            day: Some(day),
            units: Some(units),
            ..FactRow::default()
        },
    };
    sqlx::query(
        "INSERT INTO ing_depot_fact (document_id, kind, order_number, isin, name, currency, day, \
                                     units, amount, iban) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(document)
    .bind(row.kind)
    .bind(row.order_number)
    .bind(row.isin)
    .bind(row.name)
    .bind(row.currency)
    .bind(row.day)
    .bind(row.units)
    .bind(row.amount)
    .bind(row.iban)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// A fact as kept.
#[derive(sqlx::FromRow, Clone, Default)]
struct FactRow {
    document_id: i64,
    kind: String,
    order_number: Option<String>,
    isin: Option<String>,
    name: Option<String>,
    currency: Option<String>,
    day: Option<String>,
    units: Option<i64>,
    amount: Option<i64>,
    iban: Option<String>,
}

/// A depot of the ledger, with what its bookings need.
struct Depot {
    currency: String,
    cash_account: Option<i64>,
}

/// Books the trades and income the documents `filed` (each with the
/// account it is filed under) print after the history on their depots, in
/// place of those booked before that they no longer print, and lists what
/// the depots do not hold as their statements say.
async fn book(tx: &mut SqliteConnection, filed: &[(i64, Option<i64>)]) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM depot_mismatch WHERE document_id IN (SELECT id FROM document WHERE bank = ?)",
    )
    .bind(Bank::IngDiba.name())
    .execute(&mut *tx)
    .await?;
    let depots: HashMap<i64, Depot> = sqlx::query_as::<_, (i64, String, Option<i64>)>(
        "SELECT id, currency, cash_account_id FROM account WHERE depot",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(id, currency, cash_account)| {
        (
            id,
            Depot {
                currency,
                cash_account,
            },
        )
    })
    .collect();
    // Each document's depot: the one it is filed under.
    let depot_of: HashMap<i64, i64> = filed
        .iter()
        .filter_map(|&(document, account)| Some((document, account?)))
        .filter(|(_, account)| depots.contains_key(account))
        .collect();
    let ids: Vec<i64> = depot_of.keys().copied().collect();
    let facts: Vec<FactRow> = sqlx::query_as(
        "SELECT ing_depot_fact.document_id, kind, order_number, isin, name, currency, day, units, \
                amount, iban \
         FROM ing_depot_fact JOIN depot_document_read USING (document_id) \
         WHERE reader = ? AND ing_depot_fact.document_id IN (SELECT value FROM json_each(?)) \
         ORDER BY ing_depot_fact.document_id, ing_depot_fact.rowid",
    )
    .bind(READER)
    .bind(serde_json::to_string(&ids)?)
    .fetch_all(&mut *tx)
    .await?;

    let cancelled: HashSet<&str> = facts
        .iter()
        .filter(|fact| fact.kind == "cancelled")
        .filter_map(|fact| fact.order_number.as_deref())
        .collect();
    let accounts = crate::account_number::accounts_in(&mut *tx).await?;
    let mut cash_of: HashMap<i64, i64> = HashMap::new();
    let mut securities: HashMap<String, i64> = HashMap::new();
    let mut wanted: Vec<Booking> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for fact in &facts {
        let depot_id = depot_of[&fact.document_id];
        let depot = &depots[&depot_id];
        let (Some(isin), Some(name), Some(day), Some(amount), Some(iban)) =
            (&fact.isin, &fact.name, &fact.day, fact.amount, &fact.iban)
        else {
            continue;
        };
        if day.as_str() <= LAST_DAY {
            continue;
        }
        let income = fact.kind == "income";
        if income && amount == 0 {
            continue;
        }
        if let Some(order) = &fact.order_number
            && cancelled.contains(order.as_str())
        {
            continue;
        }
        // A trade once per order; income once per security, day and amount.
        let printed_once = match &fact.order_number {
            Some(order) => format!("order {order} depot {depot_id}"),
            None => format!("income {isin} {day} {amount} depot {depot_id}"),
        };
        if !seen.insert(printed_once.clone()) {
            continue;
        }
        let security = match securities.get(isin) {
            Some(&id) => id,
            None => {
                let currency = fact.currency.as_deref().unwrap_or(&depot.currency);
                let id = match super::dnb_ask::security(tx, depot_id, name, Some(isin)).await? {
                    Some(id) => id,
                    None => super::dnb_ask::new_security(tx, name, Some(isin), currency).await?,
                };
                securities.insert(isin.clone(), id);
                id
            }
        };
        // The account the IBAN names, else the depot's cash account.
        let cash = crate::account_number::account_of(&accounts, "", iban, true)
            .map(|account| account.id)
            .or(depot.cash_account);
        if let Some(cash) = cash {
            cash_of.entry(depot_id).or_insert(cash);
        }
        let booking_key = format!(
            "{printed_once} security {security} units {} amount {amount} day {day} cash {}",
            fact.units.unwrap_or_default(),
            cash.map_or("none".to_string(), |cash| cash.to_string()),
        );
        let units = fact.units.unwrap_or_default();
        let (kind, units, traded, leg, units_from) = match fact.kind.as_str() {
            "buy" => ("buy", units, amount, -amount, "notice"),
            "sell" => ("sell", -units, -amount, amount, "notice"),
            _ => ("dividend", 0, amount, amount, "none"),
        };
        // Income is paid by its security, as the ledger names it.
        let payee = if income {
            Some(
                sqlx::query_scalar::<_, String>("SELECT name FROM security WHERE id = ?")
                    .bind(security)
                    .fetch_one(&mut *tx)
                    .await?,
            )
        } else {
            None
        };
        wanted.push(Booking {
            key: booking_key,
            day: day.clone(),
            payee,
            leg: cash.map(|cash| (cash, leg)),
            trade: Some(Trade {
                depot: depot_id,
                security,
                kind,
                units,
                amount: traded,
                currency: depot.currency.clone(),
                units_from,
            }),
        });
    }
    keyed::keep(tx, Table::IngDepot, &wanted).await?;
    for (depot, cash) in cash_of {
        sqlx::query(
            "UPDATE account SET cash_account_id = ? WHERE id = ? AND cash_account_id IS NULL",
        )
        .bind(cash)
        .bind(depot)
        .execute(&mut *tx)
        .await?;
    }

    // What each depot statement says the depot holds on its day, from the
    // history's year end on, against what it holds then: each security it
    // lists, and each the depot holds that it does not list.
    let mut statements: BTreeMap<(i64, String), Vec<&FactRow>> = BTreeMap::new();
    for fact in facts.iter().filter(|fact| fact.kind == "held") {
        if let Some(day) = fact.day.as_ref().filter(|day| day.as_str() >= LAST_DAY) {
            statements
                .entry((fact.document_id, day.clone()))
                .or_default()
                .push(fact);
        }
    }
    for ((document, day), listed) in statements {
        let depot = depot_of[&document];
        let held: Vec<(i64, String, i64)> = sqlx::query_as(
            "SELECT security.id, security.name, sum(trade.units) FROM trade \
             JOIN txn ON txn.id = trade.txn_id JOIN security ON security.id = trade.security_id \
             WHERE trade.depot_id = ? AND txn.date <= ? \
             GROUP BY security.id",
        )
        .bind(depot)
        .bind(&day)
        .fetch_all(&mut *tx)
        .await?;
        let mut differences: Vec<(String, i64, i64)> = Vec::new();
        let mut printed_of: HashSet<i64> = HashSet::new();
        for fact in listed {
            let (Some(isin), Some(name), Some(printed)) = (&fact.isin, &fact.name, fact.units)
            else {
                continue;
            };
            let found = match securities.get(isin) {
                Some(&id) => Some(id),
                None => super::dnb_ask::security(tx, depot, name, Some(isin)).await?,
            };
            let (security, units) = match found.and_then(|id| held.iter().find(|h| h.0 == id)) {
                Some((_, security, units)) => (security.clone(), *units),
                None => (name.clone(), 0),
            };
            if let Some(id) = found {
                printed_of.insert(id);
            }
            if units != printed {
                differences.push((security, printed, units));
            }
        }
        for (id, security, units) in &held {
            if *units != 0 && !printed_of.contains(id) {
                differences.push((security.clone(), 0, *units));
            }
        }
        for (security, printed, units) in differences {
            sqlx::query(
                "INSERT INTO depot_mismatch (document_id, depot_id, security, day, printed, held) \
                 VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
            )
            .bind(document)
            .bind(depot)
            .bind(security)
            .bind(&day)
            .bind(printed)
            .bind(units)
            .execute(&mut *tx)
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests;
