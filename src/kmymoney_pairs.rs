//! The app's side of the check against KMyMoney (US-29): the route the
//! check command sends its pairs to, a statement's transaction with
//! KMyMoney's payee and category. The app keeps them all to learn from
//! (US-35, US-38, US-39), and takes KMyMoney's category over onto the
//! imported transactions of January–March 2025, marked as taken from
//! KMyMoney. The history itself is not changed.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use crate::history::category_names;
use crate::ledger::Ledger;

/// A split's `origin` when its category was taken over from KMyMoney.
pub const KMYMONEY_ORIGIN: &str = "kmymoney";

/// Where the check command sends the pairs. The API key opens it, as the
/// command runs without a login.
pub const PATH: &str = "/api/kmymoney-pairs";

/// Every pair the check found: what was sent before is replaced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Pairs {
    pub pairs: Vec<Pair>,
}

/// A statement's transaction and the KMyMoney transaction it paired with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pair {
    /// The account's name, as KMyMoney and the ledger have it.
    pub account: String,
    /// The bank whose statement it is, as the app names it: its text is
    /// cleaned by that bank's rules (US-35).
    pub bank: String,
    /// The booking date, `YYYY-MM-DD`.
    pub date: String,
    /// In the account's currency, negative for money out.
    pub amount: i64,
    /// As the importer read it.
    pub statement_text: String,
    /// KMyMoney's.
    pub payee: Option<String>,
    /// KMyMoney's categories, none for a transfer.
    pub splits: Vec<PairSplit>,
    /// Whether its category is taken over onto the imported transaction.
    pub take_over: bool,
}

/// A part of the KMyMoney transaction in one category: negative for
/// spending.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairSplit {
    /// `Parent:Name`, in German, as the conversion's figures name it.
    pub category: String,
    pub amount: i64,
    pub currency: String,
}

/// What became of the pairs, for the command to print.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Taken {
    /// Pairs kept to learn from: all of them.
    pub kept: usize,
    /// Imported transactions that now have KMyMoney's category.
    pub taken_over: usize,
    /// Pairs to take over whose imported transaction is not in the ledger,
    /// as its statement is not imported.
    pub not_in_ledger: usize,
    /// Imported transactions whose category the owner set, left as it is.
    pub set_by_the_owner: usize,
}

