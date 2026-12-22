//! Open transfers (US-48): legs known to be transfers to or from another
//! of the owner's accounts, by the other party's IBAN or by what the owner
//! set for their payee (US-47), whose other leg is not imported yet. They
//! count neither as income nor as spending, and are matched once a
//! statement of the other account brings their other leg (US-44, US-46).

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{AccountName, OpenTransfer, OpenTransfers};
use time::{Date, Duration, OffsetDateTime};

use crate::ledger::Ledger;
use crate::transfer_review::legs;

/// How long ago an open transfer may have been booked before the things to
/// do count it: by then the other account's statement should be in.
const OLD_AFTER: Duration = Duration::days(14);

/// Whether a leg is an open transfer, as a condition on `leg` and `txn`: imported legs
/// set to be transfers to another account (by the owner, by their payee,
/// or by the other party's IBAN), a transaction of their own, not
/// proposed with a leg there.
const OPEN_TRANSFER: &str = "leg.document_id IS NOT NULL AND leg.transfer_to IS NOT NULL \
    AND NOT EXISTS (SELECT 1 FROM leg AS other \
                    WHERE other.txn_id = leg.txn_id AND other.id <> leg.id) \
    AND NOT EXISTS (SELECT 1 FROM transfer_proposal \
                    WHERE leg.id IN (transfer_proposal.out_leg_id, transfer_proposal.in_leg_id))";

