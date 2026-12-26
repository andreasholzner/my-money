//! The transactions behind a report's total (US-51): those in a category and
//! its subcategories over the report's days, or those without a category,
//! of all accounts, the newest first; of a split transaction only its parts
//! in the category. Each amount is converted as the report converts it, so
//! the lines add up to the report's number.

use std::collections::{BTreeSet, HashMap};

use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{
    Direction, ReportLine, ReportTransactions, ReportTransactionsQuery, SplitLine,
};
use time::Date;

use anyhow::Context as _;

use super::counted::{Selection, Side, counted};
use super::{DAY_FORMAT, days};
use crate::language::Language;
use crate::ledger::Ledger;
use crate::split::By;

/// GET [`my_money_types::REPORT_TRANSACTIONS_PATH`], the categories named
/// in the device's language. `400` for days that are none, a last before
/// the first, or a total no report has: a direction of a category, the
/// category's own without one, or neither a category nor a direction; `404` for no such category.
pub async fn transactions(
    State(ledger): State<Ledger>,
    language: Language,
    query: Result<Query<ReportTransactionsQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some((from, through)) = days(&query.from, &query.through) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let total = match (query.category, query.own, query.direction) {
        (Some(category), own, None) => Total::Category { category, own },
        (None, false, Some(direction)) => Total::Without(direction),
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    match read(&ledger, language, from, through, query.currency, total).await {
        Ok(Some(transactions)) => Json(transactions).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Reading a report's transactions failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Which total's transactions.
#[derive(Clone, Copy, Debug)]
enum Total {
    /// A category's, with its subcategories' unless only its `own`.
    Category { category: i64, own: bool },
    /// Those without a category, their money in or out.
    Without(Direction),
}

/// The row a counted amount is shown on: its account, the amount of the
/// transaction there, its statement text and its payee.
#[derive(sqlx::FromRow)]
struct Row {
    row_id: i64,
    account_id: i64,
    account_name: String,
    transaction_amount: i64,
    statement_text: Option<String>,
    payee: Option<String>,
}

/// A part of a transaction.
#[derive(sqlx::FromRow)]
struct Part {
    txn_id: i64,
    category_id: i64,
    amount: i64,
    currency: String,
    note: Option<String>,
}

/// The transactions behind `total` over the days `from` through
/// `through`, in `currency`; `None` for no such category.
async fn read(
    ledger: &Ledger,
    language: Language,
    from: Date,
    through: Date,
    currency: my_money_types::ReportingCurrency,
    total: Total,
) -> anyhow::Result<Option<ReportTransactions>> {
    let tree = crate::category::load(ledger.pool()).await?;
    let mut counted = match total {
        Total::Category { category, own } => {
            // Itself and, unless only its own, every category under it.
            let categories = match own {
                true => tree.contains(category).then(|| vec![category]),
                false => tree.under(category),
            };
            let Some(categories) = categories else {
                return Ok(None);
            };
            counted(
                ledger,
                &tree,
                from,
                through,
                Selection::Categories(&categories),
                currency,
            )
            .await?
        }
        Total::Without(direction) => {
            let mut counted =
                counted(ledger, &tree, from, through, Selection::Without, currency).await?;
            // On the side the report counts it on.
            let side = match direction {
                Direction::In => Side::Income,
                Direction::Out => Side::Spending,
            };
            counted.amounts.retain(|amount| amount.side == side);
            counted
        }
    };
    // A part of a transaction without a leg has no row to show it on.
    counted.amounts.retain(|amount| amount.row_id.is_some());
    let missing = counted.missing();
    let mut amounts = counted.amounts;
    // The newest first, a transaction's parts in their order.
    amounts.sort_by_key(|amount| std::cmp::Reverse((amount.day, amount.txn_id)));

    let name = |id: i64| tree.path(id, language.shared());
    let row_ids: BTreeSet<i64> = amounts.iter().filter_map(|amount| amount.row_id).collect();
    let rows: HashMap<i64, Row> = sqlx::query_as::<_, Row>(
        "SELECT leg.id AS row_id, leg.account_id, account.name AS account_name, \
                leg.amount AS transaction_amount, leg.statement_text, payee.name AS payee \
         FROM leg JOIN account ON account.id = leg.account_id \
         JOIN txn ON txn.id = leg.txn_id LEFT JOIN payee ON payee.id = txn.payee_id \
         WHERE leg.id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(&row_ids)?)
    .fetch_all(ledger.pool())
    .await?
    .into_iter()
    .map(|row| (row.row_id, row))
    .collect();
    let txn_ids: BTreeSet<i64> = amounts.iter().map(|amount| amount.txn_id).collect();
    let parts: Vec<Part> = sqlx::query_as(
        "SELECT txn_id, category_id, amount, currency, note FROM split \
         WHERE txn_id IN (SELECT value FROM json_each(?)) ORDER BY id",
    )
    .bind(serde_json::to_string(&txn_ids)?)
    .fetch_all(ledger.pool())
    .await?;
    let row_list: Vec<i64> = row_ids.into_iter().collect();
    let may = crate::transfer::may_of_legs(ledger.pool(), &row_list).await?;
    let mut splits: HashMap<i64, Vec<SplitLine>> = HashMap::new();
    for part in parts {
        splits.entry(part.txn_id).or_default().push(SplitLine {
            category_id: part.category_id,
            category: name(part.category_id),
            amount: part.amount,
            currency: part.currency,
            note: part.note,
        });
    }

    let mut lines = Vec::with_capacity(amounts.len());
    for amount in amounts {
        let row_id = amount.row_id.context("a counted amount without a row")?;
        let row = rows
            .get(&row_id)
            .context("a counted amount's row is gone")?;
        let category_guess = match amount.by {
            By::App(guess) => Some(guess),
            By::Owner | By::KMyMoney => None,
        };
        lines.push(ReportLine {
            row_id,
            account_id: row.account_id,
            account_name: row.account_name.clone(),
            date: amount.day.format(DAY_FORMAT)?,
            payee: row.payee.clone(),
            statement_text: row.statement_text.clone(),
            category: amount.category.map(name),
            category_guess: amount.category.and(category_guess),
            amount: amount.amount,
            currency: amount.currency,
            converted: amount.converted,
            transaction_amount: row.transaction_amount,
            splits: splits.get(&amount.txn_id).cloned().unwrap_or_default(),
            may: may.get(&row_id).map(|(_, may)| *may).unwrap_or_default(),
        });
    }
    Ok(Some(ReportTransactions {
        currency,
        total: lines.iter().filter_map(|line| line.converted).sum(),
        lines,
        missing,
    }))
}
