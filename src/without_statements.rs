//! Accounts without imported statements (US-80, ADR-0008): the owner marks
//! one so on its page. Its transfers book its legs, derived from the other
//! account's statements ([`crate::transfer::derived`]); once it is closed,
//! what is left on it is booked as its result, a gain or a loss, on its
//! closing day ([`book_results`]), in the category the owner chose once for
//! all such accounts. Nothing is ever entered by hand. The closing date the
//! owner sets closes any account (US-82): one whose statements are imported
//! books the legs of its transfers after its last statement, up to it.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{AccountName, AccountResult, CategoryChoice, Closing, WithoutStatements};
use sqlx::SqliteConnection;

use crate::accounts::CLOSED;
use crate::language::Language;
use crate::ledger::Ledger;
use crate::transfer::IN_TRANSFER;

/// PUT [`my_money_types::WITHOUT_STATEMENTS_ROUTE`].
pub async fn mark(
    State(ledger): State<Ledger>,
    Path(account_id): Path<i64>,
    Json(marked): Json<WithoutStatements>,
) -> Response {
    let marked = ledger
        .change(async |ledger| {
            let done =
                sqlx::query("UPDATE account SET without_statements = ? WHERE id = ? AND NOT depot")
                    .bind(marked.without)
                    .bind(account_id)
                    .execute(ledger.pool())
                    .await?;
            Ok(done.rows_affected() > 0)
        })
        .await;
    match marked {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Marking the account {account_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// PUT [`my_money_types::CLOSING_ROUTE`].
pub async fn close(
    State(ledger): State<Ledger>,
    Path(account_id): Path<i64>,
    Json(closing): Json<Closing>,
) -> Response {
    if let Some(day) = &closing.closing_date
        && (crate::missing::day(day).is_err() || day.as_str() <= crate::history::LAST_DAY)
    {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    }
    let closed = ledger
        .change(async |ledger| {
            let done =
                sqlx::query("UPDATE account SET closing_date = ? WHERE id = ? AND NOT depot")
                    .bind(&closing.closing_date)
                    .bind(account_id)
                    .execute(ledger.pool())
                    .await?;
            Ok(done.rows_affected() > 0)
        })
        .await;
    match closed {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Closing the account {account_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// PUT [`my_money_types::RESULT_CATEGORY_PATH`].
pub async fn choose_category(
    State(ledger): State<Ledger>,
    Json(choice): Json<CategoryChoice>,
) -> Response {
    let chosen = ledger
        .change(async |ledger| {
            let done = sqlx::query(
                "UPDATE ledger SET result_category_id = ?1 \
                 WHERE EXISTS (SELECT 1 FROM category WHERE id = ?1)",
            )
            .bind(choice.category_id)
            .execute(ledger.pool())
            .await?;
            Ok(done.rows_affected() > 0)
        })
        .await;
    match chosen {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Choosing the category of results failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The category `from` merged into `into` (US-43): the results' category,
/// if it was `from`, is `into`.
pub(crate) async fn category_merged(
    tx: &mut SqliteConnection,
    from: i64,
    into: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE ledger SET result_category_id = ? WHERE result_category_id = ?")
        .bind(into)
        .bind(from)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// Books the result of every closed account without imported statements
/// that has something left on it: what is left, the other way, as a
/// transaction of its own on its closing day, in the category chosen for
/// results. The closing day is the one the owner set, or else that of its
/// last transfer out; without either, or on a day within the history, which
/// KMyMoney's facts cover (ADR-0008), nothing is booked. A result that no
/// longer follows goes; one that changed is changed in place. A pass of
/// the categorization, after the transfers, which book its derived legs.
pub(crate) async fn book_results(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    let category: Option<i64> = sqlx::query_scalar("SELECT result_category_id FROM ledger")
        .fetch_optional(&mut *tx)
        .await?
        .flatten();
    let accounts: Vec<(i64, String, Option<String>)> = sqlx::query_as(&format!(
        "SELECT account.id, account.currency, coalesce(account.closing_date, \
                (SELECT max(coalesce(leg.date, txn.date)) FROM leg JOIN txn ON txn.id = leg.txn_id \
                 WHERE leg.account_id = account.id AND leg.amount < 0 \
                   AND leg.status IN {IN_TRANSFER})) \
         FROM account WHERE without_statements AND {CLOSED} AND NOT depot"
    ))
    .fetch_all(&mut *tx)
    .await?;
    let mut kept = Vec::new();
    for (account, currency, day) in accounts {
        let Some(day) = day.filter(|day| day.as_str() > crate::history::LAST_DAY) else {
            continue;
        };
        let left: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(amount), 0) FROM leg \
             WHERE account_id = ? AND source <> 'result'",
        )
        .bind(account)
        .fetch_one(&mut *tx)
        .await?;
        if left == 0 {
            continue;
        }
        let before: Option<(i64, i64)> =
            sqlx::query_as("SELECT id, txn_id FROM leg WHERE account_id = ? AND source = 'result'")
                .bind(account)
                .fetch_optional(&mut *tx)
                .await?;
        let (leg, txn) = match before {
            Some((leg, txn)) => {
                sqlx::query("UPDATE txn SET date = ? WHERE id = ?")
                    .bind(&day)
                    .bind(txn)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("UPDATE leg SET amount = ? WHERE id = ?")
                    .bind(-left)
                    .bind(leg)
                    .execute(&mut *tx)
                    .await?;
                (leg, txn)
            }
            None => {
                let txn: i64 = sqlx::query_scalar("INSERT INTO txn (date) VALUES (?) RETURNING id")
                    .bind(&day)
                    .fetch_one(&mut *tx)
                    .await?;
                let leg: i64 = sqlx::query_scalar(
                    "INSERT INTO leg (txn_id, account_id, amount, source) \
                     VALUES (?, ?, ?, 'result') RETURNING id",
                )
                .bind(txn)
                .bind(account)
                .bind(-left)
                .fetch_one(&mut *tx)
                .await?;
                (leg, txn)
            }
        };
        crate::split::of_result(tx, txn, category.map(|c| (c, -left, currency))).await?;
        kept.push(leg);
    }
    let gone: Vec<i64> = sqlx::query_scalar(
        "SELECT txn_id FROM leg WHERE source = 'result' \
           AND id NOT IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(&kept).expect("ids serialize"))
    .fetch_all(&mut *tx)
    .await?;
    crate::split::drop_parts(tx, &gone).await?;
    let gone = serde_json::to_string(&gone).expect("ids serialize");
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

/// The result booked for the account `account_id`, if any, its category
/// named in `language`.
pub(crate) async fn result_of(
    ledger: &Ledger,
    account_id: i64,
    language: Language,
) -> anyhow::Result<Option<AccountResult>> {
    let result: Option<(String, i64)> = sqlx::query_as(
        "SELECT txn.date, leg.amount FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE leg.account_id = ? AND leg.source = 'result'",
    )
    .bind(account_id)
    .fetch_optional(ledger.pool())
    .await?;
    let Some((date, amount)) = result else {
        return Ok(None);
    };
    let category: Option<i64> = sqlx::query_scalar("SELECT result_category_id FROM ledger")
        .fetch_optional(ledger.pool())
        .await?
        .flatten();
    let tree = crate::category::load(ledger.pool()).await?;
    Ok(Some(AccountResult {
        date,
        amount,
        category: category.map(|id| AccountName {
            id,
            name: tree.path(id, language.shared()),
        }),
    }))
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests;
