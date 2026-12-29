//! What a bank's documents of a depot say it holds that it does not (US-94,
//! US-93): kept to be listed among the things to do, and worked out anew
//! at each change by the import of that bank's documents.

use sqlx::SqliteConnection;

use crate::recognition::Bank;

/// A security's units a document says a depot holds on a day, and those
/// the depot holds.
pub(super) struct Difference<'a> {
    pub document: i64,
    pub depot: i64,
    /// The security, as the ledger names it.
    pub security: &'a str,
    pub day: &'a str,
    pub printed: i64,
    pub held: i64,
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
pub(super) async fn list(
    tx: &mut SqliteConnection,
    difference: Difference<'_>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO depot_mismatch (document_id, depot_id, security, day, printed, held) \
         VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
    )
    .bind(difference.document)
    .bind(difference.depot)
    .bind(difference.security)
    .bind(difference.day)
    .bind(difference.printed)
    .bind(difference.held)
    .execute(&mut *tx)
    .await?;
    Ok(())
}
