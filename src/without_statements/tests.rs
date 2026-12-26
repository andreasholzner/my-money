use axum::http::StatusCode;
use my_money_types::{
    AccountSummary, Categorized, Closing, LegStatus, OPEN_TRANSFERS_PATH, OpenTransfers,
    RESULT_CATEGORY_PATH, REVIEW_PATH, Review, TransactionPage, TransactionRow, WithoutStatements,
    closing_path, transactions_path, transfer_path, transfer_to_path, without_statements_path,
};

use crate::history::{Account, Category, History, Leg, Transaction};
use crate::test_app::{self, App, changed_all, sample};

/// The IBAN of the owner's N26 space, as the N26 sample prints it for the
/// 1,500 euros coming in on 13 January.
const SPACE_IBAN: &str = "DE33100110012600000099";

/// The owner's accounts and their N26 space, by its IBAN, `closed` or
/// not, with `history` before the cutover; and a category for results.
async fn app_with(closed: bool, history: Vec<Transaction>) -> App {
    let mut accounts = test_app::accounts();
    accounts.push(Account {
        iban: Some(SPACE_IBAN.into()),
        closed,
        ..test_app::account("N26 Space", "N26", None)
    });
    test_app::app(&History {
        accounts,
        categories: vec![Category {
            name_de: "Kapitalerträge".into(),
            name_no: "Kapitalinntekter".into(),
            parent: None,
        }],
        transactions: history,
        ..History::default()
    })
    .await
}

/// [`app_with`] the space open, without history.
async fn app() -> App {
    app_with(false, vec![]).await
}

/// The DNB current account and the space, by their positions among the
/// accounts, in the history.
const DNB: usize = 0;
const SPACE: usize = 5;

/// The id of the account named `name`.
async fn account_id(app: &App, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
        .bind(name)
        .fetch_one(app.ledger.pool())
        .await
        .unwrap()
}

/// The first page of the account named `name`.
async fn page(app: &App, name: &str) -> TransactionPage {
    test_app::get_json(app, &transactions_path(account_id(app, name).await)).await
}

/// The account named `name`, as its page shows it.
async fn summary(app: &App, name: &str) -> AccountSummary {
    page(app, name).await.account
}

/// The row of `amount` on the account named `name`.
async fn row(app: &App, name: &str, amount: i64) -> TransactionRow {
    page(app, name)
        .await
        .rows
        .into_iter()
        .find(|row| row.amount == amount)
        .unwrap_or_else(|| panic!("no row of {amount} on {name}"))
}

/// The open transfers (US-48).
async fn open(app: &App) -> OpenTransfers {
    test_app::get_json(app, OPEN_TRANSFERS_PATH).await
}

/// The ids of the rows in the review list (US-40).
async fn reviewed(app: &App) -> Vec<i64> {
    let review: Review = test_app::get_json(app, REVIEW_PATH).await;
    review
        .groups
        .iter()
        .flat_map(|group| group.rows.iter().map(|row| row.id))
        .collect()
}

/// Marks the account named `name` as the owner does on its page, and
/// gives the answer's status.
async fn mark(app: &App, name: &str, without: bool) -> StatusCode {
    test_app::request(
        app,
        "PUT",
        &without_statements_path(account_id(app, name).await),
        Some(&serde_json::to_value(WithoutStatements { without }).unwrap()),
    )
    .await
    .status()
}

/// Sets the closing date of the account named `name` as the owner does on
/// its page, or takes it away, and gives the answer's status.
async fn close(app: &App, name: &str, closing_date: Option<&str>) -> StatusCode {
    let closing = Closing {
        closing_date: closing_date.map(Into::into),
    };
    test_app::request(
        app,
        "PUT",
        &closing_path(account_id(app, name).await),
        Some(&serde_json::to_value(&closing).unwrap()),
    )
    .await
    .status()
}