/// POST [`PATH`]: keeps the pairs in place of those sent before, and takes
/// KMyMoney's categories over where asked. Answers 200 with [`Taken`], or
/// 422 naming an account or category the ledger does not have; then
/// nothing changes.
pub async fn take(State(ledger): State<Ledger>, Json(pairs): Json<Pairs>) -> Response {
    // A change of its own: not while a statement is imported, which may
    // replace the transactions.
    let result = ledger
        .change(async |ledger| {
            let mut tx = ledger.pool().begin().await?;
            let taken = take_in(&mut tx, &pairs).await?;
            if taken.is_ok() {
                tx.commit().await?;
            }
            Ok(taken)
        })
        .await;
    match result {
        Ok(Ok(taken)) => Json(taken).into_response(),
        Ok(Err(unknown)) => (StatusCode::UNPROCESSABLE_ENTITY, unknown).into_response(),
        Err(error) => {
            tracing::error!("Taking over KMyMoney's pairs failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn take_in(tx: &mut SqliteConnection, pairs: &Pairs) -> sqlx::Result<Result<Taken, String>> {
    let accounts: HashMap<String, i64> = sqlx::query_as("SELECT name, id FROM account")
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
    let categories: HashMap<String, i64> = category_names(&mut *tx)
        .await?
        .into_iter()
        .map(|(id, name)| (name, id))
        .collect();
    for pair in &pairs.pairs {
        if !accounts.contains_key(&pair.account) {
            return Ok(Err(format!("the ledger has no account {:?}", pair.account)));
        }
        if let Some(split) = pair
            .splits
            .iter()
            .find(|s| !categories.contains_key(&s.category))
        {
            return Ok(Err(format!(
                "the ledger has no category {:?}",
                split.category
            )));
        }
    }

    sqlx::query("DELETE FROM kmymoney_pair")
        .execute(&mut *tx)
        .await?;
    let mut taken = Taken::default();
    let mut used = HashSet::new();
    for pair in &pairs.pairs {
        let account = accounts[&pair.account];
        let category = match pair.splits.as_slice() {
            [one] => Some(categories[&one.category]),
            _ => None,
        };
        sqlx::query(
            "INSERT INTO kmymoney_pair \
             (account_id, bank, date, amount, statement_text, payee, category_id) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(account)
        .bind(&pair.bank)
        .bind(&pair.date)
        .bind(pair.amount)
        .bind(&pair.statement_text)
        .bind(&pair.payee)
        .bind(category)
        .execute(&mut *tx)
        .await?;
        taken.kept += 1;
        if !pair.take_over {
            continue;
        }

        // The imported transaction, one not paired already where several
        // are alike.
        let candidates: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT leg.id, leg.txn_id FROM leg JOIN txn ON txn.id = leg.txn_id \
             WHERE leg.account_id = ? AND coalesce(leg.date, txn.date) = ? AND leg.amount = ? \
               AND leg.statement_text = ? AND leg.source = 'statement' \
             ORDER BY leg.id",
        )
        .bind(account)
        .bind(&pair.date)
        .bind(pair.amount)
        .bind(&pair.statement_text)
        .fetch_all(&mut *tx)
        .await?;
        let Some((leg, _)) = candidates.into_iter().find(|(_, txn)| !used.contains(txn)) else {
            taken.not_in_ledger += 1;
            continue;
        };
        // KMyMoney's category says it is no transfer: one the app matched
        // (US-44) is taken apart, and the category goes to this leg alone.
        let txn = crate::transfer::leave_transfer(tx, leg).await?;
        used.insert(txn);
        // A category the owner set, or a transfer the owner made or set
        // (US-47), stays.
        let set_by_the_owner: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM split WHERE txn_id = ?1 AND origin IS NULL) \
                 OR EXISTS (SELECT 1 FROM leg WHERE txn_id = ?1 AND status = 'joined') \
                 OR EXISTS (SELECT 1 FROM leg WHERE txn_id = ?1 \
                            AND transfer_to IS NOT NULL AND transfer_to_derived = 0)",
        )
        .bind(txn)
        .fetch_one(&mut *tx)
        .await?;
        if set_by_the_owner {
            taken.set_by_the_owner += 1;
            continue;
        }
        sqlx::query("DELETE FROM split WHERE txn_id = ? AND origin = ?")
            .bind(txn)
            .bind(KMYMONEY_ORIGIN)
            .execute(&mut *tx)
            .await?;
        for split in &pair.splits {
            sqlx::query(
                "INSERT INTO split (txn_id, category_id, amount, currency, origin) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(txn)
            .bind(categories[&split.category])
            .bind(split.amount)
            .bind(&split.currency)
            .bind(KMYMONEY_ORIGIN)
            .execute(&mut *tx)
            .await?;
        }
        if !pair.splits.is_empty() {
            taken.taken_over += 1;
        }
    }
    Ok(Ok(taken))
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use my_money_types::{Categorized, TransactionPage, transactions_path};

    use super::*;
    use crate::config::Password;
    use crate::history::{Category, History};
    use crate::test_app::{self, App, sample};

    /// The owner's accounts, with the categories `Lebensmittel` and
    /// `Gehalt`, and the DNB current account's statement of January 2025
    /// imported.
    async fn app() -> (App, String) {
        let category = |name: &str| Category {
            name_de: name.into(),
            name_no: format!("{name} (no)"),
            parent: None,
        };
        let history = History {
            accounts: test_app::accounts(),
            categories: vec![category("Lebensmittel"), category("Gehalt")],
            ..History::default()
        };
        let app = test_app::app(&history).await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let auth = crate::auth::Auth::new(app.ledger.clone(), Password::new("x".into()).unwrap());
        let key = auth.make_api_key().await.unwrap().as_str().to_string();
        (app, key)
    }

    /// The pair of the January statement's transaction of `amount`, as
    /// the importer reads it, in `category`.
    fn pair(amount: i64, category: Option<&str>, take_over: bool) -> Pair {
        let read = crate::import::read(&sample("dnb-current"))
            .unwrap()
            .result
            .unwrap();
        let printed = read
            .transactions
            .iter()
            .find(|t| t.amount == amount)
            .unwrap();
        Pair {
            account: "DNB brukskonto".into(),
            bank: "DNB".into(),
            date: printed.booking_date.clone(),
            amount,
            statement_text: printed.statement_text.clone(),
            payee: Some("Kmymoney's payee".into()),
            splits: category
                .map(|category| PairSplit {
                    category: category.into(),
                    amount,
                    currency: "NOK".into(),
                })
                .into_iter()
                .collect(),
            take_over,
        }
    }

    async fn send_pairs(app: &App, key: &str, pairs: Vec<Pair>) -> axum::response::Response {
        let request = Request::post(PATH)
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&Pairs { pairs }).unwrap()))
            .unwrap();
        test_app::send(&app.router, request).await
    }

    /// The current account's transactions: amount, category, and whether
    /// it was taken from KMyMoney.
    async fn categories(app: &App) -> Vec<(i64, Categorized, bool)> {
        let id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = 'DNB brukskonto'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
        page.rows
            .into_iter()
            .map(|row| (row.amount, row.category, row.category_from_kmymoney))
            .collect()
    }

    fn one(name: &str) -> Categorized {
        Categorized::One { name: name.into() }
    }

    #[tokio::test]
    async fn kmymoneys_category_is_taken_over_onto_the_imported_transaction_marked_as_such() {
        let (app, key) = app().await;

        let response = send_pairs(
            &app,
            &key,
            vec![
                pair(-43_00, Some("Lebensmittel"), true),
                pair(42_683_21, Some("Gehalt"), true),
                // Of the years before: kept to learn from only.
                pair(-100_00, Some("Lebensmittel"), false),
            ],
        )
        .await;

        assert_eq!(response.status(), StatusCode::OK);
        let categories = categories(&app).await;
        assert!(categories.contains(&(-43_00, one("Lebensmittel"), true)));
        assert!(categories.contains(&(42_683_21, one("Gehalt"), true)));
        // Not taken over: at most proposed, from the one taken over (US-39).
        assert!(
            categories
                .iter()
                .any(|(amount, _, taken)| *amount == -100_00 && !taken)
        );
    }

    #[tokio::test]
    async fn a_category_the_owner_set_stays_and_sending_again_takes_over_only_once() {
        let (app, key) = app().await;
        // The owner's own category, as the controls to set one will (US-41).
        sqlx::query(
            "INSERT INTO split (txn_id, category_id, amount, currency) \
             SELECT leg.txn_id, (SELECT id FROM category WHERE name_de = 'Gehalt'), -43_00, 'NOK' \
             FROM leg WHERE leg.amount = -4300",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap();
        let pairs = || {
            vec![
                pair(-43_00, Some("Lebensmittel"), true),
                pair(-100_00, Some("Lebensmittel"), true),
            ]
        };

        send_pairs(&app, &key, pairs()).await;
        let response = send_pairs(&app, &key, pairs()).await;

        let taken: Taken = serde_json::from_str(&test_app::text(response).await).unwrap();
        assert_eq!(
            taken,
            Taken {
                kept: 2,
                taken_over: 1,
                not_in_ledger: 0,
                set_by_the_owner: 1,
            }
        );
        let categories = categories(&app).await;
        assert!(categories.contains(&(-43_00, one("Gehalt"), false)));
        assert!(categories.contains(&(-100_00, one("Lebensmittel"), true)));
    }

    #[tokio::test]
    async fn a_pair_of_a_statement_not_imported_is_counted_and_kept() {
        let (app, key) = app().await;
        let mut february = pair(-43_00, Some("Lebensmittel"), true);
        february.date = "2025-02-03".into();

        let response = send_pairs(&app, &key, vec![february]).await;

        let taken: Taken = serde_json::from_str(&test_app::text(response).await).unwrap();
        assert_eq!((taken.kept, taken.not_in_ledger), (1, 1));
    }

    #[tokio::test]
    async fn a_category_or_account_the_ledger_lacks_is_refused_and_nothing_changes() {
        let (app, key) = app().await;
        let mut elsewhere = pair(-100_00, Some("Lebensmittel"), true);
        elsewhere.account = "Sparbuch".into();

        for wrong in [pair(-100_00, Some("Wohnen:Strom"), true), elsewhere] {
            let response = send_pairs(
                &app,
                &key,
                vec![pair(-43_00, Some("Lebensmittel"), true), wrong],
            )
            .await;

            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        }
        assert!(
            categories(&app)
                .await
                .iter()
                .all(|row| row.1 == Categorized::None)
        );
    }

    #[tokio::test]
    async fn only_the_api_key_opens_it() {
        let (app, _) = app().await;

        let response = send_pairs(&app, "made-up", vec![]).await;

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn converting_again_still_works_after_the_check() {
        let (app, key) = app().await;
        send_pairs(&app, &key, vec![pair(-43_00, Some("Lebensmittel"), true)]).await;
        let history = History {
            accounts: test_app::accounts(),
            ..History::default()
        };

        let converted = crate::conversion::put(&app.ledger, &history).await;

        converted.unwrap();
    }
}
