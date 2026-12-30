//! Union Investment's yearly statements imported (US-56), as the owner has
//! them: KMyMoney's history holds the UnionDepot with the fund bought up
//! to 2024, under the name and symbol KMyMoney gave it, without its ISIN,
//! and no cash account beside it.

use crate::history::{Account, Category, History, Leg, Security, Trade, TradeKind, Transaction};
use crate::price::tests::every_price;
use crate::test_app::*;
use my_money_types::{
    Categorized, DepotMismatch, FlaggedStatements, Mismatched, Money, TransactionPage,
    TransactionRow, transactions_path,
};

const UNIT: i64 = 1_000_000;

const GIRO: usize = 0;
const DEPOT: usize = 1;

const CASH: &str = "UniProfiRente Verrechnungskonto";

/// A current account, and KMyMoney's UnionDepot with 100 units of
/// "Beispiel Global" bought up to 2024, known by a symbol of KMyMoney's
/// own.
fn kmymoney() -> History {
    let in_euro = |account: Account| Account {
        currency: "EUR".into(),
        ..account
    };
    History {
        accounts: vec![
            in_euro(account("Giro", "ING Diba", Some("0987654321"))),
            in_euro(Account {
                depot: true,
                ..account("UniProfiRente", "Union Investment", Some("12345678"))
            }),
        ],
        categories: vec![Category {
            name_de: "Förderung".into(),
            name_no: "Støtte".into(),
            parent: None,
        }],
        securities: vec![Security {
            name: "Beispiel Global".into(),
            symbol: Some("BEISPIEL".into()),
            currency: "EUR".into(),
        }],
        transactions: vec![Transaction {
            date: "2024-06-10".into(),
            payee: None,
            legs: vec![Leg {
                account: GIRO,
                amount: -30_000_00,
                statement_text: None,
            }],
            splits: vec![],
            trades: vec![Trade {
                depot: DEPOT,
                security: 0,
                kind: TradeKind::Buy,
                units: 100 * UNIT,
                amount: 30_000_00,
                currency: "EUR".into(),
            }],
            opening: false,
        }],
        ..History::default()
    }
}

/// The sample document `name`, with every `from` in its text made `to`.
fn document_changed(name: &str, changes: &[(&str, &str)]) -> Vec<u8> {
    let mut bytes = document_sample(name);
    for (from, to) in changes {
        assert_eq!(from.len(), to.len());
        let mut found = false;
        while let Some(at) = bytes
            .windows(from.len())
            .position(|window| window == from.as_bytes())
        {
            bytes[at..at + from.len()].copy_from_slice(to.as_bytes());
            found = true;
        }
        assert!(found, "{from} is not in {name}");
    }
    bytes
}

async fn documents(app: &App, names: &[&str]) {
    for name in names {
        upload(app, &[(&format!("{name}.pdf"), &document_sample(name))]).await;
    }
}

/// A transaction as the tests see it: its day, the trade's kind, units and
/// amount if it has one, and the cash account's amount.
type Booked = (String, Option<(String, i64, i64)>, Option<i64>);

