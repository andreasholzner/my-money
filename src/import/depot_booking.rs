//! Depot bookings (GLOSSARY.md): what the depot imports book from a bank's
//! documents, each kept by the import that booked it under a key saying
//! all it books. A depot booking either made its transaction, with its
//! legs, its trade and its payee, or added a trade to a transaction a
//! statement booked. An import hands over all its depot bookings at once:
//! one it still books stays as it is, with what the owner set on it, one it
//! no longer books goes, and one new is booked. No import touches another's.

#[cfg(test)]
pub(crate) mod tests;

use std::collections::{HashMap, HashSet};

use my_money_types::Money;
use sqlx::SqliteConnection;

pub(crate) use crate::trade::UnitsFrom;

/// The depot imports, each keeping its own depot bookings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Importer {
    /// Minveo's statements of a depot's cash account and its documents
    /// (US-82).
    Minveo,
    /// DNB's fund statements and receipts (US-94).
    DnbFunds,
    /// VPS's documents and DNB's payslips (US-55).
    Vps,
    /// ING DiBa's depot notices (US-93).
    Ing,
    /// Union Investment's yearly statements (US-56).
    Union,
}

impl Importer {
    /// As the ledger records it.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Importer::Minveo => "minveo",
            Importer::DnbFunds => "dnb_funds",
            Importer::Vps => "vps",
            Importer::Ing => "ing",
            Importer::Union => "union",
        }
    }
}

/// A depot booking, as an import hands it over.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum DepotBooking {
    /// A transaction of its own.
    Made(Made),
    /// A trade on a transaction a statement booked.
    Added(Added),
}

/// A transaction an import makes: on its day, with its payee, its leg on
/// a cash account, and its trade on a depot.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Made {
    pub day: String,
    pub payee: Option<String>,
    /// The cash account and the amount on it.
    pub leg: Option<(i64, i64)>,
    pub trade: Option<Trade>,
}

/// A trade an import adds to the transaction `txn` a statement booked.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Added {
    pub txn: i64,
    pub trade: Trade,
}

/// A trade booked on a depot.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Trade {
    pub depot: i64,
    pub security: i64,
    pub kind: &'static str,
    pub units: i64,
    /// Its money, in the depot's currency.
    pub money: Money,
    pub units_from: UnitsFrom,
}

impl Trade {
    fn what(&self) -> String {
        format!(
            "depot {} security {} {} units {} amount {} {} from {}",
            self.depot,
            self.security,
            self.kind,
            self.units,
            self.money.amount,
            self.money.currency,
            self.units_from.code()
        )
    }
}

impl DepotBooking {
    /// All it books, so a depot booking saying the same books the same.
    fn what(&self) -> String {
        match self {
            DepotBooking::Made(made) => format!(
                "made {} payee {} leg {} trade {}",
                made.day,
                made.payee.as_deref().unwrap_or("none"),
                made.leg
                    .map_or("none".to_string(), |(account, amount)| format!(
                        "{account} {amount}"
                    )),
                made.trade.as_ref().map_or("none".to_string(), Trade::what),
            ),
            DepotBooking::Added(added) => {
                format!("added to {} trade {}", added.txn, added.trade.what())
            }
        }
    }
}

/// The keys of `wanted`, in its order: all a depot booking books, and, of
/// those saying the same, which one it is.
fn keys(wanted: &[DepotBooking]) -> Vec<String> {
    let mut times: HashMap<String, usize> = HashMap::new();
    wanted
        .iter()
        .map(|booking| {
            let what = booking.what();
            let nth = times.entry(what.clone()).or_default();
            *nth += 1;
            format!("{what} #{nth}")
        })
        .collect()
}