/// GET [`my_money_types::OPEN_TRANSFERS_PATH`].
pub async fn list(State(ledger): State<Ledger>) -> Response {
    match read(&ledger, OffsetDateTime::now_utc().date()).await {
        Ok(open) => Json(open).into_response(),
        Err(error) => {
            tracing::error!("Reading the open transfers failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The open transfers on `today`, the oldest first, each marked old if
/// booked more than [`OLD_AFTER`] before.
pub async fn read(ledger: &Ledger, today: Date) -> anyhow::Result<OpenTransfers> {
    let mut tx = ledger.pool().acquire().await?;
    let open: Vec<(i64, i64, String)> = sqlx::query_as(&format!(
        "SELECT leg.id, to_account.id, to_account.name \
         FROM leg JOIN txn ON txn.id = leg.txn_id \
              JOIN account AS to_account ON to_account.id = leg.transfer_to \
         WHERE {OPEN_TRANSFER}"
    ))
    .fetch_all(&mut *tx)
    .await?;
    let ids: Vec<i64> = open.iter().map(|(id, ..)| *id).collect();
    let mut legs = legs(&mut tx, &ids).await?;
    let old_before = old_before(today);
    let mut transfers: Vec<OpenTransfer> = open
        .into_iter()
        .filter_map(|(id, to_id, to_name)| {
            let leg = legs.remove(&id)?;
            Some(OpenTransfer {
                old: leg.date < old_before,
                leg,
                to: AccountName {
                    id: to_id,
                    name: to_name,
                },
            })
        })
        .collect();
    transfers.sort_by(|a, b| (&a.leg.date, a.leg.id).cmp(&(&b.leg.date, b.leg.id)));
    Ok(OpenTransfers { transfers })
}

/// How many open transfers were booked more than [`OLD_AFTER`] before
/// `today`, for the things to do.
pub async fn old_count(ledger: &Ledger, today: Date) -> anyhow::Result<u64> {
    let count: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE {OPEN_TRANSFER} AND coalesce(leg.date, txn.date) < ?"
    ))
    .bind(old_before(today))
    .fetch_one(ledger.pool())
    .await?;
    Ok(count as u64)
}

/// The first day, `YYYY-MM-DD`, an open transfer booked on is not old on
/// `today`.
fn old_before(today: Date) -> String {
    let day = today - OLD_AFTER;
    format!(
        "{:04}-{:02}-{:02}",
        day.year(),
        u8::from(day.month()),
        day.day()
    )
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use my_money_types::{
        OPEN_TRANSFERS_PATH, OpenTransfers, REVIEW_PATH, Review, THINGS_TO_DO_PATH, ThingToDo,
        ThingsToDo, TransactionPage, TransactionRow, category_path, transactions_path,
        transfer_to_path,
    };

    use crate::history::{Account, Category, History};
    use crate::test_app::{self, App, changed_all, sample};

    /// The IBAN of the owner's N26 space, as the N26 sample prints it for
    /// the 1,500 euros coming in on 13 January.
    const SPACE_IBAN: &str = "DE33100110012600000099";

    /// The owner's accounts and their N26 space, by its IBAN.
    async fn app() -> App {
        let mut accounts = test_app::accounts();
        // In the N26 account's currency, as the samples have it.
        accounts.push(Account {
            iban: Some(SPACE_IBAN.into()),
            ..test_app::account("N26 Space", "N26", None)
        });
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

    async fn open(app: &App) -> OpenTransfers {
        test_app::get_json(app, OPEN_TRANSFERS_PATH).await
    }

    /// The N26 sample as the space's statement: its 1,500 euros go out to
    /// the N26 account on 13 January, its other lines as they are.
    fn space_statement() -> Vec<u8> {
        const OWN: &str = "DE11100110012600000001";
        const MARK: &str = "DE00000000000000000000";
        // The other party's IBAN marked, so it is not taken for its own.
        let mut changes: Vec<(&str, &str)> = vec![(SPACE_IBAN, MARK)];
        // Its own IBAN on each of its four pages.
        changes.extend([(OWN, SPACE_IBAN); 4]);
        changes.extend([
            (MARK, OWN),
            ("+1.500,00", "-1.500,00"),
            ("-1.385,99", "-2.885,99"),
            ("+1.500,00", "    +0,00"),
            ("+1.114,01", "-1.885,99"),
        ]);
        changed_all("n26", &changes)
    }

    #[tokio::test]
    async fn a_leg_whose_other_partys_iban_is_an_own_account_is_an_open_transfer() {
        let app = app().await;
        test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;

        let leg = row(&app, "N26 Konto", 1_500_00).await;
        assert_eq!(
            leg.transfer_to.as_ref().map(|to| to.name.as_str()),
            Some("N26 Space")
        );
        assert_eq!(leg.category, my_money_types::Categorized::None);
        assert!(!reviewed(&app).await.contains(&leg.id));
        let open = open(&app).await;
        assert_eq!(open.transfers.len(), 1);
        assert_eq!(open.transfers[0].leg.id, leg.id);
        assert_eq!(open.transfers[0].leg.date, "2025-01-13");
        assert_eq!(open.transfers[0].to.name, "N26 Space");
        assert!(open.transfers[0].old);
        // The others are income or spending.
        assert!(
            reviewed(&app)
                .await
                .contains(&row(&app, "N26 Konto", -250_00).await.id)
        );
    }

    #[tokio::test]
    async fn an_open_transfer_is_matched_once_the_other_accounts_statement_is_imported() {
        let app = app().await;
        test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
        assert_eq!(open(&app).await.transfers.len(), 1);

        test_app::upload(&app, &[("space.pdf", &space_statement())]).await;

        let into = row(&app, "N26 Konto", 1_500_00).await;
        let out = row(&app, "N26 Space", -1_500_00).await;
        assert_eq!(
            into.transfer.as_ref().map(|other| other.row_id),
            Some(out.id)
        );
        assert!(open(&app).await.transfers.is_empty());
        let reviewed = reviewed(&app).await;
        assert!(!reviewed.contains(&into.id) && !reviewed.contains(&out.id));
    }

    #[tokio::test]
    async fn open_transfers_older_than_two_weeks_are_counted_in_the_things_to_do() {
        use time::macros::date;
        let app = app().await;
        test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;

        // Booked on 13 January: two weeks old on the 27th, older the day after.
        assert_eq!(
            super::old_count(&app.ledger, date!(2025 - 01 - 27))
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            super::old_count(&app.ledger, date!(2025 - 01 - 28))
                .await
                .unwrap(),
            1
        );
        let listed = super::read(&app.ledger, date!(2025 - 01 - 27))
            .await
            .unwrap();
        assert!(!listed.transfers[0].old);

        let things: ThingsToDo = test_app::get_json(&app, THINGS_TO_DO_PATH).await;
        assert!(
            things
                .lines
                .contains(&ThingToDo::OpenTransfers { transfers: 1 })
        );
    }

    #[tokio::test]
    async fn a_transaction_the_owner_set_to_a_transfer_to_an_account_is_open_until_matched() {
        let app = app().await;
        test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
        let erika = row(&app, "N26 Konto", -250_00).await;
        let space = account_id(&app, "N26 Space").await;

        let response = test_app::request(
            &app,
            "PUT",
            &transfer_to_path(erika.id),
            Some(&serde_json::json!({ "account_id": space })),
        )
        .await;
        assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);

        let open = open(&app).await;
        let listed: Vec<(i64, &str)> = open
            .transfers
            .iter()
            .map(|open| (open.leg.id, open.to.name.as_str()))
            .collect();
        // The oldest first.
        assert_eq!(
            listed,
            [
                (row(&app, "N26 Konto", 1_500_00).await.id, "N26 Space"),
                (erika.id, "N26 Space"),
            ]
        );
    }

    #[tokio::test]
    async fn an_open_transfer_the_owner_categorizes_is_spending_or_income_again() {
        let app = app().await;
        test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
        let leg = row(&app, "N26 Konto", 1_500_00).await;
        let sparen: i64 = sqlx::query_scalar("SELECT id FROM category")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();

        let response = test_app::request(
            &app,
            "PUT",
            &category_path(leg.id),
            Some(&serde_json::json!({ "category_id": sparen })),
        )
        .await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        app.ledger.change(async |_| Ok(())).await.unwrap();

        let leg = row(&app, "N26 Konto", 1_500_00).await;
        assert_eq!(leg.transfer_to, None);
        assert!(open(&app).await.transfers.is_empty());
    }
}
