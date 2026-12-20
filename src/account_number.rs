//! An account's number and IBAN, corrected on its page (US-22). A statement
//! the app recognized is filed under the account whose number it prints,
//! found anew each time: corrected, the account's statements follow their
//! numbers, and one whose number belongs to no account any more waits in
//! the list to file. Their files stay where they are, filed by the numbers
//! they print; a document filed by hand under the account moves to the
//! folder of its new number.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{AccountNumber, NumberProblem};

use crate::archive::{self, has_number};
use crate::ledger::Ledger;

/// PUT [`my_money_types::ACCOUNT_NUMBER_ROUTE`]: sets the account's number
/// and IBAN, as the owner corrected them; `404` for a depot or no account.
pub async fn correct(
    State(ledger): State<Ledger>,
    Path(account_id): Path<i64>,
    Json(corrected): Json<AccountNumber>,
) -> Response {
    match set(&ledger, account_id, corrected).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(NotSet::NoSuchAccount)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(NotSet::Problem(problem))) => {
            (StatusCode::UNPROCESSABLE_ENTITY, Json(problem)).into_response()
        }
        Err(error) => {
            tracing::error!("Correcting the number of the account {account_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Why an account's number was not set.
enum NotSet {
    /// No account of that id, or a depot, which has no page.
    NoSuchAccount,
    Problem(NumberProblem),
}

/// Sets the account's number and IBAN; the documents filed by hand under it
/// move to the folder of its new number, as filing them now would put them.
async fn set(
    ledger: &Ledger,
    account_id: i64,
    corrected: AccountNumber,
) -> anyhow::Result<Result<(), NotSet>> {
    // Not while a document is filed: it goes by the numbers.
    let _filing = ledger.filing().lock().await;
    let accounts = archive::accounts(ledger).await?;
    if !accounts.iter().any(|a| a.id == account_id && !a.depot) {
        return Ok(Err(NotSet::NoSuchAccount));
    }
    let given = |text: Option<String>| {
        text.map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let (number, iban) = (given(corrected.number), given(corrected.iban));
    // A number another account has would file a statement under either.
    let taken = accounts
        .iter()
        .filter(|a| a.id != account_id)
        .find(|other| {
            [&other.number, &other.iban]
                .into_iter()
                .flatten()
                .any(|own| {
                    number.as_ref().is_some_and(|n| has_number(own, n, ""))
                        || iban.as_ref().is_some_and(|i| has_number(own, i, i))
                })
        });
    if let Some(other) = taken {
        return Ok(Err(NotSet::Problem(NumberProblem::Taken {
            account: other.name.clone(),
        })));
    }
    sqlx::query("UPDATE account SET number = ?, iban = ? WHERE id = ?")
        .bind(number)
        .bind(iban)
        .bind(account_id)
        .execute(ledger.pool())
        .await?;

    let accounts = archive::accounts(ledger).await?;
    let account = accounts
        .iter()
        .find(|a| a.id == account_id)
        .expect("the account is there still");
    let by_hand: Vec<archive::Document> =
        sqlx::query_as("SELECT * FROM document WHERE filing = 'by_hand' AND account = ?")
            .bind(&account.name)
            .fetch_all(ledger.pool())
            .await?;
    for document in by_hand {
        let Some(filing) = document.filed_by_hand() else {
            continue;
        };
        let path = archive::free_path(
            ledger,
            &archive::by_hand_path(&filing.bank, Some(account), &filing.kind),
            Some(&document.path),
        )
        .await?;
        archive::move_file(ledger, &document.path, &path, || async {
            sqlx::query("UPDATE document SET path = ? WHERE id = ?")
                .bind(&path)
                .bind(document.id)
                .execute(ledger.pool())
                .await?;
            Ok(())
        })
        .await?;
    }
    // Statements follow their numbers, their imported transactions with
    // them (US-23).
    crate::import::catch_up_locked(ledger).await?;
    Ok(Ok(()))
}

#[cfg(test)]
mod tests {
    use crate::test_app::*;
    use axum::http::StatusCode;
    use my_money_types::{
        Filing, Kind, NumberProblem, Overview, Period, Place, ReadDocument, TO_FILE_PATH, ToFile,
        TransactionPage, account_number_path, transactions_path,
    };

    async fn id_of_account(app: &App, name: &str) -> i64 {
        let overview: Overview = get_json(app, my_money_types::OVERVIEW_PATH).await;
        overview
            .accounts()
            .find(|account| account.name == name)
            .unwrap_or_else(|| panic!("no account {name}"))
            .id
    }

    async fn correct(
        app: &App,
        id: i64,
        number: Option<&str>,
        iban: Option<&str>,
    ) -> (StatusCode, String) {
        let body = serde_json::json!({"number": number, "iban": iban});
        let response = request(app, "PUT", &account_number_path(id), Some(&body)).await;
        (response.status(), text(response).await)
    }

    /// Where the document with the bytes `of` is, as an upload of it again
    /// says.
    async fn place_of(app: &App, of: &[u8]) -> Place {
        match &upload(app, &[("igjen.pdf", of)]).await[0].outcome {
            my_money_types::Outcome::AlreadyThere { place, .. } => place.clone(),
            outcome => panic!("{outcome:?}"),
        }
    }

    fn dkb_period() -> Kind {
        Kind::Statement(Period {
            start: Some("2023-07-05".into()),
            end: "2023-10-04".into(),
        })
    }

    #[tokio::test]
    async fn a_corrected_number_takes_the_accounts_statements_with_it() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("dkb.pdf", &sample("dkb-new"))]).await;
        let dkb = id_of_account(&app, "DKB-Cash").await;
        let cash = id_of_account(&app, "Bargeld").await;

        // DKB's account has a wrong number: its statement waits to be filed.
        assert_eq!(
            correct(&app, dkb, Some(" 1012345679 "), Some("")).await.0,
            StatusCode::NO_CONTENT
        );
        let page: TransactionPage = get_json(&app, &transactions_path(dkb)).await;
        assert_eq!(
            (page.account.number.as_deref(), page.account.iban.as_deref()),
            (Some("1012345679"), None)
        );
        assert_eq!(
            place_of(&app, &sample("dkb-new")).await,
            Place::ToFile(Some(ReadDocument {
                bank: "DKB".into(),
                number: "1012345678".into(),
                kind: dkb_period(),
            }))
        );
        let list: ToFile = get_json(&app, TO_FILE_PATH).await;
        assert_eq!(list.documents.len(), 1);

        // Given to another account, the number takes the statement there.
        assert_eq!(
            correct(&app, cash, None, Some("DE22 1203 0000 1012 3456 78"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            place_of(&app, &sample("dkb-new")).await,
            Place::Filed(Filing {
                bank: "DKB".into(),
                account: Some("Bargeld".into()),
                kind: dkb_period(),
            })
        );
        // The file stays where it is: filed by the statement's own IBAN.
        assert_eq!(
            archive(&app).await,
            vec!["DKB/DE22120300001012345678/2023-07-05_2023-10-04.pdf"]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_filed_by_hand_under_the_account_moves_to_its_new_numbers_folder() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let letter = id_of(&app, &bank_document()).await;
        let how = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        let filed = request(
            &app,
            "POST",
            &my_money_types::filing_path(letter),
            Some(&how),
        )
        .await;
        assert_eq!(filed.status(), StatusCode::NO_CONTENT);
        assert_eq!(archive(&app).await, vec!["DNB/12345678903/2025-02-20.pdf"]);
        let current = id_of_account(&app, "DNB brukskonto").await;

        assert_eq!(
            correct(&app, current, Some("1234.56.78904"), None).await.0,
            StatusCode::NO_CONTENT
        );

        assert_eq!(archive(&app).await, vec!["DNB/12345678904/2025-02-20.pdf"]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_number_another_account_has_is_refused_and_changes_nothing() {
        let app = app(&history(accounts())).await;
        let cash = id_of_account(&app, "Bargeld").await;

        // The DNB current account's number, within an IBAN.
        let (status, body) = correct(&app, cash, None, Some("NO12 1234 5678 903")).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            serde_json::from_str::<NumberProblem>(&body).unwrap(),
            NumberProblem::Taken {
                account: "DNB brukskonto".into()
            }
        );
        let page: TransactionPage = get_json(&app, &transactions_path(cash)).await;
        assert_eq!((page.account.number, page.account.iban), (None, None));
        // An account keeps its own number.
        let current = id_of_account(&app, "DNB brukskonto").await;
        assert_eq!(
            correct(
                &app,
                current,
                Some("1234.56.78903"),
                Some("NO1212345678903")
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_depot_or_an_unknown_account_has_no_number_here() {
        let mut accounts = accounts();
        accounts.push(crate::history::Account {
            depot: true,
            ..account("Depot", "DNB", None)
        });
        let app = app(&history(accounts)).await;
        let depot: i64 = sqlx::query_scalar("SELECT id FROM account WHERE depot")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();

        for id in [depot, 9999] {
            assert_eq!(
                correct(&app, id, Some("1"), None).await.0,
                StatusCode::NOT_FOUND
            );
        }
        app.ledger.close().await.unwrap();
    }
}
