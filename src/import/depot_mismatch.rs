//! What a bank's documents of a depot say it holds that it does not (US-94,
//! US-93, US-56): the units, kept to be listed among the things to do and
//! worked out anew at each change by the import of that bank's documents;
//! and the balance a document's cash is checked against when they are
//! listed.

use my_money_types::{DepotMismatch, Mismatched, Money};
use sqlx::SqliteConnection;

use crate::ledger::Ledger;
use crate::recognition::Bank;

/// A security's units a document says a depot holds on a day, and those
/// the depot holds.
pub(super) struct Difference {
    pub document: i64,
    pub depot: i64,
    /// The security, as the ledger names it.
    pub security: String,
    pub day: String,
    pub printed: i64,
    pub held: i64,
}

/// The units listed from every bank's documents, as worked out at the last
/// change.
pub(super) async fn kept(ledger: &Ledger) -> sqlx::Result<Vec<DepotMismatch>> {
    let units: Vec<(i64, String, String, String, i64, i64)> = sqlx::query_as(
        "SELECT document_id, account.name, security, day, printed, held \
         FROM depot_mismatch JOIN account ON account.id = depot_id",
    )
    .fetch_all(ledger.pool())
    .await?;
    Ok(units
        .into_iter()
        .map(
            |(document, depot, security, day, printed, held)| DepotMismatch {
                document,
                day,
                what: Mismatched::Units {
                    depot,
                    security,
                    printed,
                    held,
                },
            },
        )
        .collect())
}

/// The balance of the account `account` at the end of `day`, in its
/// currency: what a bank's document says its cash is checked against.
pub(super) async fn balance(ledger: &Ledger, account: i64, day: &str) -> sqlx::Result<Money> {
    let (currency, amount): (String, i64) = sqlx::query_as(
        "SELECT account.currency, \
                (SELECT coalesce(sum(leg.amount), 0) \
                 FROM leg JOIN txn ON txn.id = leg.txn_id \
                 WHERE leg.account_id = account.id \
                   AND coalesce(leg.date, txn.date) <= ?) \
         FROM account WHERE id = ?",
    )
    .bind(day)
    .bind(account)
    .fetch_one(ledger.pool())
    .await?;
    Ok(Money { amount, currency })
}

/// Takes out the differences listed from `bank`'s documents, before they
/// are worked out anew.
pub(super) async fn clear(tx: &mut SqliteConnection, bank: Bank) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM depot_mismatch WHERE document_id IN (SELECT id FROM document WHERE bank = ?)",
    )
    .bind(bank.name())
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Lists `difference`, once.
pub(super) async fn list(tx: &mut SqliteConnection, difference: &Difference) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO depot_mismatch (document_id, depot_id, security, day, printed, held) \
         VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
    )
    .bind(difference.document)
    .bind(difference.depot)
    .bind(&difference.security)
    .bind(&difference.day)
    .bind(difference.printed)
    .bind(difference.held)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// A security a document lists as held on its day: its name as printed,
/// its units, and the ledger's security of it, if found.
pub(super) struct Listed {
    pub name: String,
    pub printed: i64,
    pub security: Option<i64>,
}

/// What a document lists as held by its depot on its day: a depot
/// statement's, or a yearly statement's carried over or at the end of an
/// Abrechnung.
pub(super) struct HeldOnDay {
    pub document: i64,
    pub depot: i64,
    pub day: String,
    pub listed: Vec<Listed>,
}

/// Lists, once, what the depot does not hold on the day as the document
/// lists it, `held`: each security it lists with other units, and each the
/// depot holds that it does not list.
pub(super) async fn list_held(tx: &mut SqliteConnection, held: &HeldOnDay) -> sqlx::Result<()> {
    let HeldOnDay {
        document,
        depot,
        day,
        listed,
    } = held;
    let (document, depot) = (*document, *depot);
    let held: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT security.id, security.name, sum(trade.units) FROM trade \
         JOIN txn ON txn.id = trade.txn_id JOIN security ON security.id = trade.security_id \
         WHERE trade.depot_id = ? AND txn.date <= ? \
         GROUP BY security.id",
    )
    .bind(depot)
    .bind(day)
    .fetch_all(&mut *tx)
    .await?;
    let mut differences: Vec<(&str, i64, i64)> = Vec::new();
    for listed in listed {
        let (security, units) = match listed
            .security
            .and_then(|id| held.iter().find(|h| h.0 == id))
        {
            Some((_, security, units)) => (security.as_str(), *units),
            None => (listed.name.as_str(), 0),
        };
        if units != listed.printed {
            differences.push((security, listed.printed, units));
        }
    }
    for (id, security, units) in &held {
        if *units != 0 && !listed.iter().any(|listed| listed.security == Some(*id)) {
            differences.push((security, 0, *units));
        }
    }
    for (security, printed, units) in differences {
        list(
            tx,
            &Difference {
                document,
                depot,
                security: security.to_string(),
                day: day.clone(),
                printed,
                held: units,
            },
        )
        .await?;
    }
    Ok(())
}
