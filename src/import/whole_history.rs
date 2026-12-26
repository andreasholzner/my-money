//! Statements imported over the whole history (US-82): Minveo's, as
//! KMyMoney kept only the money in and out of the depot, not what happened
//! in it. Their bookings take the place of KMyMoney's on the days they
//! cover ([`give_way`]); where a statement is missing between two, one leg
//! makes up its bookings ([`book_gaps`]).

use sqlx::SqliteConnection;

use crate::archive::Document;
use crate::ledger::Ledger;
use crate::recognition::Bank;

/// Whether the statement `document` is imported with all its bookings,
/// those within the history too: Minveo's (US-82), as KMyMoney kept only
/// the money in and out of the depot, not what happened in it. The cash
/// account's transactions from KMyMoney give way to them
/// ([`give_way`]).
pub(crate) fn of_whole_history(document: &Document) -> bool {
    document.bank.as_deref() == Some(Bank::Minveo.name())
}

/// Brings the cash accounts of statements of the whole history in line
/// with them, once the statements are imported.
pub(super) async fn catch_up(ledger: &Ledger) -> anyhow::Result<()> {
    let mut tx = ledger.pool().begin().await?;
    give_way(&mut tx).await?;
    book_gaps(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Takes out of the ledger KMyMoney's legs on an account on the days its
/// imported statements of the whole history cover (US-82): they print what
/// KMyMoney kept, and more. The other legs of a transfer stay, as open
/// transfers to the account (US-48), to be matched with the leg the
/// statement prints (US-44); a transaction left with no leg goes, with
/// what it had. Once given way, a leg does not come back with the
/// statement gone: the history is put anew for that (US-13).
async fn give_way(tx: &mut SqliteConnection) -> anyhow::Result<()> {
    let giving_way: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT leg.id, leg.txn_id, leg.account_id FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE leg.source = 'history' AND EXISTS ( \
             SELECT 1 FROM statement_import JOIN document ON document.id = document_id \
             WHERE statement_import.account_id = leg.account_id AND document.bank = ? \
               AND importer IS NOT NULL AND problem IS NULL \
               AND document_id NOT IN (SELECT document_id FROM statement_set_aside) \
               AND coalesce(leg.date, txn.date) \
                   BETWEEN document.period_start AND document.period_end)",
    )
    .bind(Bank::Minveo.name())
    .fetch_all(&mut *tx)
    .await?;
    for (leg, txn, account) in giving_way {
        sqlx::query("DELETE FROM leg WHERE id = ?")
            .bind(leg)
            .execute(&mut *tx)
            .await?;
        // The other leg, of the day it was booked, a transfer to the
        // account still.
        sqlx::query(
            "UPDATE txn SET date = coalesce( \
                 (SELECT leg.date FROM leg WHERE leg.txn_id = txn.id AND leg.date IS NOT NULL), \
                 date) \
             WHERE id = ?1 AND (SELECT count(*) FROM leg WHERE leg.txn_id = ?1) = 1",
        )
        .bind(txn)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE leg SET date = NULL, transfer_to = ?2, transfer_to_derived = 0, \
                            status = 'open' \
             WHERE txn_id = ?1 AND (SELECT count(*) FROM leg WHERE leg.txn_id = ?1) = 1",
        )
        .bind(txn)
        .bind(account)
        .execute(&mut *tx)
        .await?;
        let empty: bool =
            sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM leg WHERE txn_id = ?)")
                .bind(txn)
                .fetch_one(&mut *tx)
                .await?;
        if empty {
            crate::split::drop_parts(tx, &[txn]).await?;
            sqlx::query("DELETE FROM trade WHERE txn_id = ?")
                .bind(txn)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM txn WHERE id = ?")
                .bind(txn)
                .execute(&mut *tx)
                .await?;
        }
    }
    Ok(())
}