/// The N26 sample as the space's statement: its 1,500 euros go out to the
/// N26 account on 13 January, its other lines as they are.
fn space_statement() -> Vec<u8> {
    const OWN: &str = "DE11100110012600000001";
    const MARK: &str = "DE00000000000000000000";
    let mut changes: Vec<(&str, &str)> = vec![(SPACE_IBAN, MARK)];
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
async fn an_account_is_marked_on_its_page_as_one_whose_statements_are_not_imported() {
    let app = app().await;
    assert!(!summary(&app, "N26 Space").await.without_statements);

    assert_eq!(mark(&app, "N26 Space", true).await, StatusCode::NO_CONTENT);
    assert!(summary(&app, "N26 Space").await.without_statements);

    assert_eq!(mark(&app, "N26 Space", false).await, StatusCode::NO_CONTENT);
    assert!(!summary(&app, "N26 Space").await.without_statements);

    let none = test_app::request(
        &app,
        "PUT",
        &without_statements_path(999),
        Some(&serde_json::json!({ "without": true })),
    )
    .await;
    assert_eq!(none.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_transfer_to_such_an_account_books_its_leg_there_derived_and_is_never_open() {
    let app = app().await;
    mark(&app, "N26 Space", true).await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;

    let into = row(&app, "N26 Konto", 1_500_00).await;
    let derived = row(&app, "N26 Space", -1_500_00).await;
    assert_eq!(
        into.transfer.as_ref().map(|other| other.row_id),
        Some(derived.id)
    );
    assert_eq!(
        derived.transfer.as_ref().map(|other| other.row_id),
        Some(into.id)
    );
    assert!(derived.derived && !derived.imported);
    assert!(!into.derived && into.imported);
    assert_eq!(derived.date, "2025-01-13");
    assert_eq!(derived.status, LegStatus::Matched);
    assert_eq!(into.category, Categorized::None);
    assert_eq!(summary(&app, "N26 Space").await.balance, -1_500_00);
    assert!(open(&app).await.transfers.is_empty());
    let reviewed = reviewed(&app).await;
    assert!(!reviewed.contains(&into.id) && !reviewed.contains(&derived.id));
    // Nothing of its own: it follows from the statement.
    assert!(!derived.may.category && !derived.may.payee && !derived.may.join);
}

#[tokio::test]
async fn an_account_marked_after_the_import_books_its_leg_and_unmarked_is_open_again() {
    let app = app().await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
    assert_eq!(open(&app).await.transfers.len(), 1);

    mark(&app, "N26 Space", true).await;
    assert!(open(&app).await.transfers.is_empty());
    assert!(row(&app, "N26 Space", -1_500_00).await.derived);

    mark(&app, "N26 Space", false).await;
    assert_eq!(open(&app).await.transfers.len(), 1);
    assert!(page(&app, "N26 Space").await.rows.is_empty());
    assert_eq!(
        row(&app, "N26 Konto", 1_500_00).await.status,
        LegStatus::Open
    );
}

#[tokio::test]
async fn a_transaction_the_owner_sets_to_a_transfer_to_such_an_account_books_its_leg() {
    // Closed, as an account is when its last transfers come in.
    let app = app_with(true, vec![]).await;
    mark(&app, "N26 Space", true).await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
    let erika = row(&app, "N26 Konto", -250_00).await;
    let review: Review = test_app::get_json(&app, REVIEW_PATH).await;
    assert!(review.accounts.iter().any(|a| a.name == "N26 Space"));

    let response = test_app::request(
        &app,
        "PUT",
        &transfer_to_path(erika.id),
        Some(&serde_json::json!({ "account_id": account_id(&app, "N26 Space").await })),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let derived = row(&app, "N26 Space", 250_00).await;
    assert!(derived.derived);
    assert_eq!(derived.transfer.map(|other| other.row_id), Some(erika.id));
    assert!(open(&app).await.transfers.is_empty());
}

#[tokio::test]
async fn a_derived_transfer_undone_takes_its_leg_away_and_the_other_is_to_review() {
    let app = app().await;
    mark(&app, "N26 Space", true).await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
    let into = row(&app, "N26 Konto", 1_500_00).await;
    assert!(into.may.undo);

    let response = test_app::request(&app, "DELETE", &transfer_path(into.id), None).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    assert!(page(&app, "N26 Space").await.rows.is_empty());
    let into = row(&app, "N26 Konto", 1_500_00).await;
    assert_eq!(into.status, LegStatus::NotTransfer);
    assert!(reviewed(&app).await.contains(&into.id));
}

#[tokio::test]
async fn derived_legs_give_way_to_the_accounts_own_statements_from_their_period_on() {
    let app = app().await;
    mark(&app, "N26 Space", true).await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
    assert!(row(&app, "N26 Space", -1_500_00).await.derived);

    test_app::upload(&app, &[("space.pdf", &space_statement())]).await;

    let out = row(&app, "N26 Space", -1_500_00).await;
    assert!(out.imported && !out.derived);
    let into = row(&app, "N26 Konto", 1_500_00).await;
    assert_eq!(into.transfer.map(|other| other.row_id), Some(out.id));
    assert_eq!(
        page(&app, "N26 Space")
            .await
            .rows
            .iter()
            .filter(|row| row.derived)
            .count(),
        0
    );
    assert!(open(&app).await.transfers.is_empty());
}

#[tokio::test]
async fn a_transfer_between_currencies_to_such_an_account_is_refused_and_to_review() {
    let mut accounts = test_app::accounts();
    accounts.push(Account {
        iban: Some(SPACE_IBAN.into()),
        currency: "EUR".into(),
        ..test_app::account("N26 Space", "N26", None)
    });
    let app = test_app::app(&test_app::history(accounts)).await;
    mark(&app, "N26 Space", true).await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;

    // By its IBAN, it would go to the space: it is income instead.
    assert!(page(&app, "N26 Space").await.rows.is_empty());
    assert!(open(&app).await.transfers.is_empty());
    let into = row(&app, "N26 Konto", 1_500_00).await;
    assert_eq!((into.transfer_to, into.status), (None, LegStatus::Plain));
    assert!(reviewed(&app).await.contains(&into.id));

    // Nor can the owner set one.
    let erika = row(&app, "N26 Konto", -250_00).await;
    let response = test_app::request(
        &app,
        "PUT",
        &transfer_to_path(erika.id),
        Some(&serde_json::json!({ "account_id": account_id(&app, "N26 Space").await })),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(row(&app, "N26 Konto", -250_00).await.transfer_to, None);

    // Unmarked, the IBAN makes it an open transfer again.
    mark(&app, "N26 Space", false).await;
    assert_eq!(open(&app).await.transfers.len(), 1);
}

/// 1,000 paid into the space from the DNB account in 2024, in the history.
fn paid_in() -> Vec<Transaction> {
    let leg = |account, amount| Leg {
        account,
        amount,
        statement_text: None,
    };
    vec![Transaction {
        date: "2024-03-01".into(),
        payee: None,
        legs: vec![leg(DNB, -1_000_00), leg(SPACE, 1_000_00)],
        splits: vec![],
        trades: vec![],
        opening: false,
    }]
}

/// Chooses the one category for results, as the owner does.
async fn choose_result_category(app: &App) {
    let category: i64 = sqlx::query_scalar("SELECT id FROM category")
        .fetch_one(app.ledger.pool())
        .await
        .unwrap();
    let response = test_app::request(
        app,
        "PUT",
        RESULT_CATEGORY_PATH,
        Some(&serde_json::json!({ "category_id": category })),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_closed_accounts_remainder_is_booked_on_its_last_transfer_out_as_its_result() {
    let app = app_with(true, paid_in()).await;
    mark(&app, "N26 Space", true).await;
    // 1,000 in, 1,500 out to the N26 account on 13 January: 500 gained.
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;

    let space = summary(&app, "N26 Space").await;
    assert_eq!(space.balance, 0);
    let result = space.result.expect("a result");
    assert_eq!(
        (result.date.as_str(), result.amount),
        ("2025-01-13", 500_00)
    );
    assert_eq!(result.category, None);
    let booked = row(&app, "N26 Space", 500_00).await;
    assert!(booked.derived && !booked.may.category && !booked.may.split);
    assert_eq!(booked.category, Categorized::None);
    assert!(!reviewed(&app).await.contains(&booked.id));

    // The category, chosen once, is every result's.
    choose_result_category(&app).await;
    let booked = row(&app, "N26 Space", 500_00).await;
    assert_eq!(
        booked.category,
        Categorized::One {
            name: "Kapitalerträge".into()
        }
    );
    assert_eq!(
        summary(&app, "N26 Space")
            .await
            .result
            .and_then(|result| result.category)
            .map(|category| category.name),
        Some("Kapitalerträge".into())
    );
}

#[tokio::test]
async fn the_closing_date_the_owner_sets_is_the_results_and_none_is_booked_on_an_open_account() {
    let app = app_with(true, paid_in()).await;
    mark(&app, "N26 Space", true).await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;

    assert_eq!(
        close(&app, "N26 Space", Some("2025-02-28")).await,
        StatusCode::NO_CONTENT
    );
    let space = summary(&app, "N26 Space").await;
    assert_eq!(space.closing_date.as_deref(), Some("2025-02-28"));
    assert_eq!(
        space.result.map(|result| result.date).as_deref(),
        Some("2025-02-28")
    );

    assert_eq!(
        close(&app, "N26 Space", Some("28.02.2025")).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Unmarked, its closing date taken away, it has neither derived legs
    // nor a result.
    mark(&app, "N26 Space", false).await;
    close(&app, "N26 Space", None).await;
    let space = summary(&app, "N26 Space").await;
    assert_eq!((space.balance, space.result), (1_000_00, None));

    // An open account has no result, until the owner closes it.
    let open = app_with(false, paid_in()).await;
    mark(&open, "N26 Space", true).await;
    test_app::upload(&open, &[("n26.pdf", &sample("n26"))]).await;
    let space = summary(&open, "N26 Space").await;
    assert_eq!((space.balance, space.result), (-500_00, None));
    assert_eq!(
        close(&open, "N26 Space", Some("2025-02-28")).await,
        StatusCode::NO_CONTENT
    );
    let space = summary(&open, "N26 Space").await;
    assert!(space.closed);
    assert_eq!(
        space.result.map(|result| (result.date, result.amount)),
        Some(("2025-02-28".into(), 500_00))
    );
    // The date taken away, it is open again, without a result.
    close(&open, "N26 Space", None).await;
    let space = summary(&open, "N26 Space").await;
    assert!(!space.closed);
    assert_eq!(space.result, None);
}

#[tokio::test]
async fn a_derived_transfer_undone_and_categorized_is_not_derived_again() {
    let app = app().await;
    mark(&app, "N26 Space", true).await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
    let erika = row(&app, "N26 Konto", -250_00).await;
    test_app::request(
        &app,
        "PUT",
        &transfer_to_path(erika.id),
        Some(&serde_json::json!({ "account_id": account_id(&app, "N26 Space").await })),
    )
    .await;
    assert!(row(&app, "N26 Space", 250_00).await.derived);

    // The transfer undone, the owner gives the leg a category: the payee
    // is no transfer to the space any more.
    test_app::request(&app, "DELETE", &transfer_path(erika.id), None).await;
    test_app::set_category(&app, erika.id, "Kapitalerträge").await;
    app.ledger.change(async |_| Ok(())).await.unwrap();

    // The 1,500 known by its IBAN stays.
    let space: Vec<i64> = page(&app, "N26 Space")
        .await
        .rows
        .iter()
        .map(|row| row.amount)
        .collect();
    assert_eq!(space, [-1_500_00]);
    let erika = row(&app, "N26 Konto", -250_00).await;
    assert_eq!(erika.transfer_to, None);
    assert_eq!(
        erika.category,
        Categorized::One {
            name: "Kapitalerträge".into()
        }
    );
}

#[tokio::test]
async fn no_result_is_booked_within_the_history() {
    let app = app_with(true, paid_in()).await;
    assert_eq!(
        close(&app, "N26 Space", Some("2024-12-31")).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // Closed in the history, its last transfer out there too: KMyMoney's
    // facts say what it was.
    let leg = |account, amount| Leg {
        account,
        amount,
        statement_text: None,
    };
    let mut history = paid_in();
    history.push(Transaction {
        date: "2024-06-01".into(),
        payee: None,
        legs: vec![leg(SPACE, -400_00), leg(DNB, 400_00)],
        splits: vec![],
        trades: vec![],
        opening: false,
    });
    let app = app_with(true, history).await;
    mark(&app, "N26 Space", true).await;
    let space = summary(&app, "N26 Space").await;
    assert_eq!((space.balance, space.result), (600_00, None));
}

/// The owner's accounts and BHW Dispo maXX, marked as without imported
/// statements, with KMyMoney's balance of 2.000,00 on it, as BHW's 2025
/// statement opens.
async fn app_with_bhw() -> App {
    let app = test_app::app(&test_app::history_with_bhw(2_000_00)).await;
    mark(&app, "BHW Dispo maXX", true).await;
    app
}

/// The N26 sample, its 450 euros to BHW on 31 January paid on 5 January
/// 2026 instead, after BHW's 2025 statement.
fn n26_paying_bhw_in_2026() -> Vec<u8> {
    changed_all(
        "n26",
        &[
            // The period, on both pages, keeps its end.
            ("31.01.2025", "XX.XX.XXXX"),
            ("31.01.2025", "YY.YY.YYYY"),
            ("31.01.2025", "05.01.2026"),
            ("XX.XX.XXXX", "31.01.2025"),
            ("YY.YY.YYYY", "31.01.2025"),
        ],
    )
}

#[tokio::test]
async fn bhws_statement_takes_the_place_of_the_derived_legs_of_its_period() {
    let app = app_with_bhw().await;
    test_app::upload(&app, &[("n26.pdf", &sample("n26"))]).await;
    let derived = row(&app, "BHW Dispo maXX", 450_00).await;
    assert!(derived.derived && derived.date == "2025-01-31");

    test_app::upload(&app, &[("bhw.pdf", &sample("bhw-2025"))]).await;

    let rows = page(&app, "BHW Dispo maXX").await.rows;
    assert!(rows.iter().all(|row| !row.derived), "{rows:?}");
    let paid_in = rows
        .iter()
        .find(|row| row.date == "2025-01-31")
        .expect("the payment of January");
    assert!(paid_in.imported);
    let out = row(&app, "N26 Konto", -450_00).await;
    assert_eq!(out.transfer.map(|other| other.row_id), Some(paid_in.id));
    assert!(summary(&app, "BHW Dispo maXX").await.without_statements);
}

#[tokio::test]
async fn a_transfer_after_bhws_last_statement_books_its_leg_there_derived() {
    let app = app_with_bhw().await;
    test_app::upload(&app, &[("bhw.pdf", &sample("bhw-2025"))]).await;

    test_app::upload(&app, &[("n26.pdf", &n26_paying_bhw_in_2026())]).await;

    let rows = page(&app, "BHW Dispo maXX").await.rows;
    let derived = rows
        .iter()
        .find(|row| row.date == "2026-01-05")
        .unwrap_or_else(|| panic!("no leg in 2026: {rows:?}"))
        .clone();
    assert!(derived.derived && !derived.imported);
    assert_eq!(derived.amount, 450_00);
    let out = row(&app, "N26 Konto", -450_00).await;
    assert_eq!(out.transfer.map(|other| other.row_id), Some(derived.id));
    assert_eq!(summary(&app, "BHW Dispo maXX").await.balance, 3_821_37);
}

#[tokio::test]
async fn a_closing_date_closes_an_account_and_must_be_a_day_after_the_history() {
    let app = app().await;
    assert!(!summary(&app, "N26 Space").await.closed);
    assert_eq!(
        close(&app, "N26 Space", Some("2025-03-31")).await,
        StatusCode::NO_CONTENT
    );
    let space = summary(&app, "N26 Space").await;
    assert!(space.closed && !space.without_statements);
    assert_eq!(space.closing_date.as_deref(), Some("2025-03-31"));

    for day in ["31.03.2025", "2024-12-31"] {
        assert_eq!(
            close(&app, "N26 Space", Some(day)).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let none = test_app::request(
        &app,
        "PUT",
        &closing_path(999),
        Some(&serde_json::json!({ "closing_date": "2025-03-31" })),
    )
    .await;
    assert_eq!(none.status(), StatusCode::NOT_FOUND);
}

/// The owner's accounts and BHW Dispo maXX, its statements imported, with
/// KMyMoney's balance of 2.000,00 on it, as BHW's 2025 statement opens.
async fn app_with_bhw_imported() -> App {
    let app = test_app::app(&test_app::history_with_bhw(2_000_00)).await;
    test_app::upload(&app, &[("bhw.pdf", &sample("bhw-2025"))]).await;
    app
}

#[tokio::test]
async fn a_closed_account_books_a_transfer_after_its_last_statement_up_to_its_closing() {
    let app = app_with_bhw_imported().await;
    assert_eq!(
        close(&app, "BHW Dispo maXX", Some("2026-01-10")).await,
        StatusCode::NO_CONTENT
    );

    test_app::upload(&app, &[("n26.pdf", &n26_paying_bhw_in_2026())]).await;

    let rows = page(&app, "BHW Dispo maXX").await.rows;
    let derived = rows
        .iter()
        .find(|row| row.date == "2026-01-05")
        .unwrap_or_else(|| panic!("no leg in 2026: {rows:?}"))
        .clone();
    assert!(derived.derived && !derived.imported);
    let out = row(&app, "N26 Konto", -450_00).await;
    assert_eq!(out.transfer.map(|other| other.row_id), Some(derived.id));
    let bhw = summary(&app, "BHW Dispo maXX").await;
    // Its statements are imported: what is left is no result.
    assert_eq!((bhw.balance, bhw.result), (3_821_37, None));
}

#[tokio::test]
async fn an_account_with_imported_statements_books_none_after_its_closing_or_while_open() {
    for closing in [Some("2026-01-04"), None] {
        let app = app_with_bhw_imported().await;
        close(&app, "BHW Dispo maXX", closing).await;

        test_app::upload(&app, &[("n26.pdf", &n26_paying_bhw_in_2026())]).await;

        let rows = page(&app, "BHW Dispo maXX").await.rows;
        assert!(rows.iter().all(|row| !row.derived), "{closing:?}: {rows:?}");
        assert_eq!(summary(&app, "BHW Dispo maXX").await.balance, 3_371_37);
    }
}
