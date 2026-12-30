//! DNB's fund documents imported on the ASK's depot (US-94), as the owner
//! has them: KMyMoney's history holds the funds bought up to 2024, the
//! savings plan's account and the depot.

use crate::history::{Account, History, Leg, Security, Trade, TradeKind, Transaction};
use crate::import::depot_booking::{self, Importer};
use crate::price::tests::every_price;
use crate::test_app::*;
use my_money_types::{
    DepotMismatch, FlaggedStatements, Mismatched, Money, ThingToDo, ThingsToDo, TransactionPage,
    TransactionRow, transactions_path, transfer_to_path,
};

const UNIT: i64 = 1_000_000;

const PLAN: usize = 1;
const DEPOT: usize = 2;

const TEKNOLOGI: usize = 0;
const STOREBRAND: usize = 1;
const EKSEMPEL: usize = 2;

/// The current account the samples know, the savings plan's account, KMyMoney's
/// depot of the ASK, with its funds as bought up to 2024: 9 units of DNB
/// Teknologi, `storebrand` of Storebrand Global Indeks, 700 shares of
/// Eksempel ASA.
fn kmymoney(storebrand: i64) -> History {
    let bought = |security, units| Transaction {
        date: "2024-06-18".into(),
        payee: None,
        legs: vec![Leg {
            account: PLAN,
            amount: 0,
            statement_text: None,
        }],
        splits: vec![],
        trades: vec![Trade {
            depot: DEPOT,
            security,
            kind: TradeKind::Buy,
            units,
            amount: 0,
            currency: "NOK".into(),
        }],
        opening: false,
    };
    let security = |name: &str, symbol: &str| Security {
        name: name.into(),
        symbol: Some(symbol.into()),
        currency: "NOK".into(),
    };
    History {
        accounts: vec![
            account("DNB brukskonto", "DNB", Some("1234.56.78903")),
            account("DNB Aksjer ASK (Verrechnung)", "DNB", Some("1234.56.78901")),
            Account {
                depot: true,
                ..account("DNB Aksjer ASK", "DNB", Some("01234.5678901"))
            },
        ],
        securities: vec![
            security("DNB Teknologi A", "NO0010337678"),
            security("Storebrand Global Indeks N", "NO0010817851"),
            security("Eksempel", "EKS"),
        ],
        transactions: vec![
            bought(TEKNOLOGI, 9 * UNIT),
            bought(STOREBRAND, storebrand),
            bought(EKSEMPEL, 700 * UNIT),
        ],
        ..History::default()
    }
}

async fn ask_app() -> App {
    app(&kmymoney(20 * UNIT)).await
}

async fn documents(app: &App, names: &[&str]) {
    let files: Vec<(String, Vec<u8>)> = names
        .iter()
        // Named as DNB names its files, which dates those printing no date.
        .map(|name| (format!("2025-12-31_-_{name}.pdf"), document_sample(name)))
        .collect();
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    upload(app, &files).await;
}

/// The trades DNB's fund documents booked, by day: their kind, security,
/// units, amount, and the account their money is on, if any.
async fn trades(app: &App) -> Vec<(String, String, String, i64, i64, Option<String>)> {
    depot_booking::tests::booked(&app.ledger, Importer::DnbFunds)
        .await
        .into_iter()
        .filter_map(|booked| {
            let trade = booked.trade?;
            let account = booked.legs.into_iter().next().map(|(account, _)| account);
            Some((
                booked.day,
                trade.kind,
                trade.security,
                trade.units,
                trade.amount,
                account,
            ))
        })
        .collect()
}

fn trade(
    day: &str,
    kind: &str,
    security: &str,
    units: i64,
    amount: i64,
    account: Option<&str>,
) -> (String, String, String, i64, i64, Option<String>) {
    (
        day.into(),
        kind.into(),
        security.into(),
        units,
        amount,
        account.map(Into::into),
    )
}

async fn account_id(app: &App, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
        .bind(name)
        .fetch_one(app.ledger.pool())
        .await
        .unwrap()
}

async fn rows(app: &App, name: &str) -> Vec<TransactionRow> {
    let page: TransactionPage =
        get_json(app, &transactions_path(account_id(app, name).await)).await;
    page.rows
}

async fn flagged(app: &App) -> FlaggedStatements {
    get_json(app, my_money_types::FLAGGED_PATH).await
}