/// The bookings after the history, by day: the depot's trades and the
/// cash account's legs.
async fn booked(app: &App) -> Vec<Booked> {
    type Row = (
        String,
        Option<String>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT txn.date, trade.kind, trade.units, trade.amount, leg.amount \
         FROM txn LEFT JOIN trade ON trade.txn_id = txn.id \
         LEFT JOIN leg ON leg.txn_id = txn.id \
         WHERE txn.date > '2024-12-31' ORDER BY txn.date, txn.id",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    rows.into_iter()
        .map(|(day, kind, units, amount, leg)| {
            let trade = kind.map(|kind| (kind, units.unwrap(), amount.unwrap()));
            (day, trade, leg)
        })
        .collect()
}

fn sale(day: &str, units: i64, amount: i64) -> Booked {
    (
        day.into(),
        Some(("sell".into(), -units, -amount)),
        Some(amount),
    )
}

fn buy(day: &str, units: i64, amount: i64) -> Booked {
    (
        day.into(),
        Some(("buy".into(), units, amount)),
        Some(-amount),
    )
}

fn money(day: &str, amount: i64) -> Booked {
    (day.into(), None, Some(amount))
}

async fn account_id(app: &App, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
        .bind(name)
        .fetch_one(app.ledger.pool())
        .await
        .unwrap()
}

/// The cash account's rows, by day, the latest first.
async fn cash_rows(app: &App) -> Vec<TransactionRow> {
    let page: TransactionPage =
        get_json(app, &transactions_path(account_id(app, CASH).await)).await;
    page.rows
}

async fn flagged(app: &App) -> FlaggedStatements {
    get_json(app, my_money_types::FLAGGED_PATH).await
}

/// The units the depot holds on `day`.
async fn units_held(app: &App, day: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT coalesce(sum(units), 0) FROM trade JOIN txn ON txn.id = trade.txn_id \
         WHERE txn.date <= ?",
    )
    .bind(day)
    .fetch_one(app.ledger.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn a_depot_fee_is_a_sale_into_the_cash_account_and_the_fee_out_of_it() {
    let app = app(&kmymoney()).await;
    documents(&app, &["union-year-end-fee"]).await;

    assert_eq!(
        booked(&app).await,
        [sale("2025-12-22", 30_000, 9_00), money("2025-12-22", -9_00)]
    );
    // The cash account is the depot's, without statements, back at 0,00.
    let (cash, without_statements): (Option<i64>, bool) = sqlx::query_as(
        "SELECT depot.cash_account_id, cash.without_statements FROM account AS depot \
         JOIN account AS cash ON cash.id = depot.cash_account_id \
         WHERE depot.name = 'UniProfiRente'",
    )
    .fetch_one(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(cash, Some(account_id(&app, CASH).await));
    assert!(without_statements);
    let rows = cash_rows(&app).await;
    assert_eq!(rows.len(), 2);
    let fee = rows.iter().find(|row| row.amount == -9_00).unwrap();
    assert_eq!(fee.payee.as_deref(), Some("Union Investment"));
    assert_eq!(flagged(&app).await.depots, []);
    assert_eq!(units_held(&app, "2025-12-31").await, 99_970_000);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_historys_fund_gets_its_isin_and_the_prices_of_the_statement() {
    let app = app(&kmymoney()).await;
    documents(&app, &["union-year-end-fee"]).await;

    // The sale continues KMyMoney's security rather than starting a second.
    let securities: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT name, isin FROM security WHERE id IN (SELECT security_id FROM trade)",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(
        securities,
        [("Beispiel Global".into(), Some("DE0000000011".into()))]
    );
    // The price of the sale on its day, and of the Depotauszug.
    let prices: Vec<(String, String, i64, i64, i64)> = every_price(&app.ledger)
        .await
        .into_iter()
        .map(|price| {
            let (numerator, denominator) = price.price;
            (
                price.name,
                price.day,
                numerator,
                denominator,
                price.document.unwrap(),
            )
        })
        .collect();
    let statement = id_of(&app, &document_sample("union-year-end-fee")).await;
    assert_eq!(
        prices,
        [
            (
                "Beispiel Global".into(),
                "2025-12-22".into(),
                300_00,
                100,
                statement
            ),
            (
                "Beispiel Global".into(),
                "2025-12-31".into(),
                301_00,
                100,
                statement
            ),
        ]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn an_allowance_is_income_on_the_cash_account_buying_its_units() {
    let app = app(&kmymoney()).await;
    documents(&app, &["union-year-end-fee", "union-year-end-allowance"]).await;

    assert_eq!(
        booked(&app).await,
        [
            sale("2025-12-22", 30_000, 9_00),
            money("2025-12-22", -9_00),
            money("2026-05-15", 150_00),
            buy("2026-05-15", 484_000, 150_00),
            sale("2026-12-21", 28_000, 9_00),
            money("2026-12-21", -9_00),
        ]
    );
    let rows = cash_rows(&app).await;
    let allowance = rows.iter().find(|row| row.amount == 150_00).unwrap();
    assert_eq!(
        allowance.payee.as_deref(),
        Some("Zentrale Zulagenstelle für Altersvermögen")
    );
    assert_eq!(flagged(&app).await.depots, []);
    assert_eq!(units_held(&app, "2026-12-31").await, 100_426_000);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_allowance_is_categorized_as_any_booking_what_the_owner_set_staying() {
    let app = app(&kmymoney()).await;
    documents(&app, &["union-year-end-allowance"]).await;
    let allowance = cash_rows(&app)
        .await
        .into_iter()
        .find(|row| row.amount == 150_00)
        .unwrap();
    assert_eq!(allowance.category, Categorized::None);
    set_category(&app, allowance.id, "Förderung").await;

    // A second copy of the statement, and the one of the year before.
    let copy = document_changed(
        "union-year-end-allowance",
        &[("Musterbank eG", "Musterbank AG")],
    );
    upload(&app, &[("copy.pdf", &copy)]).await;
    documents(&app, &["union-year-end-fee"]).await;

    let rows = cash_rows(&app).await;
    assert_eq!(rows.len(), 6);
    let still = rows.iter().find(|row| row.amount == 150_00).unwrap();
    assert_eq!(still.id, allowance.id);
    assert_eq!(
        still.category,
        Categorized::One {
            name: "Förderung".into()
        }
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn units_carried_over_held_or_in_the_depotauszug_that_the_depot_does_not_hold_are_listed() {
    let app = app(&kmymoney()).await;
    // Without the statement of 2025, whose fee sold 0,030 units.
    documents(&app, &["union-year-end-allowance"]).await;
    let statement = id_of(&app, &document_sample("union-year-end-allowance")).await;

    let mismatch = |day: &str, printed, held| DepotMismatch {
        document: statement,
        day: day.into(),
        what: Mismatched::Units {
            depot: "UniProfiRente".into(),
            security: "Beispiel Global".into(),
            printed,
            held,
        },
    };
    assert_eq!(
        flagged(&app).await.depots,
        [
            mismatch("2025-12-24", 99_970_000, 100 * UNIT),
            mismatch("2026-12-24", 100_426_000, 100_456_000),
            mismatch("2026-12-31", 100_426_000, 100_456_000),
        ]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_cash_account_not_back_at_zero_after_an_abrechnung_is_listed() {
    let app = app(&kmymoney()).await;
    documents(&app, &["union-year-end-fee"]).await;
    // A payment in, not an allowance: its money came from elsewhere.
    let paid = document_changed(
        "union-year-end-allowance",
        &[("Kauf aus Zulage*1", "Kauf*1           ")],
    );
    upload(&app, &[("paid.pdf", &paid)]).await;
    let statement = id_of(&app, &paid).await;

    assert_eq!(
        flagged(&app).await.depots,
        [DepotMismatch {
            document: statement,
            day: "2026-12-24".into(),
            what: Mismatched::Cash {
                account: CASH.into(),
                printed: Money {
                    amount: 0,
                    currency: "EUR".into(),
                },
                booked: Money {
                    amount: -150_00,
                    currency: "EUR".into(),
                },
            },
        }]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn statements_up_to_2024_are_not_imported() {
    let app = app(&kmymoney()).await;
    let of_2024 = document_changed(
        "union-year-end-fee",
        &[("24.12.2024", "24.12.2023"), ("2025", "2024")],
    );
    upload(&app, &[("2024.pdf", &of_2024)]).await;

    // Read, its fee among what it says, yet not booked.
    let fees: i64 = sqlx::query_scalar("SELECT count(*) FROM union_fact WHERE kind = 'fee'")
        .fetch_one(app.ledger.pool())
        .await
        .unwrap();
    assert_eq!(fees, 1);
    assert_eq!(booked(&app).await, []);
    assert_eq!(flagged(&app).await.depots, []);
    let cash: Option<i64> =
        sqlx::query_scalar("SELECT cash_account_id FROM account WHERE name = 'UniProfiRente'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
    assert_eq!(cash, None);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_booking_up_to_2024_on_a_statement_of_2025_is_not_imported() {
    let app = app(&kmymoney()).await;
    let late = document_changed("union-year-end-fee", &[("22.12.2025", "27.12.2024")]);
    upload(&app, &[("late.pdf", &late)]).await;

    let booked: i64 = sqlx::query_scalar("SELECT count(*) FROM union_booking")
        .fetch_one(app.ledger.pool())
        .await
        .unwrap();
    assert_eq!(booked, 0);
    app.ledger.close().await.unwrap();
}
