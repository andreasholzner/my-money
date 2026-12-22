//! Derived legs (US-80, ADR-0008): a transfer to or from an account whose
//! statements are not imported books its leg there too, derived from the
//! other leg's statement, as soon as the app knows the transfer's other
//! account: by the other party's IBAN, by what the owner set for its payee,
//! or by the owner setting it (US-47, US-48). Such a transfer is never
//! open. Worked out anew at each change, as matching is: a derived leg
//! gives way once what it follows from no longer holds, as when the
//! account's own statements are imported from its day on.

use sqlx::SqliteConnection;

/// Whether the leg `leg` of `txn`, read from a statement, books its other
/// leg on the account it is a transfer to (`leg.transfer_to`): that
/// account's statements are not imported, at least not for the day of the
/// leg, which is before the period of the first statement imported there;
/// it is no depot, and of the same currency, as the other leg's amount is
/// known only so.
/// An account's first statement starting from nothing (no period start)
/// covers all its days: none of its legs is then derived.
const DERIVES: &str = "leg.amount <> 0 AND EXISTS ( \
    SELECT 1 FROM account AS other JOIN account AS own ON own.id = leg.account_id \
    WHERE other.id = leg.transfer_to AND other.without_statements AND NOT other.depot \
      AND other.currency = own.currency \
      AND coalesce(leg.date, txn.date) < coalesce( \
          (SELECT min(coalesce(document.period_start, '')) \
           FROM statement_import JOIN document ON document.id = statement_import.document_id \
           WHERE statement_import.account_id = other.id \
             AND statement_import.currency IS NOT NULL), \
          '9999-12-31'))";

/// A transaction, a row `txn`, holding a derived leg: a transfer settled
/// by it, matched to nothing else.
pub(crate) const HOLDS_DERIVED: &str = "EXISTS (SELECT 1 FROM leg AS derived WHERE derived.txn_id = txn.id \
                                             AND derived.source = 'derived')";

/// Takes apart every transfer of a derived leg that no longer follows from
/// its other leg: its statement is gone, or the other leg is now known to
/// go to another account, or to none, or the account's statements are
/// imported for its day, or it is no longer marked as without them. The
/// derived leg goes; the other leg is a transaction of its own again, an
/// open transfer if its account is still known. Whether any was taken
/// apart: its leg needs its payee again.
pub(super) async fn give_way(tx: &mut SqliteConnection) -> sqlx::Result<bool> {
    let gone: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT DISTINCT d.txn_id FROM leg AS d \
         WHERE d.source = 'derived' \
           AND ((SELECT count(*) FROM leg AS each WHERE each.txn_id = d.txn_id) <> 2 \
                OR NOT EXISTS (SELECT 1 FROM leg JOIN txn ON txn.id = leg.txn_id \
                               WHERE leg.txn_id = d.txn_id AND leg.source = 'statement' \
                                 AND leg.status = 'matched' \
                                 AND leg.transfer_to = d.account_id AND {DERIVES}))"
    ))
    .fetch_all(&mut *tx)
    .await?;
    for txn in &gone {
        // Taking it apart takes the derived leg away.
        super::take_apart(tx, *txn).await?;
    }
    Ok(!gone.is_empty())
}

/// Books the derived leg of every open transfer to an account without
/// imported statements: the same amount the other way, on the same day,
/// in its transaction, which is then a transfer like one matched, without
/// payee or category.
pub(super) async fn book(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    let open: Vec<(i64, i64, i64, i64)> = sqlx::query_as(&format!(
        "SELECT leg.id, leg.txn_id, leg.transfer_to, leg.amount \
         FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE leg.source = 'statement' AND leg.status = 'open' AND {DERIVES} \
           AND (SELECT count(*) FROM leg AS each WHERE each.txn_id = leg.txn_id) = 1"
    ))
    .fetch_all(&mut *tx)
    .await?;
    for (leg, txn, to, amount) in open {
        sqlx::query(
            "INSERT INTO leg (txn_id, account_id, amount, source, status) \
             VALUES (?, ?, ?, 'derived', 'matched')",
        )
        .bind(txn)
        .bind(to)
        .bind(-amount)
        .execute(&mut *tx)
        .await?;
        crate::split::drop_parts(tx, &[txn]).await?;
        sqlx::query("UPDATE txn SET payee_id = NULL, payee_derived = 0 WHERE id = ?")
            .bind(txn)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE leg SET status = 'matched' WHERE id = ?")
            .bind(leg)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}
