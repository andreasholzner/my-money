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
//! among the things to do. The prices the notices and statements print are
//! kept (US-58).
//!
//! All of it is worked out anew at each change, from the documents in the
//! archive, which are read once; the bookings stay as they are while their
//! notices say the same, with what the owner set on them.

use std::collections::{BTreeMap, HashMap, HashSet};

use my_money_types::{DepotMismatch, Mismatched, Money};
use sqlx::SqliteConnection;

use super::depot_booking::{self, DepotBooking, Importer, Made, Trade, UnitsFrom};
use super::depot_mismatch::{self, Listed};
use super::ing_notices::{self, Fact, READER};
use super::read_once::{self, DocumentReader};
use super::securities;
use crate::archive::{self, Placed};
use crate::history::LAST_DAY;
use crate::ledger::Ledger;
use crate::price::Printed;
use crate::recognition::Bank;

/// Brings the ING DiBa depots in line with their documents in the archive,
/// at the end of each change, once the statements are imported.
pub(super) async fn catch_up(ledger: &Ledger) -> anyhow::Result<Vec<Printed>> {
    let placed = archive::filed(ledger).await?;
    let documents: Vec<&Placed> = placed
        .iter()
        .filter(|placed| placed.document.bank.as_deref() == Some(Bank::IngDiba.name()))
        .collect();
    read_once::read::<Reader>(ledger, &documents).await?;
    let filed: Vec<(i64, Option<i64>)> = documents
        .iter()
        .map(|placed| (placed.document.id, placed.account()))
        .collect();
    let mut tx = ledger.pool().begin().await?;
    let printed = book(&mut tx, &filed).await?;
    tx.commit().await?;
    Ok(printed)
}

/// The reader of ING DiBa's documents of a depot, read from their lines.
struct Reader;

impl DocumentReader for Reader {
    type Fact = Fact;
    const NAME: &'static str = READER;
    const WHAT: &'static str = "a depot document of ING's";

    fn read(pdf: &[u8], _: Option<&str>) -> Option<Vec<Fact>> {
        let lines = crate::recognition::lines_of(pdf)?;
        ing_notices::read(&lines.iter().map(String::as_str).collect::<Vec<_>>())
    }

    async fn keep(tx: &mut SqliteConnection, document: i64, fact: Fact) -> sqlx::Result<()> {
        insert_fact(tx, document, fact).await
    }
}