/// Books, between two statements of the whole history of an account with
/// a statement missing between them, as June 2021's of Minveo's is, the
/// bookings of the missing one as one leg, on its last day: what the later
/// statement opens with, less what the earlier one closed with and what
/// the ledger has on the account in between. So the account's balance
/// reaches each statement's. The break in continuity is still listed for
/// the owner (US-32). A gap that no longer follows goes; one that changed
/// is changed in place.
async fn book_gaps(tx: &mut SqliteConnection) -> anyhow::Result<()> {
    let statements: Vec<(i64, String, String, i64, i64)> = sqlx::query_as(
        "SELECT statement_import.account_id, document.period_start, document.period_end, \
                statement_import.opening, statement_import.closing \
         FROM statement_import JOIN document ON document.id = document_id \
         WHERE document.bank = ? AND importer IS NOT NULL AND problem IS NULL \
           AND document.period_start IS NOT NULL \
           AND document_id NOT IN (SELECT document_id FROM statement_set_aside) \
         ORDER BY statement_import.account_id, document.period_end",
    )
    .bind(Bank::Minveo.name())
    .fetch_all(&mut *tx)
    .await?;
    let mut kept: Vec<i64> = Vec::new();
    for pair in statements.windows(2) {
        let [
            (account, _, before_end, _, closed),
            (next_account, start, _, opening, _),
        ] = pair
        else {
            continue;
        };
        let Some(last_day) = day_before(start) else {
            continue;
        };
        if account != next_account || last_day.as_str() <= before_end.as_str() {
            continue;
        }
        let between: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(leg.amount), 0) FROM leg JOIN txn ON txn.id = leg.txn_id \
             WHERE leg.account_id = ? AND leg.source <> 'gap' \
               AND coalesce(leg.date, txn.date) > ? AND coalesce(leg.date, txn.date) < ?",
        )
        .bind(account)
        .bind(before_end)
        .bind(start)
        .fetch_one(&mut *tx)
        .await?;
        let missing = opening - closed - between;
        if missing == 0 {
            continue;
        }
        let before: Option<(i64, i64)> = sqlx::query_as(
            "SELECT leg.id, leg.txn_id FROM leg JOIN txn ON txn.id = leg.txn_id \
             WHERE leg.account_id = ? AND leg.source = 'gap' AND txn.date = ?",
        )
        .bind(account)
        .bind(&last_day)
        .fetch_optional(&mut *tx)
        .await?;
        let leg = match before {
            Some((leg, _)) => {
                sqlx::query("UPDATE leg SET amount = ? WHERE id = ?")
                    .bind(missing)
                    .bind(leg)
                    .execute(&mut *tx)
                    .await?;
                leg
            }
            None => {
                let txn: i64 = sqlx::query_scalar("INSERT INTO txn (date) VALUES (?) RETURNING id")
                    .bind(&last_day)
                    .fetch_one(&mut *tx)
                    .await?;
                sqlx::query_scalar(
                    "INSERT INTO leg (txn_id, account_id, amount, source) \
                     VALUES (?, ?, ?, 'gap') RETURNING id",
                )
                .bind(txn)
                .bind(account)
                .bind(missing)
                .fetch_one(&mut *tx)
                .await?
            }
        };
        kept.push(leg);
    }
    let gone: Vec<i64> = sqlx::query_scalar(
        "SELECT txn_id FROM leg WHERE source = 'gap' \
           AND id NOT IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(&kept)?)
    .fetch_all(&mut *tx)
    .await?;
    let gone = serde_json::to_string(&gone)?;
    sqlx::query("DELETE FROM trade WHERE txn_id IN (SELECT value FROM json_each(?))")
        .bind(&gone)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM leg WHERE txn_id IN (SELECT value FROM json_each(?))")
        .bind(&gone)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM txn WHERE id IN (SELECT value FROM json_each(?))")
        .bind(&gone)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// The day before the day `YYYY-MM-DD`, so written.
pub(super) fn day_before(day: &str) -> Option<String> {
    Some(crate::missing::day(day).ok()?.previous_day()?.to_string())
}

/// The day after the day `YYYY-MM-DD`, so written.
pub(super) fn day_after(day: &str) -> Option<String> {
    Some(crate::missing::day(day).ok()?.next_day()?.to_string())
}
