//! Reviewing transfers (US-47): the list of proposed transfers, each leg
//! with its candidates, one confirmed or all rejected; two transactions
//! joined into a transfer by hand, and a transfer undone; a transaction set
//! to be a transfer to another of the owner's accounts instead of a
//! category. The changes to the ledger are in [`crate::transfer`].

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{
    ProposedTransfer, ProposedTransfers, TransferCandidates, TransferJoin, TransferLeg, TransferTo,
};
use sqlx::SqliteConnection;

use crate::ledger::Ledger;
use crate::transfer::{self, NotChanged};

/// How many days apart two transactions joined by hand may be booked, at
/// most, to be offered.
const CANDIDATE_DAYS: i64 = 14;

/// GET [`my_money_types::PROPOSED_TRANSFERS_PATH`].
pub async fn list(State(ledger): State<Ledger>) -> Response {
    match proposed(&ledger).await {
        Ok(proposed) => Json(proposed).into_response(),
        Err(error) => {
            tracing::error!("Reading the proposed transfers failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// How many transfers are proposed, for the things to do.
pub async fn count(ledger: &Ledger) -> anyhow::Result<u64> {
    let mut tx = ledger.pool().acquire().await?;
    let pairs = transfer::proposed(&mut tx).await?;
    Ok(transfer::group_proposals(&pairs).len() as u64)
}

/// The proposed transfers, the newest leg first; its candidates the
/// closest in date first.
pub async fn proposed(ledger: &Ledger) -> anyhow::Result<ProposedTransfers> {
    let mut tx = ledger.pool().acquire().await?;
    let pairs = transfer::proposed(&mut tx).await?;
    let groups = transfer::group_proposals(&pairs);
    let ids: Vec<i64> = pairs.iter().flat_map(|&(out, into)| [out, into]).collect();
    let legs = legs(&mut tx, &ids).await?;
    let mut transfers: Vec<ProposedTransfer> = groups
        .into_iter()
        .filter_map(|(leg, candidates)| {
            let leg = legs.get(&leg)?.clone();
            let mut candidates: Vec<TransferLeg> = candidates
                .iter()
                .filter_map(|id| legs.get(id).cloned())
                .collect();
            candidates.sort_by_key(|candidate| (days_apart(&leg, candidate), candidate.id));
            Some(ProposedTransfer { leg, candidates })
        })
        .collect();
    transfers.sort_by(|a, b| (&b.leg.date, b.leg.id).cmp(&(&a.leg.date, a.leg.id)));
    Ok(ProposedTransfers { transfers })
}

/// How many days apart two legs are booked; very many if a date cannot be
/// read.
fn days_apart(a: &TransferLeg, b: &TransferLeg) -> i64 {
    match (transfer::julian_day(&a.date), transfer::julian_day(&b.date)) {
        (Some(a), Some(b)) => (a - b).abs(),
        _ => i64::MAX,
    }
}

/// The legs `ids`, by id.
pub(crate) async fn legs(
    tx: &mut SqliteConnection,
    ids: &[i64],
) -> anyhow::Result<HashMap<i64, TransferLeg>> {
    let rows: Vec<LegRow> = sqlx::query_as(&format!(
        "{LEG_ROW} WHERE leg.id IN (SELECT value FROM json_each(?))"
    ))
    .bind(serde_json::to_string(ids)?)
    .fetch_all(&mut *tx)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row.into())).collect())
}

/// A leg as [`TransferLeg`] shows it, selected by [`LEG_ROW`].
#[derive(sqlx::FromRow)]
struct LegRow {
    id: i64,
    account_id: i64,
    account_name: String,
    date: String,
    amount: i64,
    currency: String,
    statement_text: Option<String>,
}

const LEG_ROW: &str = "SELECT leg.id, leg.account_id, account.name AS account_name, \
            coalesce(leg.date, txn.date) AS date, leg.amount, account.currency, \
            leg.statement_text \
     FROM leg JOIN txn ON txn.id = leg.txn_id JOIN account ON account.id = leg.account_id";

impl From<LegRow> for TransferLeg {
    fn from(row: LegRow) -> TransferLeg {
        TransferLeg {
            id: row.id,
            account_id: row.account_id,
            account_name: row.account_name,
            date: row.date,
            amount: row.amount,
            currency: row.currency,
            statement_text: row.statement_text,
        }
    }
}

/// GET [`my_money_types::TRANSFER_CANDIDATES_ROUTE`].
pub async fn candidates(State(ledger): State<Ledger>, Path(row_id): Path<i64>) -> Response {
    match candidates_of(&ledger, row_id).await {
        Ok(Some(rows)) => Json(TransferCandidates { rows }).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!(
                "Reading the transfer candidates of the row {row_id} failed: {error:#}"
            );
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The rows the row `row_id` may be joined with by hand: imported
/// transactions of their own on another account, in the other direction,
/// booked at most [`CANDIDATE_DAYS`] apart, the closest in date first.
/// None for a row that cannot be joined itself.
async fn candidates_of(ledger: &Ledger, row_id: i64) -> anyhow::Result<Option<Vec<TransferLeg>>> {
    let mut tx = ledger.pool().acquire().await?;
    let Some(row) = legs(&mut tx, &[row_id]).await?.remove(&row_id) else {
        return Ok(None);
    };
    // Those the owner may join, as transfer::may says.
    let alone = format!(
        "leg.source = 'statement' AND leg.status NOT IN {} \
         AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = leg.txn_id)",
        crate::transfer::IN_TRANSFER
    );
    let joinable = crate::transfer::may_of(&mut tx, row_id)
        .await?
        .is_some_and(|may| may.join);
    if !joinable || row.amount == 0 {
        return Ok(Some(Vec::new()));
    }
    let rows: Vec<LegRow> = sqlx::query_as(&format!(
        "{LEG_ROW} WHERE {alone} AND leg.account_id <> ?1 \
           AND (leg.amount > 0) = (?2 < 0) AND leg.amount <> 0 \
           AND abs(julianday(coalesce(leg.date, txn.date)) - julianday(?3)) <= ?4"
    ))
    .bind(row.account_id)
    .bind(row.amount)
    .bind(&row.date)
    .bind(CANDIDATE_DAYS)
    .fetch_all(&mut *tx)
    .await?;
    let mut rows: Vec<TransferLeg> = rows.into_iter().map(TransferLeg::from).collect();
    rows.sort_by_key(|candidate| {
        (
            days_apart(&row, candidate),
            (candidate.amount + row.amount).abs(),
            candidate.id,
        )
    });
    Ok(Some(rows))
}

/// POST [`my_money_types::TRANSFER_ROUTE`]: confirms a proposal, or joins
/// two rows by hand.
pub async fn join(
    State(ledger): State<Ledger>,
    Path(row_id): Path<i64>,
    Json(join): Json<TransferJoin>,
) -> Response {
    change(&ledger, "Joining a transfer", row_id, async |tx| {
        transfer::join_by_owner(tx, row_id, join.other).await
    })
    .await
}

/// DELETE [`my_money_types::TRANSFER_ROUTE`]: undoes a transfer.
pub async fn undo(State(ledger): State<Ledger>, Path(row_id): Path<i64>) -> Response {
    change(&ledger, "Undoing a transfer", row_id, async |tx| {
        transfer::undo(tx, row_id).await
    })
    .await
}

/// POST [`my_money_types::NOT_TRANSFER_ROUTE`]: rejects a leg as a
/// transfer.
pub async fn reject(State(ledger): State<Ledger>, Path(row_id): Path<i64>) -> Response {
    change(&ledger, "Rejecting a transfer", row_id, async |tx| {
        transfer::reject(tx, row_id).await
    })
    .await
}

/// PUT [`my_money_types::TRANSFER_TO_ROUTE`]: sets a row to be a transfer
/// to another account.
pub async fn set_to(
    State(ledger): State<Ledger>,
    Path(row_id): Path<i64>,
    Json(to): Json<TransferTo>,
) -> Response {
    change(&ledger, "Setting a transfer", row_id, async |tx| {
        transfer::set_transfer_to(tx, row_id, to.account_id).await
    })
    .await
}

/// Makes the owner's change `change` to the row `row_id`'s transfer in one
/// change to the ledger, kept only if it could be made.
async fn change(
    ledger: &Ledger,
    what: &str,
    row_id: i64,
    change: impl AsyncFnOnce(&mut SqliteConnection) -> sqlx::Result<Result<(), NotChanged>>,
) -> Response {
    let changed = ledger
        .change(async |ledger| {
            let mut tx = ledger.pool().begin().await?;
            let changed = change(&mut tx).await?;
            if changed.is_ok() {
                tx.commit().await?;
            }
            Ok(changed)
        })
        .await;
    match changed {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(NotChanged::NoSuchRow | NotChanged::NoSuchAccount)) => {
            StatusCode::NOT_FOUND.into_response()
        }
        Ok(Err(NotChanged::NotPossible)) => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Err(error) => {
            tracing::error!("{what} of the row {row_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::http::StatusCode;
    use my_money_types::{
        Categorized, LegStatus, May, PROPOSED_TRANSFERS_PATH, ProposedTransfers, REVIEW_PATH,
        Review, THINGS_TO_DO_PATH, ThingToDo, ThingsToDo, TransactionPage, TransactionRow,
        TransferCandidates, category_path, not_transfer_path, split_path, transactions_path,
        transfer_candidates_path, transfer_path, transfer_to_path,
    };

    use crate::history::{Category, History};
    use crate::test_app::{self, App, changed_all, sample};

    /// The owner's accounts and the DNB savings account, with a category.
    async fn app() -> App {
        let mut accounts = test_app::accounts();
        accounts.push(test_app::account(
            "DNB Sparekonto",
            "DNB",
            Some("1234.60.33334"),
        ));
        test_app::app(&History {
            accounts,
            categories: vec![Category {
                name_de: "Sparen".into(),
                name_no: "Sparing".into(),
                parent: None,
            }],
            ..History::default()
        })
        .await
    }

    /// The savings account's statement of 2025, with 10,000 kroner coming
    /// in, booked on `date` (`DD.MM.YY`): it fits the current account's
    /// 10,000 going out on 17 January.
    fn savings_with(date: &str) -> Vec<u8> {
        changed_all(
            "dnb-sparekonto",
            &[
                ("22.07.25  22.07.25", &format!("{date}  {date}")),
                ("170.000,00", " 10.000,00"),
                ("120.000,00", " 20.000,00"),
                ("152.250,00", " 92.250,00"),
            ],
        )
    }

    /// The other savings account's statement, with 10,000 kroner coming in
    /// on 19 January: it fits as well.
    fn pluss() -> Vec<u8> {
        changed_all(
            "dnb-savings",
            &[
                ("31.03.25  01.04.25", "19.01.25  19.01.25"),
                ("50.000,00", "10.000,00"),
                ("152.250,00", "112.250,00"),
            ],
        )
    }

    /// The current account's statement, and both savings accounts': the
    /// 10,000 kroner going out have two candidates.
    async fn upload_three(app: &App) {
        test_app::upload(
            app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("sparekonto.pdf", &savings_with("18.01.25")),
                ("pluss.pdf", &pluss()),
            ],
        )
        .await;
    }

    async fn account_id(app: &App, name: &str) -> i64 {
        sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
            .bind(name)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap()
    }

    async fn row(app: &App, name: &str, amount: i64) -> TransactionRow {
        let id = account_id(app, name).await;
        let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
        page.rows
            .into_iter()
            .find(|row| row.amount == amount)
            .expect("a row of the amount")
    }

    async fn reviewed(app: &App) -> Vec<i64> {
        let review: Review = test_app::get_json(app, REVIEW_PATH).await;
        review
            .groups
            .iter()
            .flat_map(|group| group.rows.iter().map(|row| row.id))
            .collect()
    }

    async fn proposed(app: &App) -> ProposedTransfers {
        test_app::get_json(app, PROPOSED_TRANSFERS_PATH).await
    }

    async fn post(app: &App, path: &str, body: Option<serde_json::Value>) -> StatusCode {
        test_app::request(app, "POST", path, body.as_ref())
            .await
            .status()
    }

    async fn join(app: &App, a: i64, b: i64) -> StatusCode {
        post(
            app,
            &transfer_path(a),
            Some(serde_json::json!({ "other": b })),
        )
        .await
    }

    /// Another change to the ledger, after which what the owner decided
    /// must still hold.
    async fn another_change(app: &App) {
        app.ledger.change(async |_| Ok(())).await.unwrap();
    }

    #[tokio::test]
    async fn a_leg_with_two_candidates_is_listed_with_them_and_counted_in_the_things_to_do() {
        let app = app().await;
        upload_three(&app).await;

        let out = row(&app, "DNB brukskonto", -10_000_00).await;
        let into = row(&app, "DNB Sparekonto", 10_000_00).await;
        let other = row(&app, "DNB Sparekonto Pluss", 10_000_00).await;
        let proposed = proposed(&app).await;
        assert_eq!(proposed.transfers.len(), 1);
        let transfer = &proposed.transfers[0];
        assert_eq!(transfer.leg.id, out.id);
        assert_eq!(transfer.leg.account_name, "DNB brukskonto");
        assert_eq!(transfer.leg.date, "2025-01-17");
        // The closest in date first.
        let candidates: Vec<i64> = transfer.candidates.iter().map(|leg| leg.id).collect();
        assert_eq!(candidates, [into.id, other.id]);
        assert_eq!(transfer.candidates[1].account_name, "DNB Sparekonto Pluss");
        assert_eq!(transfer.candidates[1].date, "2025-01-19");

        let things: ThingsToDo = test_app::get_json(&app, THINGS_TO_DO_PATH).await;
        assert!(
            things
                .lines
                .contains(&ThingToDo::ProposedTransfers { transfers: 1 })
        );
        // Proposed, not to review.
        let reviewed = reviewed(&app).await;
        for leg in [&out, &into, &other] {
            assert!(!reviewed.contains(&leg.id));
        }
    }

    #[tokio::test]
    async fn a_confirmed_candidate_is_the_owners_transfer_and_the_other_goes_to_review() {
        let app = app().await;
        upload_three(&app).await;
        let out = row(&app, "DNB brukskonto", -10_000_00).await;
        let other = row(&app, "DNB Sparekonto Pluss", 10_000_00).await;

        assert_eq!(join(&app, out.id, other.id).await, StatusCode::NO_CONTENT);
        another_change(&app).await;

        let out = row(&app, "DNB brukskonto", -10_000_00).await;
        let transfer = out.transfer.expect("a transfer");
        assert_eq!(transfer.row_id, other.id);
        assert!(!transfer.automatic);
        assert_eq!(out.payee, None);
        let into = row(&app, "DNB Sparekonto", 10_000_00).await;
        assert_eq!(into.transfer, None);
        assert!(reviewed(&app).await.contains(&into.id));
        assert!(proposed(&app).await.transfers.is_empty());
        let things: ThingsToDo = test_app::get_json(&app, THINGS_TO_DO_PATH).await;
        assert!(
            !things
                .lines
                .iter()
                .any(|line| matches!(line, ThingToDo::ProposedTransfers { .. }))
        );
    }

    #[tokio::test]
    async fn a_rejected_leg_goes_to_review_with_its_candidates_and_is_not_proposed_again() {
        let app = app().await;
        upload_three(&app).await;
        let out = row(&app, "DNB brukskonto", -10_000_00).await;

        assert_eq!(
            post(&app, &not_transfer_path(out.id), None).await,
            StatusCode::NO_CONTENT
        );
        another_change(&app).await;

        assert!(proposed(&app).await.transfers.is_empty());
        let reviewed = reviewed(&app).await;
        assert!(reviewed.contains(&out.id));
        assert!(reviewed.contains(&row(&app, "DNB Sparekonto", 10_000_00).await.id));
        assert_eq!(row(&app, "DNB brukskonto", -10_000_00).await.transfer, None);
    }

    #[tokio::test]
    async fn two_transactions_are_joined_by_hand_and_the_transfer_undone() {
        let app = app().await;
        test_app::upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("pluss.pdf", &pluss()),
            ],
        )
        .await;
        // Matched by the app: undone, both go to review.
        let out = row(&app, "DNB brukskonto", -10_000_00).await;
        let into = row(&app, "DNB Sparekonto Pluss", 10_000_00).await;
        assert!(out.transfer.as_ref().unwrap().automatic);
        assert!(out.imported);
        // The row says what it is and what the owner may do (ADR-0010).
        assert_eq!(out.status, LegStatus::Matched);
        assert_eq!(
            out.may,
            May {
                undo: true,
                ..May::default()
            }
        );
        let response = test_app::request(&app, "DELETE", &transfer_path(out.id), None).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        another_change(&app).await;
        assert_eq!(row(&app, "DNB brukskonto", -10_000_00).await.transfer, None);
        let into_now = row(&app, "DNB Sparekonto Pluss", 10_000_00).await;
        assert_eq!(into_now.transfer, None);
        assert_eq!(into_now.status, LegStatus::NotTransfer);
        assert_eq!(
            into_now.may,
            May {
                category: true,
                split: true,
                payee: true,
                join: true,
                undo: false
            }
        );
        assert_eq!(into_now.date, "2025-01-19");
        let to_review = reviewed(&app).await;
        assert!(to_review.contains(&out.id) && to_review.contains(&into.id));

        // Joined by hand: the Telenor payment and the money in, as if the
        // owner knew better. Offered as a candidate, closest first.
        let telenor = row(&app, "DNB brukskonto", -898_00).await;
        let candidates: TransferCandidates =
            test_app::get_json(&app, &transfer_candidates_path(into.id)).await;
        let offered: Vec<i64> = candidates.rows.iter().map(|leg| leg.id).collect();
        assert_eq!(offered[0], out.id);
        assert!(offered.contains(&telenor.id));
        assert_eq!(
            join(&app, into.id, telenor.id).await,
            StatusCode::NO_CONTENT
        );
        another_change(&app).await;
        let telenor = row(&app, "DNB brukskonto", -898_00).await;
        assert_eq!(telenor.transfer.as_ref().unwrap().row_id, into.id);
        assert!(!telenor.transfer.unwrap().automatic);
        assert_eq!(telenor.status, LegStatus::Joined);
        assert!(telenor.may.undo && !telenor.may.category);
        assert!(!reviewed(&app).await.contains(&into.id));

        // Undone: both legs income or spending again.
        let response = test_app::request(&app, "DELETE", &transfer_path(into.id), None).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        another_change(&app).await;
        let to_review = reviewed(&app).await;
        assert!(to_review.contains(&into.id) && to_review.contains(&telenor.id));
    }

    #[tokio::test]
    async fn what_cannot_be_joined_or_undone_is_refused() {
        let app = app().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let telenor = row(&app, "DNB brukskonto", -898_00).await;
        let refund = row(&app, "DNB brukskonto", 898_00).await;
        let ishavskraft = row(&app, "DNB brukskonto", -472_91).await;

        // On one account; both going out; nothing to undo; no such row.
        assert_eq!(
            join(&app, telenor.id, refund.id).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            join(&app, telenor.id, ishavskraft.id).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let response = test_app::request(&app, "DELETE", &transfer_path(telenor.id), None).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(join(&app, telenor.id, 999_999).await, StatusCode::NOT_FOUND);
        // Only a proposed leg is rejected.
        assert_eq!(
            post(&app, &not_transfer_path(telenor.id), None).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    async fn set_transfer_to(app: &App, row_id: i64, account: &str) -> StatusCode {
        let account_id = account_id(app, account).await;
        test_app::request(
            app,
            "PUT",
            &transfer_to_path(row_id),
            Some(&serde_json::json!({ "account_id": account_id })),
        )
        .await
        .status()
    }

    #[tokio::test]
    async fn a_transaction_set_to_a_transfer_to_an_account_is_matched_only_to_a_leg_there() {
        let app = app().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let out = row(&app, "DNB brukskonto", -10_000_00).await;
        assert!(reviewed(&app).await.contains(&out.id));
        let review: Review = test_app::get_json(&app, REVIEW_PATH).await;
        assert!(
            review
                .accounts
                .iter()
                .any(|account| account.name == "DNB Sparekonto")
        );

        assert_eq!(
            set_transfer_to(&app, out.id, "DNB Sparekonto").await,
            StatusCode::NO_CONTENT
        );
        // Out of review, a transfer to the account, its other leg missing.
        assert!(!reviewed(&app).await.contains(&out.id));
        let row_now = row(&app, "DNB brukskonto", -10_000_00).await;
        assert_eq!(
            row_now.transfer_to.map(|account| account.name),
            Some("DNB Sparekonto".into())
        );
        assert_eq!(row_now.category, Categorized::None);

        // Both savings accounts' legs fit; only the one there is taken.
        test_app::upload(
            &app,
            &[
                ("sparekonto.pdf", &savings_with("18.01.25")),
                ("pluss.pdf", &pluss()),
            ],
        )
        .await;
        let out = row(&app, "DNB brukskonto", -10_000_00).await;
        let into = row(&app, "DNB Sparekonto", 10_000_00).await;
        assert_eq!(
            out.transfer.as_ref().map(|other| other.row_id),
            Some(into.id)
        );
        assert!(out.transfer.unwrap().automatic);
        assert!(proposed(&app).await.transfers.is_empty());
        assert!(
            reviewed(&app)
                .await
                .contains(&row(&app, "DNB Sparekonto Pluss", 10_000_00).await.id)
        );
    }

    #[tokio::test]
    async fn a_transfer_to_an_account_is_remembered_for_the_payee_until_it_is_categorized() {
        let app = app().await;
        // Backstube's payment is Blaa Rock Cafe's too: two of one payee.
        test_app::upload(
            &app,
            &[(
                "januar.pdf",
                &changed_all(
                    "dnb-current",
                    &[("Backstube Storgata Tromso", "Blaa Rock Cafe AS        ")],
                ),
            )],
        )
        .await;
        let first = row(&app, "DNB brukskonto", -100_00).await;
        let second = row(&app, "DNB brukskonto", -400_00).await;
        assert_eq!(first.payee, second.payee);

        assert_eq!(
            set_transfer_to(&app, second.id, "DNB Sparekonto Pluss").await,
            StatusCode::NO_CONTENT
        );
        let first = row(&app, "DNB brukskonto", -100_00).await;
        assert_eq!(
            first
                .transfer_to
                .as_ref()
                .map(|account| account.name.as_str()),
            Some("DNB Sparekonto Pluss")
        );
        assert!(!reviewed(&app).await.contains(&first.id));

        // The owner gives the first a category: the payee's are no
        // transfers by it any more; the one set stays.
        let sparen: i64 = sqlx::query_scalar("SELECT id FROM category")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let response = test_app::request(
            &app,
            "PUT",
            &category_path(first.id),
            Some(&serde_json::json!({ "category_id": sparen })),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        another_change(&app).await;
        let first = row(&app, "DNB brukskonto", -100_00).await;
        assert_eq!(first.transfer_to, None);
        assert_eq!(
            first.category,
            Categorized::One {
                name: "Sparen".into()
            }
        );
        assert!(
            row(&app, "DNB brukskonto", -400_00)
                .await
                .transfer_to
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_split_the_owner_undoes_ends_a_transfer_remembered_for_the_payee() {
        let app = app().await;
        // Backstube's payment is Blaa Rock Cafe's too: two of one payee.
        test_app::upload(
            &app,
            &[(
                "januar.pdf",
                &changed_all(
                    "dnb-current",
                    &[("Backstube Storgata Tromso", "Blaa Rock Cafe AS        ")],
                ),
            )],
        )
        .await;
        let first = row(&app, "DNB brukskonto", -100_00).await;
        let second = row(&app, "DNB brukskonto", -400_00).await;
        let sparen: i64 = sqlx::query_scalar("SELECT id FROM category")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let parts = serde_json::json!({ "parts": [
            { "category_id": sparen, "amount": -60_00, "note": null },
            { "category_id": sparen, "amount": -40_00, "note": null },
        ] });
        let response = test_app::request(&app, "PUT", &split_path(first.id), Some(&parts)).await;
        assert_eq!(response.status(), StatusCode::OK);
        // The owner sets the payee's other one to be a transfer: the payee's
        // are such transfers, but for the one split.
        assert_eq!(
            set_transfer_to(&app, second.id, "DNB Sparekonto Pluss").await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(row(&app, "DNB brukskonto", -100_00).await.transfer_to, None);
        let remembered = async || -> i64 {
            sqlx::query_scalar("SELECT count(*) FROM payee_transfer")
                .fetch_one(app.ledger.pool())
                .await
                .unwrap()
        };
        assert_eq!(remembered().await, 1);

        // Undoing the split is the owner choosing a category, as setting
        // one is: the payee's are no transfers by it any more.
        let response = test_app::request(&app, "DELETE", &split_path(first.id), None).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(remembered().await, 0);
        assert_eq!(
            row(&app, "DNB brukskonto", -100_00).await.category,
            Categorized::One {
                name: "Sparen".into()
            }
        );
        assert!(
            row(&app, "DNB brukskonto", -400_00)
                .await
                .transfer_to
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_confirmed_transfer_one_of_whose_legs_leaves_the_ledger_is_taken_apart() {
        let app = app().await;
        upload_three(&app).await;
        let out = row(&app, "DNB brukskonto", -10_000_00).await;
        let other = row(&app, "DNB Sparekonto Pluss", 10_000_00).await;
        assert_eq!(join(&app, out.id, other.id).await, StatusCode::NO_CONTENT);

        // The current account's statement leaves the ledger, as under
        // another number.
        let id = account_id(&app, "DNB brukskonto").await;
        let response = test_app::request(
            &app,
            "PUT",
            &my_money_types::account_number_path(id),
            Some(&serde_json::json!({ "number": "1234.56.00000", "iban": null })),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let other = row(&app, "DNB Sparekonto Pluss", 10_000_00).await;
        assert_eq!(other.transfer, None);
        assert_eq!(other.date, "2025-01-19");
        assert!(other.payee.is_some());
    }

    #[test]
    fn proposals_are_grouped_under_the_leg_with_the_most_candidates() {
        use crate::transfer::group_proposals;
        // One leg out, two in; two legs out, one in; one of each.
        assert_eq!(group_proposals(&[(1, 2), (1, 3)]), [(1, vec![2, 3])]);
        assert_eq!(group_proposals(&[(4, 6), (5, 6)]), [(6, vec![4, 5])]);
        assert_eq!(group_proposals(&[(7, 8)]), [(7, vec![8])]);
        assert_eq!(
            group_proposals(&[(1, 2), (1, 3), (7, 8)]),
            [(1, vec![2, 3]), (7, vec![8])]
        );
    }

    #[tokio::test]
    async fn a_transfer_to_the_rows_own_or_no_account_is_refused() {
        let app = app().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let out = row(&app, "DNB brukskonto", -10_000_00).await;
        assert_eq!(
            set_transfer_to(&app, out.id, "DNB brukskonto").await,
            StatusCode::NOT_FOUND
        );
    }
}
