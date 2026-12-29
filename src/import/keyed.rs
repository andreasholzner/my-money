//! Transactions booked from bank documents that are no statements of
//! their account: VPS's notices (US-55), ING DiBa's depot notices (US-93)
//! and Union Investment's yearly statements (US-56): each kept under a
//! key saying all it books, so it stays as it is while the documents say
//! the same, with what the owner set on it, and is taken out once they no
//! longer do.

use std::collections::HashSet;

use sqlx::SqliteConnection;

/// A transaction to book: on its day, with its payee, its leg on a cash
/// account and its trade on a depot.
pub(super) struct Booking {
    /// All it books, so a booking of the same key books the same.
    pub key: String,
    pub day: String,
    pub payee: Option<String>,
    /// The cash account and the amount on it.
    pub leg: Option<(i64, i64)>,
    pub trade: Option<Trade>,
}

pub(super) struct Trade {
    pub depot: i64,
    pub security: i64,
    pub kind: &'static str,
    pub units: i64,
    pub amount: i64,
    pub currency: String,
    pub units_from: &'static str,
}

/// The tables keeping the transactions booked so, by their key.
#[derive(Clone, Copy)]
pub(super) enum Table {
    /// VPS's documents and DNB's payslips (US-55).
    Shares,
    /// ING DiBa's depot notices (US-93).
    IngDepot,
    /// Union Investment's yearly statements (US-56).
    Union,
}

impl Table {
    fn name(self) -> &'static str {
        match self {
            Table::Shares => "share_booking",
            Table::IngDepot => "ing_depot_booking",
            Table::Union => "union_booking",
        }
    }
}

/// Books `wanted` under `table`: those booked before whose key is not
/// wanted go, those wanted that are not booked yet are booked, and those
/// booked already stay as they are.
pub(super) async fn keep(
    tx: &mut SqliteConnection,
    table: Table,
    wanted: &[Booking],
) -> anyhow::Result<()> {
    let table = table.name();
    let booked: Vec<(i64, String)> = sqlx::query_as(&format!("SELECT txn_id, key FROM {table}"))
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
            .bind(trade.depot)
            .bind(trade.security)
            .bind(trade.kind)
            .bind(trade.units)
            .bind(trade.amount)
            .bind(&trade.currency)
            .bind(trade.units_from)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(&format!("INSERT INTO {table} (txn_id, key) VALUES (?, ?)"))
            .bind(txn)
            .bind(&booking.key)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}
