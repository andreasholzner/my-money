//! ING DiBa's depot notices imported (US-93), as the owner has them:
//! KMyMoney's history holds the depot with the securities bought up to
//! 2024, and Diba Extra, the account their money is settled on, which has
//! no imported statements.

use crate::history::{Account, Category, History, Leg, Security, Trade, TradeKind, Transaction};
use crate::test_app::*;
use my_money_types::{
    Categorized, DepotMismatch, FlaggedStatements, Mismatched, Money, TransactionPage,
    TransactionRow, transactions_path,
};

const UNIT: i64 = 1_000_000;

const EXTRA: usize = 0;
const DEPOT: usize = 1;

const FONDS: usize = 0;
const WORLD: usize = 1;

/// Diba Extra, KMyMoney's depot of the Direkt-Depot, with 10,5 units of
/// "Beispiel Fonds" bought up to 2024 for 1.915,00, as much as the sale's
/// notice takes its cost to be, and 100 of "Beispiel World ETF", each
/// known by its ISIN as its symbol.
fn kmymoney() -> History {
    kmymoney_with_cost(1_915_00)
}

/// [`kmymoney`], "Beispiel Fonds" bought for `cost`.
fn kmymoney_with_cost(cost: i64) -> History {
    let bought = |security, units, amount| Transaction {
        date: "2024-06-17".into(),
        payee: None,
        legs: vec![Leg {
            account: EXTRA,
            amount: 0,
            statement_text: None,
        }],
        splits: vec![],
        trades: vec![Trade {
            depot: DEPOT,
            security,
            kind: TradeKind::Buy,
            units,
            amount,
            currency: "EUR".into(),
        }],
        opening: false,
    };
    let security = |name: &str, symbol: &str, currency: &str| Security {
        name: name.into(),
        symbol: Some(symbol.into()),
        currency: currency.into(),
    };
    let in_euro = |account: Account| Account {
        currency: "EUR".into(),
        ..account
    };
    History {
        accounts: vec![
            in_euro(account("Diba Extra", "ING Diba", Some("0987654321"))),
            in_euro(Account {
                depot: true,
                ..account("DiBa Depot", "ING Diba", Some("1234567890"))
            }),
        ],
        categories: vec![Category {
            name_de: "Dividende".into(),
            name_no: "Utbytte".into(),
            parent: None,
        }],
        securities: vec![
            security("Beispiel Fonds A USD", "LU0000000001", "USD"),
            security("Beispiel World Quality ETF", "IE0000000002", "EUR"),
        ],
        transactions: vec![
            bought(FONDS, 10_500_000, cost),
            bought(WORLD, 100 * UNIT, 0),
        ],
        ..History::default()
    }
}

/// The sample document `name`, with each `(from, to)` put in its text in
/// turn, as [`changed_all`] does for statements.
fn document_changed(name: &str, changes: &[(&str, &str)]) -> Vec<u8> {
    let mut bytes = document_sample(name);
    for (from, to) in changes {
        assert_eq!(from.len(), to.len());
        let at = bytes
            .windows(from.len())
            .position(|window| window == from.as_bytes())
            .unwrap_or_else(|| panic!("{from} is not in {name}"));
        bytes[at..at + from.len()].copy_from_slice(to.as_bytes());
    }
    bytes
}

async fn documents(app: &App, names: &[&str]) {
    let files: Vec<(String, Vec<u8>)> = names
        .iter()
        .map(|name| (format!("{name}.pdf"), document_sample(name)))
        .collect();
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    upload(app, &files).await;
}

/// A trade as the tests see it: its day, kind, security, units, amount,
/// and the account its money is on, with the amount there.
type Traded = (String, String, String, i64, i64, Option<(String, i64)>);

