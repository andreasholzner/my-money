//! The transactions behind a report's total (US-51): those in a category and
//! its subcategories over the report's days, or those without a category,
//! of all accounts, the newest first; of a split transaction only its parts
//! in the category. Each amount is converted as the report converts it, so
//! the lines add up to the report's number.

use std::collections::{BTreeSet, HashMap, HashSet};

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

use super::{DAY_FORMAT, days, without_category};
use crate::language::Language;
use crate::ledger::Ledger;
use crate::reporting_currency::Converter;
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

/// A part or a leg behind the total, with its transaction's row.
#[derive(sqlx::FromRow)]
struct Behind {
    txn_id: i64,
    category_id: Option<i64>,
    origin: Option<String>,
    amount: i64,
    currency: String,
    date: String,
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

/// The categories `category` stands for: itself and, unless only its
/// `own`, every category under it, at every level.
pub(super) async fn with_subcategories(
    ledger: &Ledger,
    category: i64,
    own: bool,
) -> anyhow::Result<Option<Vec<i64>>> {
    let all: Vec<(i64, Option<i64>)> = sqlx::query_as("SELECT id, parent_id FROM category")
        .fetch_all(ledger.pool())
        .await?;
    if !all.iter().any(|(id, _)| *id == category) {
        return Ok(None);
    }
    let mut found = vec![category];
    let mut seen: HashSet<i64> = HashSet::from([category]);
    let mut at = 0;
    while !own && at < found.len() {
        let parent = found[at];
        for (id, _) in all.iter().filter(|(_, up)| *up == Some(parent)) {
            // A loop is followed only once.
            if seen.insert(*id) {
                found.push(*id);
            }
        }
        at += 1;
    }
    Ok(Some(found))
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
    let (first, last) = (from.format(DAY_FORMAT)?, through.format(DAY_FORMAT)?);
    // A transaction's row: on an account the owner browses, not a depot.
    const ROW: &str = "(SELECT row.id FROM leg AS row \
         JOIN account AS on_account ON on_account.id = row.account_id \
         WHERE row.txn_id = txn.id ORDER BY on_account.depot, row.id LIMIT 1)";
    let found: Vec<Behind> = match total {
        Total::Category { category, own } => {
            let Some(categories) = with_subcategories(ledger, category, own).await? else {
                return Ok(None);
            };
            sqlx::query_as(&format!(
                "SELECT txn.id AS txn_id, split.category_id, split.origin, split.amount, \
                        split.currency, txn.date, leg.id AS row_id, leg.account_id, \
                        account.name AS account_name, leg.amount AS transaction_amount, \
                        leg.statement_text, payee.name AS payee \
                 FROM split JOIN txn ON txn.id = split.txn_id \
                 JOIN leg ON leg.id = {ROW} \
                 JOIN account ON account.id = leg.account_id \
                 LEFT JOIN payee ON payee.id = txn.payee_id \
                 WHERE txn.date BETWEEN ?1 AND ?2 \
                   AND split.category_id IN (SELECT value FROM json_each(?3)) \
                 ORDER BY txn.date DESC, txn.id DESC, split.id"
            ))
            .bind(&first)
            .bind(&last)
            .bind(serde_json::to_string(&categories)?)
            .fetch_all(ledger.pool())
            .await?
        }
        Total::Without(direction) => {
            let found: Vec<Behind> = sqlx::query_as(&format!(
                "{} ORDER BY coalesce(leg.date, txn.date) DESC, txn.id DESC, leg.id DESC",
                without_category(
                    "txn.id AS txn_id, NULL AS category_id, NULL AS origin, leg.amount, \
                     account.currency, coalesce(leg.date, txn.date) AS date, \
                     leg.id AS row_id, leg.account_id, account.name AS account_name, \
                     leg.amount AS transaction_amount, leg.statement_text, \
                     (SELECT name FROM payee WHERE payee.id = txn.payee_id) AS payee"
                )
            ))
            .bind(&first)
            .bind(&last)
            .fetch_all(ledger.pool())
            .await?;
            // On the side the report counts it on.
            found
                .into_iter()
                .filter(|leg| match direction {
                    Direction::In => leg.amount > 0,
                    Direction::Out => leg.amount <= 0,
                })
                .collect()
        }
    };

    let names = crate::category::names(ledger, language).await?;
    let name = |id: i64| {
        names
            .get(&id)
            .map(|(name, _)| name.clone())
            .unwrap_or_default()
    };
    let txn_ids: BTreeSet<i64> = found.iter().map(|found| found.txn_id).collect();
    let parts: Vec<Part> = sqlx::query_as(
        "SELECT txn_id, category_id, amount, currency, note FROM split \
         WHERE txn_id IN (SELECT value FROM json_each(?)) ORDER BY id",
    )
    .bind(serde_json::to_string(&txn_ids)?)
    .fetch_all(ledger.pool())
    .await?;
    let rows: Vec<i64> = found.iter().map(|found| found.row_id).collect();
    let may = crate::transfer::may_of_legs(ledger.pool(), &rows).await?;

    let mut converter = Converter::new(ledger, currency);
    let currencies: BTreeSet<&str> = found
        .iter()
        .map(|found| found.currency.as_str())
        .filter(|code| *code != currency.code())
        .collect();
    for code in &currencies {
        converter.prefetch(code, from, through).await;
    }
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

    let (mut total, mut missing, mut lines) = (0, BTreeSet::new(), Vec::new());
    for found in found {
        let converted = converter
            .convert(
                found.amount,
                &found.currency,
                Date::parse(&found.date, DAY_FORMAT)?,
            )
            .await;
        match converted {
            Some(amount) => total += amount,
            None => {
                missing.insert(found.currency.clone());
            }
        }
        let category_guess = match By::of(found.origin.as_deref()) {
            By::App(guess) => Some(guess),
            By::Owner | By::KMyMoney => None,
        };
        lines.push(ReportLine {
            row_id: found.row_id,
            account_id: found.account_id,
            account_name: found.account_name,
            date: found.date,
            payee: found.payee,
            statement_text: found.statement_text,
            category: found.category_id.map(name),
            category_guess: found.category_id.and(category_guess),
            amount: found.amount,
            currency: found.currency,
            converted,
            transaction_amount: found.transaction_amount,
            splits: splits.get(&found.txn_id).cloned().unwrap_or_default(),
            may: may
                .get(&found.row_id)
                .map(|(_, may)| *may)
                .unwrap_or_default(),
        });
    }
    Ok(Some(ReportTransactions {
        currency,
        lines,
        total,
        missing: missing.into_iter().collect(),
    }))
}
