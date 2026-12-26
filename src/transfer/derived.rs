//! Derived legs (US-80, ADR-0008): a transfer to or from an account whose
//! statements are not imported, or one closed after its last statement
//! (US-82), books its leg there too, derived from the
//! other leg's statement, as soon as the app knows the transfer's other
//! account: by the other party's IBAN, by what the owner set for its payee,
//! or by the owner setting it (US-47, US-48). Such a transfer is never
//! open: one in another currency is refused, and is income or spending. Worked out anew at each change, as matching is: a derived leg
//! gives way once what it follows from no longer holds, as when a
//! statement of the account's own is imported for its day.

use sqlx::SqliteConnection;

/// Whether the leg `leg` of `txn`, read from a statement, would be a
/// transfer to the account `to` (an SQL expression) on a day its
/// statements are not imported: no depot, no statement imported there in
/// full covers the day, as before the first and after the last of BHW's
/// yearly statements (US-81), and it is marked so, or closed on a day the
/// owner set, the day after its last statement and up to it, as Minveo's
/// last payout was booked after its last statement (US-82). A statement
/// starting from nothing (no period start) covers all days up to its end.
/// `same` is `=` for an account of the leg's own currency, `<>` for one of
/// another.
fn without_statements_on_its_day(to: &str, same: &str) -> String {
    format!(
        "leg.amount <> 0 AND EXISTS ( \
    SELECT 1 FROM account AS other JOIN account AS own ON own.id = leg.account_id \
    WHERE other.id = {to} AND NOT other.depot \
      AND (other.without_statements \
           OR (coalesce(leg.date, txn.date) <= other.closing_date \
               AND coalesce(leg.date, txn.date) > coalesce( \
                   (SELECT max(document.period_end) FROM statement_import \
                    JOIN document ON document.id = statement_import.document_id \
                    WHERE statement_import.account_id = other.id \
                      AND statement_import.currency IS NOT NULL), ''))) \
      AND other.currency {same} own.currency \
      AND NOT EXISTS ( \
          SELECT 1 FROM statement_import \
          JOIN document ON document.id = statement_import.document_id \
          WHERE statement_import.account_id = other.id \
            AND statement_import.currency IS NOT NULL \
            AND coalesce(leg.date, txn.date) \
                BETWEEN coalesce(document.period_start, '') \
                    AND coalesce(document.period_end, '9999-12-31')))"
    )
}

/// Whether the leg `leg` of `txn` books its other leg on the account it is
/// a transfer to (`leg.transfer_to`): one without imported statements on
/// its day, in the same currency, as the other leg's amount is known only
/// so.
fn derives() -> String {
    without_statements_on_its_day("leg.transfer_to", "=")
}

/// Whether the leg `leg` of `txn` may not be a transfer to the account
/// `to` (an SQL expression): one without imported statements on its day,
/// in another currency, whose amount there no statement says (US-80). It
/// is income or spending.
pub(super) fn refused(to: &str) -> String {
    without_statements_on_its_day(to, "<>")
}

/// Takes the account away from every leg that may not be a transfer to it
/// ([`refused`]), whoever set it: it is income or spending, to review.
pub(super) async fn refuse(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    sqlx::query(&format!(
        "UPDATE leg SET transfer_to = NULL, transfer_to_derived = 0, \
                        status = CASE WHEN status = 'open' THEN 'plain' ELSE status END \
         WHERE id IN (SELECT leg.id FROM leg JOIN txn ON txn.id = leg.txn_id \
                      WHERE leg.source = 'statement' AND leg.status IN ('plain', 'open') \
                        AND {})",
        refused("leg.transfer_to")
    ))
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// A transaction, a row `txn`, holding a derived leg: a transfer settled
/// by it, matched to nothing else.
pub(crate) const HOLDS_DERIVED: &str = "EXISTS (SELECT 1 FROM leg AS derived WHERE derived.txn_id = txn.id \
                                             AND derived.source = 'derived')";

/// Takes apart every transfer of a derived leg that no longer follows from
/// its other leg: its statement is gone, or the other leg is now known to
/// go to another account, or to none, or a statement of the account is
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
                                 AND leg.transfer_to = d.account_id AND {}))",
        derives()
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
         WHERE leg.source = 'statement' AND leg.status = 'open' AND {} \
           AND (SELECT count(*) FROM leg AS each WHERE each.txn_id = leg.txn_id) = 1",
        derives()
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