/// The depot's trades of 2025, by day.
async fn trades(app: &App) -> Vec<Traded> {
    // The trade, with the account its money is on and the amount there.
    type Row = (
        String,
        String,
        String,
        i64,
        i64,
        Option<String>,
        Option<i64>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT txn.date, trade.kind, security.name, trade.units, trade.amount, \
                account.name, leg.amount \
         FROM trade JOIN security ON security.id = trade.security_id \
         JOIN txn ON txn.id = trade.txn_id \
         LEFT JOIN leg ON leg.txn_id = txn.id \
         LEFT JOIN account ON account.id = leg.account_id \
         WHERE txn.date > '2024-12-31' ORDER BY txn.date, trade.id",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    rows.into_iter()
        .map(|(day, kind, security, units, amount, account, leg)| {
            (day, kind, security, units, amount, account.zip(leg))
        })
        .collect()
}

fn trade(day: &str, kind: &str, security: &str, units: i64, amount: i64, leg: i64) -> Traded {
    (
        day.into(),
        kind.into(),
        security.into(),
        units,
        amount,
        Some(("Diba Extra".into(), leg)),
    )
}

async fn account_id(app: &App, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
        .bind(name)
        .fetch_one(app.ledger.pool())
        .await
        .unwrap()
}

/// Diba Extra's rows of 2025, KMyMoney's buys of 2024 left out.
async fn of_2025(app: &App) -> Vec<TransactionRow> {
    let page: TransactionPage =
        get_json(app, &transactions_path(account_id(app, "Diba Extra").await)).await;
    page.rows
        .into_iter()
        .filter(|row| row.date.as_str() > "2024-12-31")
        .collect()
}

async fn flagged(app: &App) -> FlaggedStatements {
    get_json(app, my_money_types::FLAGGED_PATH).await
}

#[tokio::test]
async fn each_trade_is_booked_on_the_depot_its_endbetrag_on_diba_extra_once() {
    let app = app(&kmymoney()).await;
    documents(&app, &["ing-buy-2025", "ing-sale-2025"]).await;
    // A second copy of the buy's notice, as downloaded again.
    let copy = document_changed("ing-buy-2025", &[("Antworten.", "Antworten!")]);
    upload(&app, &[("copy.pdf", &copy)]).await;

    assert_eq!(
        trades(&app).await,
        [
            trade(
                "2025-01-15",
                "buy",
                "Beispiel World Quality ETF",
                1_500_000,
                100_00,
                -100_00
            ),
            trade(
                "2025-05-21",
                "sell",
                "Beispiel Fonds A USD",
                -10_500_000,
                -1_855_00,
                1_855_00
            ),
        ]
    );
    // Diba Extra, which the notices name, is the depot's cash account.
    let cash: Option<i64> =
        sqlx::query_scalar("SELECT cash_account_id FROM account WHERE name = 'DiBa Depot'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
    assert_eq!(cash, Some(account_id(&app, "Diba Extra").await));
    assert_eq!(of_2025(&app).await.len(), 2);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_cancelled_order_is_not_booked() {
    let app = app(&kmymoney()).await;
    documents(&app, &["ing-buy-2025"]).await;
    let cancellation = document_changed(
        "ing-cancellation",
        &[("Ordernummer 100000001.001", "Ordernummer 100000101.001")],
    );
    upload(&app, &[("storno.pdf", &cancellation)]).await;

    assert_eq!(trades(&app).await, []);
    app.ledger.close().await.unwrap();
}

/// The prices kept from documents: each security's name, day, currency,
/// price in hundredths and the document's name.
async fn document_prices(app: &App, names: &[&str]) -> Vec<(String, String, String, i64, String)> {
    let mut of_document = std::collections::HashMap::new();
    for name in names {
        of_document.insert(id_of(app, &document_sample(name)).await, name.to_string());
    }
    let prices: Vec<(String, String, String, i64, i64, i64)> = sqlx::query_as(
        "SELECT security.name, price.date, price.currency, numerator, denominator, document_id \
         FROM price JOIN security ON security.id = price.security_id \
         WHERE document_id IS NOT NULL ORDER BY price.date, security.name",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    prices
        .into_iter()
        .map(|(name, day, currency, numerator, denominator, document)| {
            (
                name,
                day,
                currency,
                numerator * 100 / denominator,
                of_document[&document].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_prices_of_the_notices_and_depot_statements_are_kept_with_them() {
    let app = app(&kmymoney()).await;
    let names = [
        "ing-trade-settlement",
        "ing-year-end-depot-statement",
        "ing-buy-2025",
        "ing-depot-statement-2025",
        "ing-sale-2025",
    ];
    documents(&app, &names).await;

    let price = |name: &str, day: &str, currency: &str, hundredths, document: &str| {
        (
            name.to_string(),
            day.to_string(),
            currency.to_string(),
            hundredths,
            document.to_string(),
        )
    };
    const FONDS: &str = "Beispiel Fonds A USD";
    const WORLD: &str = "Beispiel World Quality ETF";
    assert_eq!(
        document_prices(&app, &names).await,
        [
            price(FONDS, "2016-02-15", "EUR", 612_84, "ing-trade-settlement"),
            price(
                FONDS,
                "2024-12-31",
                "USD",
                195_00,
                "ing-year-end-depot-statement"
            ),
            price(
                WORLD,
                "2024-12-31",
                "EUR",
                66_00,
                "ing-year-end-depot-statement"
            ),
            price(WORLD, "2025-01-15", "EUR", 66_67, "ing-buy-2025"),
            price(
                FONDS,
                "2025-03-31",
                "EUR",
                180_00,
                "ing-depot-statement-2025"
            ),
            price(
                WORLD,
                "2025-03-31",
                "EUR",
                60_00,
                "ing-depot-statement-2025"
            ),
            price(FONDS, "2025-05-21", "USD", 200_00, "ing-sale-2025"),
        ]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_historys_price_is_kept_over_a_notices_of_the_same_day() {
    let app = app(&History {
        prices: vec![crate::history::Price {
            security: WORLD,
            date: "2025-01-15".into(),
            currency: "EUR".into(),
            numerator: 6_500,
            denominator: 100,
        }],
        ..kmymoney()
    })
    .await;
    documents(&app, &["ing-buy-2025"]).await;

    assert_eq!(document_prices(&app, &["ing-buy-2025"]).await, []);
    let kept: Vec<(i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT numerator, denominator, document_id FROM price WHERE date = '2025-01-15'",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(kept, [(6_500, 100, None)]);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_cancelled_orders_price_is_not_kept() {
    let app = app(&kmymoney()).await;
    documents(&app, &["ing-buy-2025"]).await;
    let cancellation = document_changed(
        "ing-cancellation",
        &[("Ordernummer 100000001.001", "Ordernummer 100000101.001")],
    );
    upload(&app, &[("storno.pdf", &cancellation)]).await;

    assert_eq!(document_prices(&app, &["ing-buy-2025"]).await, []);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn income_paid_out_is_a_distribution_on_diba_extra_none_paid_nothing() {
    let app = app(&kmymoney()).await;
    documents(&app, &["ing-distribution-2025", "ing-advance-lump-sum"]).await;

    assert_eq!(
        trades(&app).await,
        [trade(
            "2025-03-05",
            "dividend",
            "Beispiel World Quality ETF",
            0,
            12_34,
            12_34
        )]
    );
    let rows = of_2025(&app).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].payee.as_deref(), Some("Beispiel World Quality ETF"));
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn income_is_categorized_as_any_booking_what_the_owner_set_staying() {
    let app = app(&kmymoney()).await;
    documents(&app, &["ing-distribution-2025"]).await;
    let income = of_2025(&app).await[0].clone();
    assert_eq!(income.category, Categorized::None);
    set_category(&app, income.id, "Dividende").await;

    documents(&app, &["ing-buy-2025", "ing-sale-2025"]).await;

    let after = of_2025(&app).await;
    let still = after.iter().find(|row| row.amount == 12_34).unwrap();
    assert_eq!(still.id, income.id);
    assert_eq!(
        still.category,
        Categorized::One {
            name: "Dividende".into()
        }
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_depot_statement_holding_what_the_depot_holds_lists_nothing() {
    let app = app(&kmymoney()).await;
    documents(
        &app,
        &[
            "ing-year-end-depot-statement",
            "ing-buy-2025",
            "ing-depot-statement-2025",
        ],
    )
    .await;

    assert_eq!(flagged(&app).await.depots, []);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_depot_statement_the_depot_does_not_hold_lists_the_security_and_the_difference() {
    let app = app(&kmymoney()).await;
    // Without the buy of 1,5 units in January, and with the sale of all of
    // "Beispiel Fonds" in May, after the statement.
    documents(&app, &["ing-depot-statement-2025", "ing-sale-2025"]).await;
    let statement = id_of(&app, &document_sample("ing-depot-statement-2025")).await;

    let depot_mismatch = |security: &str, printed, held| DepotMismatch {
        document: statement,
        day: "2025-03-31".into(),
        what: Mismatched::Units {
            depot: "DiBa Depot".into(),
            security: security.into(),
            printed,
            held,
        },
    };
    assert_eq!(
        flagged(&app).await.depots,
        [depot_mismatch(
            "Beispiel World Quality ETF",
            101_500_000,
            100 * UNIT
        )]
    );

    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_security_the_depot_holds_that_the_statement_does_not_list_is_listed() {
    let mut history = kmymoney();
    history.securities.push(Security {
        name: "Beispiel Rest".into(),
        symbol: Some("DE0000000004".into()),
        currency: "EUR".into(),
    });
    let mut rest = history.transactions[0].clone();
    rest.trades[0].security = 2;
    rest.trades[0].units = 5 * UNIT;
    history.transactions.push(rest);
    let app = app(&history).await;
    documents(&app, &["ing-year-end-depot-statement"]).await;
    let statement = id_of(&app, &document_sample("ing-year-end-depot-statement")).await;

    assert_eq!(
        flagged(&app).await.depots,
        [DepotMismatch {
            document: statement,
            day: "2024-12-31".into(),
            what: Mismatched::Units {
                depot: "DiBa Depot".into(),
                security: "Beispiel Rest".into(),
                printed: 0,
                held: 5 * UNIT,
            },
        }]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_sale_whose_gain_is_the_one_its_notice_prints_lists_nothing() {
    let app = app(&kmymoney()).await;
    documents(&app, &["ing-sale-2025"]).await;

    assert_eq!(flagged(&app).await.depots, []);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_sale_whose_gain_differs_from_the_one_its_notice_prints_is_listed_with_both() {
    // Bought for 15,00 less than the notice takes the cost to be.
    let app = app(&kmymoney_with_cost(1_900_00)).await;
    documents(&app, &["ing-sale-2025"]).await;
    let notice = id_of(&app, &document_sample("ing-sale-2025")).await;

    assert_eq!(
        flagged(&app).await.depots,
        [DepotMismatch {
            document: notice,
            day: "2025-05-21".into(),
            what: Mismatched::Gain {
                depot: "DiBa Depot".into(),
                security: "Beispiel Fonds A USD".into(),
                printed: Money {
                    currency: "EUR".into(),
                    amount: -60_00,
                },
                computed: Money {
                    currency: "EUR".into(),
                    amount: 1_855_00 - 1_900_00,
                },
            },
        }]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn diba_extra_stays_without_imported_statements_its_transfers_derived() {
    let app = app(&kmymoney()).await;
    let extra = account_id(&app, "Diba Extra").await;
    sqlx::query("UPDATE account SET without_statements = 1 WHERE id = ?")
        .bind(extra)
        .execute(app.ledger.pool())
        .await
        .unwrap();
    documents(&app, &["ing-sale-2025"]).await;

    let (without_statements, sources): (bool, String) = sqlx::query_as(
        "SELECT account.without_statements, \
                (SELECT group_concat(DISTINCT source) FROM leg WHERE account_id = account.id \
                 AND txn_id IN (SELECT id FROM txn WHERE date > '2024-12-31')) \
         FROM account WHERE id = ?",
    )
    .bind(extra)
    .fetch_one(app.ledger.pool())
    .await
    .unwrap();
    assert!(without_statements);
    assert_eq!(sources, "notice");
    app.ledger.close().await.unwrap();
}