/// Books `wanted` as all `importer` books: its depot bookings before that
/// are not wanted go, those wanted that are not booked yet are booked, and
/// those booked already stay as they are.
pub(super) async fn keep(
    tx: &mut SqliteConnection,
    importer: Importer,
    wanted: &[DepotBooking],
) -> anyhow::Result<()> {
    let keys = keys(wanted);
    let booked: Vec<(String, i64, Option<i64>)> =
        sqlx::query_as("SELECT key, txn_id, trade_id FROM depot_booking WHERE importer = ?")
            .bind(importer.code())
            .fetch_all(&mut *tx)
            .await?;
    let wanted_keys: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let gone: Vec<&(String, i64, Option<i64>)> = booked
        .iter()
        .filter(|(key, _, _)| !wanted_keys.contains(key.as_str()))
        .collect();
    let made: Vec<i64> = gone
        .iter()
        .filter(|(_, _, trade)| trade.is_none())
        .map(|(_, txn, _)| *txn)
        .collect();
    let added: Vec<i64> = gone.iter().filter_map(|(_, _, trade)| *trade).collect();
    let made_ids = serde_json::to_string(&made)?;
    sqlx::query("DELETE FROM trade WHERE txn_id IN (SELECT value FROM json_each(?))")
        .bind(&made_ids)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM leg WHERE txn_id IN (SELECT value FROM json_each(?))")
        .bind(&made_ids)
        .execute(&mut *tx)
        .await?;
    drop_transactions(tx, &made).await?;
    // An added trade goes with its depot booking; the transaction stays with
    // what the statement booked, unless nothing is left of it.
    let added_to: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT txn_id FROM trade WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(&added)?)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM trade WHERE id IN (SELECT value FROM json_each(?))")
        .bind(serde_json::to_string(&added)?)
        .execute(&mut *tx)
        .await?;
    let emptied: Vec<i64> = sqlx::query_scalar(
        "SELECT value FROM json_each(?) WHERE NOT EXISTS \
         (SELECT 1 FROM leg WHERE leg.txn_id = value) AND NOT EXISTS \
         (SELECT 1 FROM trade WHERE trade.txn_id = value)",
    )
    .bind(serde_json::to_string(&added_to)?)
    .fetch_all(&mut *tx)
    .await?;
    drop_transactions(tx, &emptied).await?;

    let kept: HashSet<&str> = booked.iter().map(|(key, _, _)| key.as_str()).collect();
    let mut payees = crate::payee::by_key(&mut *tx).await?;
    for (booking, key) in wanted.iter().zip(&keys) {
        if kept.contains(key.as_str()) {
            continue;
        }
        let (txn, trade) = match booking {
            DepotBooking::Made(made) => {
                let payee = match &made.payee {
                    Some(name) => Some(crate::payee::find_or_make(tx, &mut payees, name).await?),
                    None => None,
                };
                let txn: i64 = sqlx::query_scalar(
                    "INSERT INTO txn (date, payee_id, payee_derived) VALUES (?, ?, ?) RETURNING id",
                )
                .bind(&made.day)
                .bind(payee)
                .bind(payee.is_some())
                .fetch_one(&mut *tx)
                .await?;
                if let Some((account, amount)) = made.leg {
                    sqlx::query(
                        "INSERT INTO leg (txn_id, account_id, amount, source) \
                         VALUES (?, ?, ?, 'notice')",
                    )
                    .bind(txn)
                    .bind(account)
                    .bind(amount)
                    .execute(&mut *tx)
                    .await?;
                }
                if let Some(trade) = &made.trade {
                    insert_trade(tx, txn, trade).await?;
                }
                (txn, None)
            }
            DepotBooking::Added(added) => (
                added.txn,
                Some(insert_trade(tx, added.txn, &added.trade).await?),
            ),
        };
        sqlx::query(
            "INSERT INTO depot_booking (importer, key, txn_id, trade_id) VALUES (?, ?, ?, ?)",
        )
        .bind(importer.code())
        .bind(key)
        .bind(txn)
        .bind(trade)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Drops the transactions `txns`, with their parts.
async fn drop_transactions(tx: &mut SqliteConnection, txns: &[i64]) -> anyhow::Result<()> {
    crate::split::drop_parts(&mut *tx, txns).await?;
    sqlx::query("DELETE FROM txn WHERE id IN (SELECT value FROM json_each(?))")
        .bind(serde_json::to_string(txns)?)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// Books `trade` on the transaction `txn`, and gives its id.
async fn insert_trade(tx: &mut SqliteConnection, txn: i64, trade: &Trade) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, currency, \
                            units_from) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(txn)
    .bind(trade.depot)
    .bind(trade.security)
    .bind(trade.kind)
    .bind(trade.units)
    .bind(trade.money.amount)
    .bind(&trade.money.currency)
    .bind(trade.units_from)
    .fetch_one(&mut *tx)
    .await
}

/// The SQL saying a depot booking, a row `depot_booking`, is of the trade,
/// a row `trade`: it added the trade, or made the trade's transaction.
macro_rules! of_the_trade {
    () => {
        "(depot_booking.trade_id = trade.id \
          OR (depot_booking.trade_id IS NULL AND depot_booking.txn_id = trade.txn_id))"
    };
}

/// The SQL saying a trade, a row `trade`, is one an import booked, the
/// import's code bound in its place.
pub(super) const BOOKED_BY: &str = concat!(
    "EXISTS (SELECT 1 FROM depot_booking WHERE depot_booking.importer = ? AND ",
    of_the_trade!(),
    ")"
);

/// The SQL saying a trade, a row `trade`, is one a depot import booked;
/// one none booked is KMyMoney's.
pub(crate) const BOOKED: &str = concat!(
    "EXISTS (SELECT 1 FROM depot_booking WHERE ",
    of_the_trade!(),
    ")"
);

/// A trade an import booked, as the ledger holds it.
#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub(super) struct BookedTrade {
    pub id: i64,
    /// Its transaction's day.
    pub day: String,
    pub depot: i64,
    pub security: i64,
    pub kind: String,
    pub units: i64,
    pub amount: i64,
}

/// The trades `importer` booked, made and added alike, by day.
pub(super) async fn trades(
    tx: &mut SqliteConnection,
    importer: Importer,
) -> sqlx::Result<Vec<BookedTrade>> {
    sqlx::query_as(concat!(
        "SELECT trade.id, txn.date AS day, trade.depot_id AS depot, \
                trade.security_id AS security, trade.kind, trade.units, trade.amount \
         FROM depot_booking JOIN trade ON ",
        of_the_trade!(),
        " JOIN txn ON txn.id = trade.txn_id \
         WHERE depot_booking.importer = ? ORDER BY txn.date, trade.id"
    ))
    .bind(importer.code())
    .fetch_all(&mut *tx)
    .await
}
