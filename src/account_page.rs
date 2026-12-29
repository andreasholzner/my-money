//! What the owner changes of an account on its page besides its number
//! (US-22) and its statements (US-80): its name, and the depot whose cash
//! account it is (US-92, ADR-0013). A depot has no page of its own: it is
//! linked from its cash account's, and its securities are in the table of
//! all securities (US-61).

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{AccountRename, DepotChoice, NameProblem};

use crate::ledger::{Changing, Ledger};

/// PUT [`my_money_types::ACCOUNT_NAME_ROUTE`].
pub async fn rename(
    State(ledger): State<Ledger>,
    Path(account_id): Path<i64>,
    Json(renamed): Json<AccountRename>,
) -> Response {
    let renamed = ledger.change(async |ledger| name(ledger, account_id, renamed.name.trim()).await);
    match renamed.await {
        Ok(Some(Ok(()))) => StatusCode::NO_CONTENT.into_response(),
        Ok(Some(Err(problem))) => (StatusCode::UNPROCESSABLE_ENTITY, Json(problem)).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Renaming the account {account_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Names the account `account_id` `name`; `None` for no such account or a
/// depot. Within a change, as every change to accounts: the archive's
/// documents are placed under the accounts anew (ADR-0009).
async fn name(
    ledger: &Changing<'_>,
    account_id: i64,
    name: &str,
) -> anyhow::Result<Option<Result<(), NameProblem>>> {
    if !is_account(ledger, account_id).await? {
        return Ok(None);
    }
    if name.is_empty() {
        return Ok(Some(Err(NameProblem::Empty)));
    }
    let taken: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM account WHERE name = ? AND id <> ?)")
            .bind(name)
            .bind(account_id)
            .fetch_one(ledger.pool())
            .await?;
    if taken {
        return Ok(Some(Err(NameProblem::Taken)));
    }
    sqlx::query("UPDATE account SET name = ? WHERE id = ?")
        .bind(name)
        .bind(account_id)
        .execute(ledger.pool())
        .await?;
    Ok(Some(Ok(())))
}

/// PUT [`my_money_types::ACCOUNT_DEPOT_ROUTE`]: the account becomes the
/// cash account of the depot chosen, and of no other; the depot's cash
/// account before is so no longer.
pub async fn choose_depot(
    State(ledger): State<Ledger>,
    Path(account_id): Path<i64>,
    Json(choice): Json<DepotChoice>,
) -> Response {
    let chosen = ledger.change(async |ledger| link(ledger, account_id, choice.depot).await);
    match chosen.await {
        Ok(Some(true)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Some(false)) => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Choosing the depot of the account {account_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Makes the account `account_id` the cash account of `depot` alone, or of
/// none; `None` for no such account or a depot, `false` for a depot that
/// is none.
async fn link(
    ledger: &Changing<'_>,
    account_id: i64,
    depot: Option<i64>,
) -> anyhow::Result<Option<bool>> {
    if !is_account(ledger, account_id).await? {
        return Ok(None);
    }
    if let Some(depot) = depot {
        let is_depot: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM account WHERE id = ? AND depot)")
                .bind(depot)
                .fetch_one(ledger.pool())
                .await?;
        if !is_depot {
            return Ok(Some(false));
        }
    }
    let mut tx = ledger.pool().begin().await?;
    sqlx::query("UPDATE account SET cash_account_id = NULL WHERE cash_account_id = ?")
        .bind(account_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE account SET cash_account_id = ? WHERE id = ?")
        .bind(account_id)
        .bind(depot)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(true))
}

/// Whether `account_id` is an account of the ledger that is no depot: one
/// with a page.
async fn is_account(ledger: &Ledger, account_id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM account WHERE id = ? AND NOT depot)")
        .bind(account_id)
        .fetch_one(ledger.pool())
        .await
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use my_money_types::{
        Overview, TransactionPage, account_depot_path, account_name_path, transactions_path,
    };

    use crate::history::Account;
    use crate::test_app::*;

    /// The owner's accounts and two depots at DKB.
    fn with_depots() -> Vec<Account> {
        let depot = |name: &str| Account {
            depot: true,
            ..account(name, "DKB", None)
        };
        let mut accounts = accounts();
        accounts.push(depot("Fondsdepot"));
        accounts.push(depot("Aktiendepot"));
        accounts
    }

    async fn id_of_account(app: &App, name: &str) -> i64 {
        sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
            .bind(name)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap()
    }

    async fn page(app: &App, id: i64) -> TransactionPage {
        get_json(app, &transactions_path(id)).await
    }

    async fn put(app: &App, path: &str, body: serde_json::Value) -> (StatusCode, String) {
        let response = request(app, "PUT", path, Some(&body)).await;
        (response.status(), text(response).await)
    }

    #[tokio::test]
    async fn an_account_is_renamed_on_its_page_to_a_name_no_other_has() {
        let app = app(&history(accounts())).await;
        let id = id_of_account(&app, "DKB-Cash").await;
        let rename = |name: &str| serde_json::json!({"name": name});

        assert_eq!(
            put(&app, &account_name_path(id), rename("N26 Konto")).await,
            (StatusCode::UNPROCESSABLE_ENTITY, "\"taken\"".into())
        );
        assert_eq!(
            put(&app, &account_name_path(id), rename("  ")).await,
            (StatusCode::UNPROCESSABLE_ENTITY, "\"empty\"".into())
        );
        assert_eq!(
            put(&app, &account_name_path(9999), rename("Neu")).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            put(&app, &account_name_path(id), rename(" DKB Girokonto "))
                .await
                .0,
            StatusCode::NO_CONTENT
        );

        assert_eq!(page(&app, id).await.account.name, "DKB Girokonto");
        let overview: Overview = get_json(&app, my_money_types::OVERVIEW_PATH).await;
        assert!(overview.accounts().any(|a| a.name == "DKB Girokonto"));
        // Its own name again changes nothing.
        assert_eq!(
            put(&app, &account_name_path(id), rename("DKB Girokonto"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_depot_whose_cash_account_an_account_is_is_chosen_on_its_page() {
        let app = app(&history(with_depots())).await;
        let cash = id_of_account(&app, "DKB-Cash").await;
        let other = id_of_account(&app, "N26 Konto").await;
        let fonds = id_of_account(&app, "Fondsdepot").await;
        let aktien = id_of_account(&app, "Aktiendepot").await;
        let choose = |depot: Option<i64>| serde_json::json!({"depot": depot});

        let before = page(&app, cash).await;
        assert_eq!(before.account.depot, None);
        let depots: Vec<&str> = before.depots.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(depots, vec!["Aktiendepot", "Fondsdepot"]);

        assert_eq!(
            put(&app, &account_depot_path(cash), choose(Some(fonds)))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(page(&app, cash).await.account.depot, Some(fonds));
        // Another depot instead: the first is no longer linked to it.
        put(&app, &account_depot_path(cash), choose(Some(aktien))).await;
        assert_eq!(page(&app, cash).await.account.depot, Some(aktien));
        // Chosen for another account, the depot's cash account is that one.
        put(&app, &account_depot_path(other), choose(Some(aktien))).await;
        assert_eq!(page(&app, other).await.account.depot, Some(aktien));
        assert_eq!(page(&app, cash).await.account.depot, None);
        put(&app, &account_depot_path(other), choose(None)).await;
        assert_eq!(page(&app, other).await.account.depot, None);

        // Neither an account that is no depot, nor a depot's own page.
        assert_eq!(
            put(&app, &account_depot_path(cash), choose(Some(other)))
                .await
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            put(&app, &account_depot_path(fonds), choose(Some(aktien)))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        app.ledger.close().await.unwrap();
    }
}