#[tokio::test]
async fn the_trades_of_the_statements_and_receipts_are_booked_once_the_move_and_cancelled_ones_not()
{
    let app = ask_app().await;
    documents(
        &app,
        &[
            "dnb-fund-receipt-old",
            "dnb-fund-statement",
            "dnb-fund-receipt-feb",
            "dnb-fund-move",
            "dnb-fund-receipt-buy",
            "dnb-fund-receipt-cancelled",
        ],
    )
    .await;

    assert_eq!(
        trades(&app).await,
        [
            trade("2025-01-20", "buy", "DNB Teknologi A", UNIT, 5_000_00, None),
            // On the statement and on the receipt of February: once.
            trade("2025-02-18", "buy", "DNB Teknologi A", UNIT, 5_000_00, None),
            trade(
                "2025-02-19",
                "buy",
                "Storebrand Global Indeks N",
                2_500_000,
                5_000_00,
                None
            ),
            trade(
                "2025-04-23",
                "buy",
                "DNB Teknologi A",
                1_250_000,
                5_000_00,
                None
            ),
            trade(
                "2025-04-23",
                "buy",
                "Storebrand Global Indeks N",
                2_500_000,
                5_000_00,
                None
            ),
        ]
    );
    // Each receipt's units held after it are the depot's.
    assert_eq!(flagged(&app).await.depots, []);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_savings_plan_buy_is_the_debit_on_the_account_that_paid_for_it() {
    let app = ask_app().await;
    upload(&app, &[("plan.pdf", &sample("dnb-ask-plan"))]).await;
    let debits_before: Vec<i64> = rows(&app, "DNB Aksjer ASK (Verrechnung)")
        .await
        .iter()
        .map(|row| row.id)
        .collect();
    let to_review = crate::review::count(&app.ledger).await.unwrap();
    documents(&app, &["dnb-fund-statement"]).await;

    let plan = "DNB Aksjer ASK (Verrechnung)";
    assert_eq!(
        trades(&app).await,
        [
            trade(
                "2025-02-18",
                "buy",
                "DNB Teknologi A",
                UNIT,
                5_000_00,
                Some(plan)
            ),
            // Debited the day before, the debit naming it.
            trade(
                "2025-02-18",
                "buy",
                "Storebrand Global Indeks N",
                2_500_000,
                5_000_00,
                Some(plan)
            ),
        ]
    );
    let named: Vec<(String, String)> = sqlx::query_as(
        "SELECT security.name, leg.statement_text FROM trade \
         JOIN security ON security.id = trade.security_id JOIN leg ON leg.txn_id = trade.txn_id \
         WHERE leg.source = 'statement'",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(named.len(), 2);
    for (security, text) in &named {
        let first = security
            .split_whitespace()
            .nth(if security.starts_with("DNB") { 1 } else { 0 });
        assert!(text.contains(first.unwrap()), "{security}: {text}");
    }
    // The debits stay the rows they were, now trades: no category, no
    // longer to review.
    let rows = rows(&app, plan).await;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    assert_eq!(ids, debits_before);
    let traded: Vec<&TransactionRow> = rows
        .iter()
        .filter(|row| row.trade.is_some() && row.date.as_str() > "2024-12-31")
        .collect();
    assert_eq!(traded.len(), 2);
    assert!(
        traded
            .iter()
            .all(|row| row.category == my_money_types::Categorized::None)
    );
    assert_eq!(
        crate::review::count(&app.ledger).await.unwrap(),
        to_review - 2
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_sales_money_is_on_the_cash_account_the_payslip_names_made_without_statements() {
    let app = ask_app().await;
    documents(
        &app,
        &[
            "dnb-fund-receipt-old",
            "dnb-fund-statement",
            "dnb-fund-receipt-buy",
        ],
    )
    .await;
    // No document names the cash account yet: the sale has no money.
    documents(&app, &["dnb-fund-receipt-sale"]).await;
    assert_eq!(
        trades(&app).await.last(),
        Some(&trade(
            "2025-07-03",
            "sell",
            "DNB Teknologi A",
            -12_250_000,
            -73_500_00,
            None
        ))
    );

    documents(&app, &["dnb-dividend-payslip"]).await;
    let cash = "DNB Aksjesparekonto";
    assert_eq!(
        trades(&app).await.last(),
        Some(&trade(
            "2025-07-03",
            "sell",
            "DNB Teknologi A",
            -12_250_000,
            -73_500_00,
            Some(cash)
        ))
    );
    let (number, without, linked): (String, bool, bool) = sqlx::query_as(
        "SELECT number, without_statements, \
                EXISTS (SELECT 1 FROM account AS depot \
                        WHERE depot.name = 'DNB Aksjer ASK' AND depot.cash_account_id = account.id) \
         FROM account WHERE name = ?",
    )
    .bind(cash)
    .fetch_one(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!((number.as_str(), without, linked), ("1234567", true, true));
    // The payslip's dividend (US-55), and the sale.
    let rows = rows(&app, cash).await;
    let rows: Vec<&TransactionRow> = rows.iter().filter(|row| row.amount != 1_400_00).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].date.as_str(), rows[0].amount),
        ("2025-07-03", 73_500_00)
    );
    assert!(rows[0].trade.is_some());
    // The depot holds no more of the fund sold.
    let held: i64 = sqlx::query_scalar(
        "SELECT sum(units) FROM trade JOIN security ON security.id = trade.security_id \
         WHERE security.name = 'DNB Teknologi A'",
    )
    .fetch_one(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(held, 0);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn units_a_receipt_or_the_half_year_report_holds_that_the_depot_does_not_are_listed() {
    // KMyMoney had 19 units of Storebrand at the end of 2024, not 20.
    let app = app(&kmymoney(19 * UNIT)).await;
    documents(&app, &["dnb-fund-receipt-old", "dnb-ask-report"]).await;

    let depots = flagged(&app).await.depots;
    let units: Vec<(String, String, i64, i64)> = depots
        .iter()
        .filter_map(|mismatch| match &mismatch.what {
            Mismatched::Units {
                security,
                printed,
                held,
                ..
            } => Some((mismatch.day.clone(), security.clone(), *printed, *held)),
            Mismatched::Cash { .. } | Mismatched::Gain { .. } => None,
        })
        .collect();
    assert_eq!(
        units,
        [
            (
                "2025-01-20".into(),
                "Storebrand Global Indeks N".into(),
                20 * UNIT,
                19 * UNIT
            ),
            // The half-year report: Teknologi is short of the buys after
            // January, which no document here prints.
            (
                "2025-06-30".into(),
                "DNB Teknologi A".into(),
                12_250_000,
                10 * UNIT
            ),
            (
                "2025-06-30".into(),
                "Storebrand Global Indeks N".into(),
                25 * UNIT,
                19 * UNIT
            ),
        ]
    );
    // Eksempel ASA is KMyMoney's Eksempel, which now has its ISIN.
    let isin: Option<String> =
        sqlx::query_scalar("SELECT isin FROM security WHERE name = 'Eksempel'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
    assert_eq!(isin.as_deref(), Some("NO0000000001"));
    let things: ThingsToDo = get_json(&app, my_money_types::THINGS_TO_DO_PATH).await;
    assert!(
        things
            .lines
            .contains(&ThingToDo::DepotMismatches { documents: 2 }),
        "{things:?}"
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_difference_within_dnbs_rounding_is_made_up_and_not_listed() {
    // KMyMoney had 0,0001 units of Storebrand more than DNB's register.
    let app = app(&kmymoney(20 * UNIT + 100)).await;
    documents(&app, &["dnb-fund-receipt-old", "dnb-fund-statement"]).await;

    assert_eq!(flagged(&app).await.depots, []);
    let made_up: Vec<(String, String, i64)> = trades(&app)
        .await
        .into_iter()
        .filter(|(_, _, _, _, amount, _)| *amount == 0)
        .map(|(day, kind, _, units, _, _)| (day, kind, units))
        .collect();
    assert_eq!(made_up, [("2025-01-20".into(), "remove".into(), -100)]);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_sale_nothing_paid_stays_the_transaction_it_was_at_the_next_change() {
    let app = ask_app().await;
    documents(&app, &["dnb-dividend-payslip", "dnb-fund-receipt-sale"]).await;
    let sale = async || -> i64 {
        sqlx::query_scalar(
            "SELECT leg.txn_id FROM leg JOIN account ON account.id = leg.account_id \
             WHERE account.name = 'DNB Aksjesparekonto' AND leg.amount = 7350000",
        )
        .fetch_one(app.ledger.pool())
        .await
        .unwrap()
    };
    let before = sale().await;

    documents(&app, &["dnb-fund-statement"]).await;

    // So what the owner set on it stays too.
    assert_eq!(sale().await, before);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_prices_the_documents_print_are_kept_with_them_after_every_change() {
    let app = ask_app().await;
    // The payslip makes the depot's cash account, so the steps of other
    // banks' depots go over it too at each change.
    documents(&app, &["dnb-dividend-payslip", "dnb-fund-receipt-sale"]).await;
    documents(&app, &["dnb-fund-statement"]).await;

    let prices: Vec<(String, String, i64, i64, Option<i64>)> = every_price(&app.ledger)
        .await
        .into_iter()
        .filter(|price| price.day.as_str() > "2024-12-31")
        .map(|price| {
            let (numerator, denominator) = price.price;
            (
                price.name,
                price.day,
                numerator,
                denominator,
                price.document,
            )
        })
        .collect();
    let receipt = id_of(&app, &document_sample("dnb-fund-receipt-sale")).await;
    let statement = id_of(&app, &document_sample("dnb-fund-statement")).await;
    let price = |name: &str, day: &str, price: i64, document| {
        (
            name.to_string(),
            day.to_string(),
            price,
            10_000,
            Some(document),
        )
    };
    assert_eq!(
        prices,
        [
            // The trades of the monthly statement, and its holdings.
            price("DNB Teknologi A", "2025-02-18", 50_000_000, statement),
            price(
                "Storebrand Global Indeks N",
                "2025-02-19",
                20_000_000,
                statement
            ),
            price(
                "Storebrand Global Indeks N",
                "2025-02-26",
                20_100_000,
                statement
            ),
            price("DNB Teknologi A", "2025-02-27", 51_000_000, statement),
            // The sale of the receipt, and its holdings.
            price("DNB Teknologi A", "2025-07-03", 60_000_000, receipt),
            price(
                "Storebrand Global Indeks N",
                "2025-07-03",
                20_000_000,
                receipt
            ),
        ]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_cash_the_reports_state_is_checked_against_the_cash_account() {
    let app = ask_app().await;
    documents(
        &app,
        &[
            "dnb-fund-receipt-old",
            "dnb-fund-statement",
            "dnb-fund-receipt-buy",
            "dnb-ask-report",
            "dnb-fund-receipt-sale",
            "dnb-securities-tax",
        ],
    )
    .await;
    let cash = |depots: &[DepotMismatch]| -> Vec<(String, i64, i64)> {
        depots
            .iter()
            .filter_map(|mismatch| match &mismatch.what {
                Mismatched::Cash {
                    printed, booked, ..
                } => Some((mismatch.day.clone(), printed.amount, booked.amount)),
                Mismatched::Units { .. } | Mismatched::Gain { .. } => None,
            })
            .collect()
    };
    assert_eq!(
        cash(&flagged(&app).await.depots),
        [
            ("2025-06-30".into(), 15_000_00, 0),
            ("2025-12-31".into(), 400_00, 73_500_00),
        ]
    );
    let shown = flagged(&app).await.depots[0].clone();
    assert_eq!(
        shown.what,
        Mismatched::Cash {
            account: "DNB Aksjesparekonto".into(),
            printed: Money {
                currency: "NOK".into(),
                amount: 15_000_00
            },
            booked: Money {
                currency: "NOK".into(),
                amount: 0
            },
        }
    );

    // The owner says the 15.000,00 paid on 28.01.2025 went into the ASK:
    // its leg there is derived (US-80), and the half-year's cash matches.
    upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
    let paid = rows(&app, "DNB brukskonto")
        .await
        .into_iter()
        .find(|row| row.amount == -15_000_00)
        .unwrap();
    let to = account_id(&app, "DNB Aksjesparekonto").await;
    let set = request(
        &app,
        "PUT",
        &transfer_to_path(paid.id),
        Some(&serde_json::json!({ "account_id": to })),
    )
    .await;
    assert_eq!(set.status(), axum::http::StatusCode::NO_CONTENT);
    assert_eq!(
        cash(&flagged(&app).await.depots),
        [("2025-12-31".into(), 400_00, 88_500_00)]
    );
    app.ledger.close().await.unwrap();
}

/// KMyMoney's history as above, with Eksempel's salary of two lots up to
/// 2024 from the payee "Eksempel", categorized as salary, and a category
/// for dividends.
fn with_salary() -> History {
    let mut history = kmymoney(20 * UNIT);
    history.categories = vec![
        crate::history::Category {
            name_de: "Gehalt".into(),
            name_no: "Lønn".into(),
            parent: None,
        },
        crate::history::Category {
            name_de: "Dividende".into(),
            name_no: "Utbytte".into(),
            parent: None,
        },
    ];
    for date in ["2023-12-05", "2024-12-03"] {
        history.transactions.push(Transaction {
            date: date.into(),
            payee: Some("Eksempel".into()),
            legs: vec![Leg {
                account: PLAN,
                amount: 15_000_00,
                statement_text: None,
            }],
            splits: vec![crate::history::Split {
                category: 0,
                amount: 15_000_00,
                currency: "NOK".into(),
            }],
            trades: vec![],
            opening: false,
        });
    }
    history
}

/// A transaction on the ASK's cash account: its day, payee, amount, and
/// its trade's kind, units and amount, if any.
type OnCash = (String, Option<String>, i64, Option<(String, i64, i64)>);

/// The transactions on the ASK's cash account, by day.
async fn on_cash_account(app: &App) -> Vec<OnCash> {
    type Row = (
        String,
        Option<String>,
        i64,
        Option<String>,
        Option<i64>,
        Option<i64>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT txn.date, payee.name, leg.amount, trade.kind, trade.units, trade.amount \
             FROM leg JOIN txn ON txn.id = leg.txn_id \
             JOIN account ON account.id = leg.account_id \
             LEFT JOIN payee ON payee.id = txn.payee_id \
             LEFT JOIN trade ON trade.txn_id = txn.id \
             WHERE account.name = 'DNB Aksjesparekonto' ORDER BY txn.date, leg.id",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    rows.into_iter()
        .map(|(day, payee, amount, kind, units, traded)| {
            (
                day,
                payee,
                amount,
                kind.map(|kind| (kind, units.unwrap(), traded.unwrap())),
            )
        })
        .collect()
}

fn on_cash(day: &str, payee: Option<&str>, amount: i64, trade: Option<(&str, i64, i64)>) -> OnCash {
    (
        day.into(),
        payee.map(Into::into),
        amount,
        trade.map(|(kind, units, amount)| (kind.into(), units, amount)),
    )
}

#[tokio::test]
async fn a_lot_is_salary_from_the_employer_on_the_cash_account_and_a_buy_of_its_shares() {
    let app = app(&with_salary()).await;
    documents(&app, &["dnb-dividend-payslip", "dnb-vps-lot"]).await;

    let lot = on_cash_account(&app).await;
    assert_eq!(
        lot[1..],
        [
            on_cash("2025-11-25", Some("Eksempel"), 25_000_00, None),
            on_cash(
                "2025-11-25",
                None,
                -25_000_00,
                Some(("buy", 500 * UNIT, 25_000_00))
            ),
        ]
    );
    // The salary is categorized as the payee's always was; the buy is a
    // trade, in no category.
    let rows = rows(&app, "DNB Aksjesparekonto").await;
    let salary = rows
        .iter()
        .find(|row| row.amount == 25_000_00)
        .expect("the salary");
    assert_eq!(
        salary.category,
        my_money_types::Categorized::One {
            name: "Gehalt".into()
        }
    );
    let buy = rows.iter().find(|row| row.amount == -25_000_00).unwrap();
    assert!(buy.trade.is_some());
    assert_eq!(buy.category, my_money_types::Categorized::None);
    // The notice's shares held after it are the depot's: 700 and 500.
    assert_eq!(flagged(&app).await.depots, []);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_dividend_on_the_notice_and_the_payslip_is_booked_once_as_a_distribution() {
    let app = app(&with_salary()).await;
    documents(&app, &["dnb-vps-dividend", "dnb-dividend-payslip"]).await;

    assert_eq!(
        on_cash_account(&app).await,
        [on_cash(
            "2025-05-20",
            Some("Eksempel ASA"),
            1_400_00,
            Some(("dividend", 0, 1_400_00))
        )]
    );
    // Income, categorized as any booking: the owner's category stays
    // through the changes after.
    let dividend = rows(&app, "DNB Aksjesparekonto").await[0].clone();
    assert_eq!(dividend.category, my_money_types::Categorized::None);
    set_category(&app, dividend.id, "Dividende").await;
    documents(&app, &["dnb-vps-lot"]).await;
    let after = rows(&app, "DNB Aksjesparekonto").await;
    let still = after.iter().find(|row| row.amount == 1_400_00).unwrap();
    assert_eq!(still.id, dividend.id);
    assert_eq!(
        still.category,
        my_money_types::Categorized::One {
            name: "Dividende".into()
        }
    );
    // The next dividend is proposed the category the owner gave the first.
    let mut next = document_sample("dnb-vps-dividend");
    let (from, to) = (b"20.05.2025", b"20.11.2025");
    while let Some(at) = next.windows(from.len()).position(|window| window == from) {
        next[at..at + from.len()].copy_from_slice(to);
    }
    upload(&app, &[("2025-11-20 Melding om utbetaling.pdf", &next)]).await;
    let rows = rows(&app, "DNB Aksjesparekonto").await;
    let second = rows
        .iter()
        .find(|row| row.date == "2025-11-20")
        .expect("the second dividend");
    assert_eq!(
        (second.category.clone(), second.category_guess),
        (
            my_money_types::Categorized::One {
                name: "Dividende".into()
            },
            Some(my_money_types::Guess::Proposed)
        )
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn shares_bought_are_a_buy_paid_from_the_cash_account_with_the_charges_in_their_cost() {
    let app = ask_app().await;
    documents(
        &app,
        &["dnb-dividend-payslip", "dnb-vps-lot", "dnb-vps-buy"],
    )
    .await;

    assert_eq!(
        on_cash_account(&app).await.last(),
        Some(&on_cash(
            "2026-07-06",
            None,
            -4_079_00,
            Some(("buy", 100 * UNIT, 4_079_00))
        ))
    );
    assert_eq!(flagged(&app).await.depots, []);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_year_end_holding_is_checked_against_the_depot_and_its_price_kept() {
    let app = ask_app().await;
    // Without the lot, the depot holds 700 shares, not 1.200.
    documents(&app, &["dnb-vps-year-end"]).await;
    let units: Vec<(String, String, i64, i64)> = flagged(&app)
        .await
        .depots
        .iter()
        .filter_map(|mismatch| match &mismatch.what {
            Mismatched::Units {
                security,
                printed,
                held,
                ..
            } => Some((mismatch.day.clone(), security.clone(), *printed, *held)),
            Mismatched::Cash { .. } | Mismatched::Gain { .. } => None,
        })
        .collect();
    assert_eq!(
        units,
        [(
            "2025-12-31".into(),
            "Eksempel".into(),
            1_200 * UNIT,
            700 * UNIT
        )]
    );

    documents(&app, &["dnb-vps-lot"]).await;
    assert_eq!(flagged(&app).await.depots, []);
    let price = every_price(&app.ledger)
        .await
        .into_iter()
        .find(|price| price.name == "Eksempel" && price.day == "2025-12-31")
        .map(|price| (price.price.0, price.price.1, price.document))
        .unwrap();
    let statement = id_of(&app, &document_sample("dnb-vps-year-end")).await;
    assert_eq!(price, (5_500, 100, Some(statement)));
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn documents_of_the_history_are_not_booked() {
    let app = ask_app().await;
    // The lot of the sample, as of 2024, which the history holds.
    let mut pdf = document_sample("dnb-vps-lot");
    let (from, to) = (b"25.11.2025", b"25.11.2024");
    while let Some(at) = pdf.windows(from.len()).position(|window| window == from) {
        pdf[at..at + from.len()].copy_from_slice(to);
    }
    upload(&app, &[("2024-11-25 Endringsmelding.pdf", &pdf)]).await;
    assert_eq!(
        depot_booking::tests::booked(&app.ledger, Importer::Vps).await,
        []
    );
    let read: Vec<String> = sqlx::query_scalar("SELECT day FROM fund_fact WHERE kind = 'lot'")
        .fetch_all(app.ledger.pool())
        .await
        .unwrap();
    assert_eq!(read, ["2024-11-25"]);
    app.ledger.close().await.unwrap();
}
