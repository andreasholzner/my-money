//! Flagging the statements that fail a check (US-34): one that does not add
//! up (US-31), does not continue the statement before it (US-32) or, as the
//! account's first, KMyMoney's balance (US-33), is imported anyway and
//! flagged until its check passes. The owner may accept a failed check of
//! continuity or against KMyMoney with a reason of their own, an
//! interpretation, and take that back; one that does not add up cannot be
//! accepted, since only a fixed importer clears it.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{Acceptance, Check};

use super::continuity;
use crate::ledger::Ledger;

/// Why a failed check was not accepted.
enum NotAccepted {
    /// No importer read the statement.
    NoStatement,
    /// The check does not fail, or no reason was given.
    Refused,
}

/// PUT [`my_money_types::ACCEPTED_ROUTE`].
pub async fn accept(
    State(ledger): State<Ledger>,
    Path((document, check)): Path<(i64, String)>,
    Json(acceptance): Json<Acceptance>,
) -> Response {
    let Some(check) = Check::from_code(&check) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let reason = acceptance.reason.trim().to_string();
    let accepted = ledger
        .change(async |ledger| {
            let Some(account) = account_of(ledger, document).await? else {
                return Ok(Err(NotAccepted::NoStatement));
            };
            let found = continuity::continuity(ledger, document, account).await?;
            let Some(difference) = found.difference(check).filter(|_| !reason.is_empty()) else {
                return Ok(Err(NotAccepted::Refused));
            };
            sqlx::query(
                "INSERT OR REPLACE INTO statement_check_accepted \
                     (document_id, check_kind, difference, reason) VALUES (?, ?, ?, ?)",
            )
            .bind(document)
            .bind(check.code())
            .bind(difference)
            .bind(&reason)
            .execute(ledger.pool())
            .await?;
            Ok(Ok(()))
        })
        .await;
    match accepted {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(NotAccepted::NoStatement)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(NotAccepted::Refused)) => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Err(error) => {
            tracing::error!("Accepting a check of the statement {document} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// DELETE [`my_money_types::ACCEPTED_ROUTE`]: the check is flagged again if
/// it still fails.
pub async fn take_back(
    State(ledger): State<Ledger>,
    Path((document, check)): Path<(i64, String)>,
) -> Response {
    let Some(check) = Check::from_code(&check) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let taken_back = ledger
        .change(async |ledger| {
            sqlx::query(
                "DELETE FROM statement_check_accepted WHERE document_id = ? AND check_kind = ?",
            )
            .bind(document)
            .bind(check.code())
            .execute(ledger.pool())
            .await?;
            Ok(())
        })
        .await;
    match taken_back {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => {
            tracing::error!("Taking back a check of the statement {document} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The account an importer read the statement `document` for, if one did.
async fn account_of(ledger: &Ledger, document: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT account_id FROM statement_import WHERE document_id = ? AND importer IS NOT NULL",
    )
    .bind(document)
    .fetch_optional(ledger.pool())
    .await
}

#[cfg(test)]
mod http_tests {
    use crate::test_app::*;
    use my_money_types::{
        Check, FLAGGED_PATH, FlaggedStatements, THINGS_TO_DO_PATH, ThingToDo, ThingsToDo,
        accepted_path,
    };

    /// March's statement of the DNB current account: January's sample, its
    /// period and balances changed, so it does not continue January's.
    fn march() -> Vec<u8> {
        changed_all(
            "dnb-current",
            &[
                ("Ny saldo per 31.01.2025", "Ny saldo per 31.03.2025"),
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 28.02.2025",
                ),
                ("NOK 33.952,25", "NOK 77.165,41"),
                ("NOK 12.345,67", "NOK 55.558,83"),
            ],
        )
    }

    /// The flagged statements as listed: their ids, in order.
    async fn flagged(app: &App) -> Vec<i64> {
        let listed: FlaggedStatements = get_json(app, FLAGGED_PATH).await;
        listed
            .statements
            .iter()
            .map(|flagged| {
                assert_eq!(
                    (flagged.bank.as_str(), flagged.account.as_str()),
                    ("DNB", "DNB brukskonto")
                );
                assert!(flagged.import.flagged(), "{flagged:?}");
                flagged.statement.id
            })
            .collect()
    }

    /// The line of the flagged statements, if it is due.
    async fn line(app: &App) -> Option<ThingToDo> {
        let things: ThingsToDo = get_json(app, THINGS_TO_DO_PATH).await;
        things
            .lines
            .into_iter()
            .find(|line| matches!(line, ThingToDo::Flagged { .. }))
    }

    #[tokio::test]
    async fn the_statements_failing_a_check_are_listed_by_period_and_counted_in_the_things_to_do() {
        let app = app(&history(accounts())).await;
        // January's does not add up; March's does not continue it.
        let january = changed("dnb-current", "43,00", "43,01");
        let march = march();
        assert_eq!(line(&app).await, None);

        upload(&app, &[("mars.pdf", &march), ("januar.pdf", &january)]).await;

        assert_eq!(
            flagged(&app).await,
            vec![id_of(&app, &january).await, id_of(&app, &march).await]
        );
        assert_eq!(line(&app).await, Some(ThingToDo::Flagged { statements: 2 }));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_whose_failed_check_is_accepted_is_not_listed() {
        let app = app(&history(accounts())).await;
        let march = march();
        upload(
            &app,
            &[("januar.pdf", &sample("dnb-current")), ("mars.pdf", &march)],
        )
        .await;

        request(
            &app,
            "PUT",
            &accepted_path(id_of(&app, &march).await, Check::Continuity),
            Some(&serde_json::json!({ "reason": "No statement for February" })),
        )
        .await;

        assert_eq!(flagged(&app).await, Vec::<i64>::new());
        assert_eq!(line(&app).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn not_adding_up_is_no_check_to_accept() {
        let app = app(&history(accounts())).await;
        let january = changed("dnb-current", "43,00", "43,01");
        upload(&app, &[("januar.pdf", &january)]).await;

        let path = accepted_path(id_of(&app, &january).await, Check::Continuity)
            .replace("continuity", "completeness");
        let refused = request(
            &app,
            "PUT",
            &path,
            Some(&serde_json::json!({ "reason": "Looks fine" })),
        )
        .await;

        assert_eq!(refused.status(), axum::http::StatusCode::NOT_FOUND);
        assert_eq!(flagged(&app).await, vec![id_of(&app, &january).await]);
        app.ledger.close().await.unwrap();
    }
}