/// Each sale whose gain, worked out first in, first out (US-57), is not
/// the one its notice prints, with both: to be listed among the things to
/// do. A sale printed on two notices is listed once, by the one filed
/// first.
pub(super) async fn gains(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>> {
    type Sale = (i64, String, i64, i64, i64, i64);
    let sales: Vec<Sale> = sqlx::query_as(
        "SELECT ing_depot_fact.document_id, ing_depot_fact.day, ing_depot_fact.gain, \
                ing_depot_fact.units, ing_depot_fact.amount, security.id \
         FROM ing_depot_fact JOIN depot_document_read USING (document_id) \
         JOIN security ON security.isin = ing_depot_fact.isin \
         WHERE reader = ? AND ing_depot_fact.kind = 'sell' AND ing_depot_fact.gain IS NOT NULL \
         ORDER BY ing_depot_fact.document_id",
    )
    .bind(READER)
    .fetch_all(ledger.pool())
    .await?;
    if sales.is_empty() {
        return Ok(Vec::new());
    }
    // Each sale's trade, by what it books on the depot its notice is
    // filed under: of two sales booking the same, the first.
    let depot_of: HashMap<i64, i64> = archive::filed(ledger)
        .await?
        .iter()
        .filter_map(|placed| Some((placed.document.id, placed.account()?)))
        .collect();
    let booked = {
        let mut connection = ledger.pool().acquire().await?;
        depot_booking::trades(&mut connection, Importer::Ing).await?
    };
    let printed: Vec<(i64, String, i64, i64)> = sales
        .into_iter()
        .filter_map(|(document, day, gain, units, amount, security)| {
            let depot = depot_of.get(&document)?;
            let trade = booked.iter().find(|trade| {
                trade.kind == "sell"
                    && trade.depot == *depot
                    && trade.security == security
                    && trade.day == day
                    && trade.units == -units
                    && trade.amount == -amount
            })?;
            Some((document, day, gain, trade.id))
        })
        .collect();
    let holdings = crate::holdings::on(ledger, "9999-12-31").await?;
    let computed: HashMap<i64, (&crate::holdings::Holding, i64)> = holdings
        .iter()
        .flat_map(|holding| {
            holding
                .position
                .realized
                .iter()
                .filter_map(move |realized| Some((realized.trade?, (holding, realized.gain))))
        })
        .collect();
    let mut seen: HashSet<i64> = HashSet::new();
    let mut found = Vec::new();
    for (document, day, gain, trade) in printed {
        let Some(&(holding, computed)) = computed.get(&trade) else {
            continue;
        };
        if !seen.insert(trade) || computed == gain {
            continue;
        }
        found.push(DepotMismatch {
            document,
            day,
            what: Mismatched::Gain {
                depot: holding.held.depot.clone(),
                security: holding.held.security.clone(),
                printed: Money {
                    currency: "EUR".into(),
                    amount: gain,
                },
                computed: Money {
                    currency: holding.held.currency.clone(),
                    amount: computed,
                },
            },
        });
    }
    Ok(found)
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
            price,
            gain,
        } => FactRow {
            kind: if sale { "sell" } else { "buy" }.to_string(),
            order_number: Some(order),
            isin: Some(security.isin),
            name: Some(security.name),
            // The price's currency, as the security's is.
            currency: price
                .as_ref()
                .map(|price| price.currency.clone())
                .or(security.currency),
            day: Some(day),
            units: Some(units),
            amount: Some(amount),
            iban: Some(iban),
            numerator: price.as_ref().map(|price| price.fraction.0),
            denominator: price.as_ref().map(|price| price.fraction.1),
            gain,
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
            price,
        } => FactRow {
            kind: "held".to_string(),
            isin: Some(security.isin),
            name: Some(security.name),
            currency: Some(price.currency),
            day: Some(day),
            units: Some(units),
            numerator: Some(price.fraction.0),
            denominator: Some(price.fraction.1),
            ..FactRow::default()
        },
    };
    sqlx::query(
        "INSERT INTO ing_depot_fact (document_id, kind, order_number, isin, name, currency, day, \
                                     units, amount, iban, numerator, denominator, gain) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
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
    .bind(row.numerator)
    .bind(row.denominator)
    .bind(row.gain)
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
    numerator: Option<i64>,
    denominator: Option<i64>,
    gain: Option<i64>,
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
async fn book(
    tx: &mut SqliteConnection,
    filed: &[(i64, Option<i64>)],
) -> anyhow::Result<Vec<Printed>> {
    let mut printed = Vec::new();
    depot_mismatch::clear(tx, Bank::IngDiba).await?;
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
                amount, iban, numerator, denominator, gain \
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
    let mut wanted: Vec<DepotBooking> = Vec::new();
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
        if !seen.insert(printed_once) {
            continue;
        }
        let security = match securities.get(isin) {
            Some(&id) => id,
            None => {
                let currency = fact.currency.as_deref().unwrap_or(&depot.currency);
                let id = securities::find_or_make(tx, depot_id, name, Some(isin), currency).await?;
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
        let units = fact.units.unwrap_or_default();
        let (kind, units, traded, leg, units_from) = match fact.kind.as_str() {
            "buy" => ("buy", units, amount, -amount, UnitsFrom::Printed),
            "sell" => ("sell", -units, -amount, amount, UnitsFrom::Printed),
            _ => ("dividend", 0, amount, amount, UnitsFrom::None),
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
        wanted.push(DepotBooking::Made(Made {
            day: day.clone(),
            payee,
            leg: cash.map(|cash| (cash, leg)),
            trade: Some(Trade {
                depot: depot_id,
                security,
                kind,
                units,
                money: Money {
                    amount: traded,
                    currency: depot.currency.clone(),
                },
                units_from,
            }),
        }));
    }
    depot_booking::keep(tx, Importer::Ing, &wanted).await?;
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
    for ((document, day), facts) in statements {
        let depot = depot_of[&document];
        let mut listed = Vec::new();
        for fact in facts {
            let (Some(isin), Some(name), Some(printed)) = (&fact.isin, &fact.name, fact.units)
            else {
                continue;
            };
            let security = match securities.get(isin) {
                Some(&id) => Some(id),
                None => securities::find(tx, depot, name, Some(isin)).await?,
            };
            listed.push(Listed {
                name: name.clone(),
                printed,
                security,
            });
        }
        depot_mismatch::list_held(tx, document, depot, &day, &listed).await?;
    }

    // The prices the trade notices and depot statements print, of the
    // securities the ledger has (US-58); not a cancelled order's.
    for fact in &facts {
        let (Some(isin), Some(name), Some(day), Some(currency), Some(numerator), Some(denominator)) = (
            &fact.isin,
            &fact.name,
            &fact.day,
            &fact.currency,
            fact.numerator,
            fact.denominator,
        ) else {
            continue;
        };
        if fact
            .order_number
            .as_ref()
            .is_some_and(|order| cancelled.contains(order.as_str()))
        {
            continue;
        }
        let security = match securities.get(isin) {
            Some(&id) => id,
            None => {
                match securities::find(tx, depot_of[&fact.document_id], name, Some(isin)).await? {
                    Some(id) => {
                        securities.insert(isin.clone(), id);
                        id
                    }
                    None => continue,
                }
            }
        };
        printed.push(Printed {
            security,
            day: day.to_string(),
            currency: currency.to_string(),
            price: (numerator, denominator),
            document: fact.document_id,
        });
    }
    Ok(printed)
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests;
