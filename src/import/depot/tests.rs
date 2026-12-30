//! Minveo's statements imported with the depot's trades (US-82), as the
//! owner has them: KMyMoney kept only the money in and out of the Minveo
//! account, from the reference account.

use crate::history::{Account, History, Leg, Transaction};
use crate::import::depot_booking::{self, Importer};
use crate::price::tests::every_price;
use crate::test_app::*;
use my_money_types::{
    ArchivedDocument, FlaggedStatements, Overview, StatementImport, TradeLine, TransactionPage,
    TransactionRow, Unreconciled, account_depot_path, document_path, transactions_path,
};

const UNIT: i64 = 1_000_000;

fn eur(account: Account) -> Account {
    Account {
        currency: "EUR".into(),
        ..account
    }
}

/// The reference account, by the IBAN the February sample pays out to;
/// KMyMoney's Minveo account, the cash account; and the depot.
fn minveo_accounts() -> Vec<Account> {
    vec![
        Account {
            iban: Some("DE00123456780000000000".into()),
            ..eur(account("N26 Brauchskonto", "N26", None))
        },
        eur(account("Minveo Depot", "Minveo", Some("001234567006"))),
        Account {
            depot: true,
            ..eur(account(
                "Minveo Wertpapiere",
                "Minveo",
                Some("001234567006"),
            ))
        },
    ]
}

const REFERENCE: usize = 0;
const CASH: usize = 1;

fn transfer(date: &str, from: usize, to: usize, amount: i64) -> Transaction {
    let leg = |account, amount| Leg {
        account,
        amount,
        statement_text: None,
    };
    Transaction {
        date: date.into(),
        payee: None,
        legs: vec![leg(from, -amount), leg(to, amount)],
        splits: vec![],
        trades: vec![],
        opening: false,
    }
}

/// KMyMoney's transfers to and from the Minveo account: what it started
/// 2021 with, February's deposit and payout, and a deposit in June, which
/// no statement covers.
fn kmymoney() -> History {
    History {
        transactions: vec![
            transfer("2020-12-15", REFERENCE, CASH, 2_936_61),
            transfer("2021-02-04", REFERENCE, CASH, 250_00),
            transfer("2021-02-26", CASH, REFERENCE, 100_00),
            transfer("2021-06-08", REFERENCE, CASH, 500_00),
        ],
        ..history(minveo_accounts())
    }
}

async fn id_of_account(app: &App, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
        .bind(name)
        .fetch_one(app.ledger.pool())
        .await
        .unwrap()
}

/// The app over KMyMoney's history, the depot that of the Minveo account.
async fn minveo_app() -> App {
    let app = app(&kmymoney()).await;
    let cash = id_of_account(&app, "Minveo Depot").await;
    let depot = id_of_account(&app, "Minveo Wertpapiere").await;
    let linked = request(
        &app,
        "PUT",
        &account_depot_path(cash),
        Some(&serde_json::json!({"depot": depot})),
    )
    .await;
    assert_eq!(linked.status(), axum::http::StatusCode::NO_CONTENT);
    app
}

async fn rows(app: &App, name: &str) -> Vec<TransactionRow> {
    let page: TransactionPage =
        get_json(app, &transactions_path(id_of_account(app, name).await)).await;
    assert!(!page.more);
    page.rows
}

/// The rows of `name`, oldest first: their date, amount and balance.
async fn dated(app: &App, name: &str) -> Vec<(String, i64, i64)> {
    let mut rows: Vec<(String, i64, i64)> = rows(app, name)
        .await
        .into_iter()
        .map(|row| (row.date, row.amount, row.balance))
        .collect();
    rows.reverse();
    rows
}

/// The trades Minveo's import booked, oldest first: their kind,
/// security's ISIN (else its symbol), units and where they come from.
async fn trades(app: &App) -> Vec<(String, String, i64, String)> {
    depot_booking::tests::booked(&app.ledger, Importer::Minveo)
        .await
        .into_iter()
        .filter_map(|booked| {
            let trade = booked.trade?;
            let security = trade.isin.or(trade.symbol).unwrap();
            Some((trade.kind, security, trade.units, trade.units_from))
        })
        .collect()
}

fn trade(kind: &str, isin: &str, units: i64, from: &str) -> (String, String, i64, String) {
    (kind.into(), isin.into(), units, from.into())
}

async fn january_and_february(app: &App) {
    upload(
        app,
        &[
            (
                "Vermögensübersicht zum 31.01.2021.pdf",
                &sample("minveo-january"),
            ),
            ("Vermögensübersicht zum 28.02.2021.pdf", &sample("minveo")),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_statement_from_before_the_cutover_books_all_its_bookings_on_the_cash_account() {
    let app = minveo_app().await;
    january_and_february(&app).await;

    let rows = dated(&app, "Minveo Depot").await;
    // KMyMoney's start, January's and February's bookings in place of
    // KMyMoney's deposit and payout, and June's deposit, which no
    // statement covers.
    assert_eq!(rows.len(), 1 + 2 + 12 + 1, "{rows:#?}");
    assert_eq!(rows[0], ("2020-12-15".into(), 2_936_61, 2_936_61));
    assert_eq!(rows[2], ("2021-01-13".into(), -250_00, 1_686_61));
    assert_eq!(rows[14], ("2021-02-26".into(), -100_00, 1_577_06));
    assert_eq!(rows[15], ("2021-06-08".into(), 500_00, 2_077_06));
    let overview: Overview = get_json(&app, my_money_types::OVERVIEW_PATH).await;
    let cash = overview
        .accounts()
        .find(|account| account.name == "Minveo Depot")
        .expect("on the overview");
    assert_eq!(cash.balance, 2_077_06);
    // The depot is listed with the value of its securities (US-61).
    assert!(
        overview
            .accounts()
            .any(|account| account.name == "Minveo Wertpapiere" && account.securities)
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn kmymoneys_deposit_and_payout_are_matched_with_the_statements_bookings() {
    let app = minveo_app().await;
    january_and_february(&app).await;

    let reference = rows(&app, "N26 Brauchskonto").await;
    let other_side = |date: &str| {
        reference
            .iter()
            .find(|row| row.date == date)
            .and_then(|row| row.transfer.as_ref())
            .map(|other| (other.account_name.clone(), other.amount))
    };
    assert_eq!(
        other_side("2021-02-04"),
        Some(("Minveo Depot".into(), 250_00))
    );
    assert_eq!(
        other_side("2021-02-26"),
        Some(("Minveo Depot".into(), -100_00))
    );
    // As KMyMoney had them, where no statement covers the day.
    assert_eq!(
        other_side("2021-06-08"),
        Some(("Minveo Depot".into(), 500_00))
    );
    assert_eq!(
        other_side("2020-12-15"),
        Some(("Minveo Depot".into(), 2_936_61))
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn each_buy_and_sale_is_a_trade_of_its_security_with_units_from_the_change_or_the_tax_credit()
{
    let app = minveo_app().await;
    january_and_february(&app).await;

    assert_eq!(
        trades(&app).await,
        [
            trade("buy", "IE0000000003", 61 * UNIT, "change"),
            trade("buy", "LU0000000004", 2 * UNIT, "change"),
            trade("buy", "IE0000000001", 16 * UNIT, "change"),
            trade("buy", "DE000A0BBBB0", 2 * UNIT, "change"),
            trade("dividend", "IE0000000003", 0, "none"),
            trade("sell", "IE0000000003", -61 * UNIT, "tax_credit"),
        ]
    );
    // On the cash account's page, with the security and the units.
    let rows = rows(&app, "Minveo Depot").await;
    let of = |text: &str| {
        rows.iter()
            .find(|row| {
                row.statement_text
                    .as_deref()
                    .is_some_and(|t| t.starts_with(text))
            })
            .unwrap_or_else(|| panic!("no row {text}"))
    };
    let buy = of("BEISPIEL MSCI WORLD ETF");
    assert_eq!(
        buy.trade,
        Some(TradeLine {
            security: "BEISPIEL MSCI WORLD ETF".into(),
            units: Some(16 * UNIT),
            // From February's change: no notice is uploaded.
            worked_out: true,
        })
    );
    // A trade, no spending: no category, and nothing to review.
    assert!(!buy.may.category);
    assert_eq!(buy.splits, []);
    let distribution = rows
        .iter()
        .find(|row| row.facts.kind.as_deref() == Some("Dividende / Ausschüttung"))
        .unwrap();
    assert_eq!(
        distribution.trade,
        Some(TradeLine {
            security: "BEISPIEL ASIA ETF".into(),
            units: None,
            worked_out: false,
        })
    );
    // A distribution is income, categorized as any.
    assert!(distribution.may.category);
    // A booking of another kind is none.
    assert_eq!(of("Steueroptimierung").trade, None);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_securitys_name_and_currency_are_the_latest_statements_with_its_price_at_each_month_end()
{
    let app = minveo_app().await;
    january_and_february(&app).await;

    let securities: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT isin, name, currency, symbol FROM security WHERE isin IS NOT NULL ORDER BY isin",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    let security = |isin: &str, name: &str, currency: &str, wkn: &str| {
        (
            isin.to_string(),
            name.to_string(),
            currency.to_string(),
            Some(wkn.to_string()),
        )
    };
    assert_eq!(
        securities,
        [
            security("DE000A0BBBB0", "BEISPIEL GOLD ZERTIFIKAT", "EUR", "A0BBBB"),
            security("IE0000000001", "BEISPIEL MSCI WORLD ETF", "EUR", "A0AAAA"),
            security("IE0000000003", "BEISPIEL ASIA ETF", "EUR", "A0CCCC"),
            security("LU0000000004", "BEISPIEL CHINA FONDS", "USD", "A0DDDD"),
        ]
    );
    let prices: Vec<(String, String, String, i64, i64)> = every_price(&app.ledger)
        .await
        .into_iter()
        .filter(|price| price.isin.as_deref() == Some("LU0000000004"))
        .map(|price| {
            let (numerator, denominator) = price.price;
            (
                price.isin.unwrap(),
                price.day,
                price.currency,
                numerator,
                denominator,
            )
        })
        .collect();
    let price = |date: &str, numerator: i64| {
        (
            "LU0000000004".to_string(),
            date.to_string(),
            "USD".to_string(),
            numerator,
            10_000,
        )
    };
    assert_eq!(
        prices,
        [
            price("2021-01-31", 1_500_000),
            price("2021-02-28", 1_555_000)
        ]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_prices_of_the_statements_and_notices_are_kept_with_their_documents() {
    let app = minveo_app().await;
    let notice = document_sample("minveo-buy");
    upload(
        &app,
        &[(
            "Wertpapierabrechnung_Kauf_BEISPIEL_vom_10_02_2021.pdf",
            &notice,
        )],
    )
    .await;
    january_and_february(&app).await;

    let prices: Vec<(String, String, i64, i64, Option<i64>)> = every_price(&app.ledger)
        .await
        .into_iter()
        .filter(|price| price.isin.as_deref() == Some("IE0000000001"))
        .map(|price| {
            let (numerator, denominator) = price.price;
            (
                price.day,
                price.currency,
                numerator,
                denominator,
                price.document,
            )
        })
        .collect();
    let notice = id_of(&app, &notice).await;
    let february = id_of(&app, &sample("minveo")).await;
    assert_eq!(
        prices
            .iter()
            .map(|price| price.0.as_str())
            .collect::<Vec<_>>(),
        ["2021-02-10", "2021-02-28"]
    );
    assert_eq!(
        prices[0],
        (
            "2021-02-10".into(),
            "EUR".into(),
            312_400,
            10_000,
            Some(notice)
        )
    );
    assert_eq!(prices[1].4, Some(february));
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_trade_notice_and_the_closed_trades_give_the_units_of_their_trades() {
    let app = minveo_app().await;
    // The notice in a zip, as Minveo's documents of a year are downloaded.
    let zip = zip_of(&[(
        "Wertpapierabrechnung_Kauf_BEISPIEL_vom_10_02_2021.pdf",
        &document_sample("minveo-buy"),
    )]);
    // The report twice, as the owner keeps a copy of each.
    let report = document_sample("minveo-closed-trades-2021");
    let copy = copy_of(&report, "17:16:36", "17:16:37");
    upload(
        &app,
        &[
            ("2021 Dokumentenmappe.zip", &zip),
            ("Abgeschlossene_Geschaefte 2021.pdf", &report),
            ("Abgeschlossene_Geschaefte 2021_skatt.pdf", &copy),
        ],
    )
    .await;
    january_and_february(&app).await;

    let trades = trades(&app).await;
    assert_eq!(
        trades[2],
        trade("buy", "IE0000000001", 16 * UNIT, "printed")
    );
    assert_eq!(trades[5], trade("sell", "IE0000000003", -61 * UNIT, "lot"));
    app.ledger.close().await.unwrap();
}

/// `pdf` with `to` in place of `from`, as long, in its text.
fn copy_of(pdf: &[u8], from: &str, to: &str) -> Vec<u8> {
    let at = pdf
        .windows(from.len())
        .position(|window| window == from.as_bytes())
        .expect("in the text");
    let mut copy = pdf.to_vec();
    copy[at..at + to.len()].copy_from_slice(to.as_bytes());
    copy
}

/// The statement `name` as the archive opens it: what was imported of it.
async fn import_of(app: &App, name: &str) -> StatementImport {
    let opened: ArchivedDocument =
        get_json(app, &document_path(id_of(app, &sample(name)).await)).await;
    opened.import.expect("imported")
}

#[tokio::test]
async fn a_month_whose_trades_miss_the_change_in_units_is_flagged_and_adjusted_to_the_statement() {
    let app = minveo_app().await;
    // A unit more of the China fund at February's end, which no trade
    // bought.
    let february = changed(
        "minveo",
        "BEISPIEL CHINA FONDS 2,000",
        "BEISPIEL CHINA FONDS 3,000",
    );
    upload(
        &app,
        &[
            (
                "Vermögensübersicht zum 31.01.2021.pdf",
                &sample("minveo-january"),
            ),
            ("Vermögensübersicht zum 28.02.2021.pdf", &february),
        ],
    )
    .await;

    let flagged: FlaggedStatements = get_json(&app, my_money_types::FLAGGED_PATH).await;
    let unreconciled: Vec<&Vec<Unreconciled>> = flagged
        .statements
        .iter()
        .filter_map(|flagged| match &flagged.import {
            StatementImport::Imported { unreconciled, .. } if !unreconciled.is_empty() => {
                Some(unreconciled)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        unreconciled,
        [&vec![Unreconciled {
            security: "BEISPIEL CHINA FONDS".into(),
            isin: "LU0000000004".into(),
            difference: UNIT,
            unknown: 0,
        }]]
    );
    // The depot holds what the statement says.
    let held: i64 = sqlx::query_scalar(
        "SELECT sum(units) FROM trade JOIN security ON security.id = trade.security_id \
         WHERE security.isin = 'LU0000000004'",
    )
    .fetch_one(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(held, 3 * UNIT);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_missing_statement_is_made_up_by_one_leg_and_listed_until_it_is_uploaded() {
    let app = minveo_app().await;
    upload(
        &app,
        &[
            (
                "Vermögensübersicht zum 31.01.2021.pdf",
                &sample("minveo-january"),
            ),
            (
                "Vermögensübersicht zum 31.03.2021.pdf",
                &sample("minveo-march"),
            ),
        ],
    )
    .await;

    // February's missing: KMyMoney's deposit and payout stay, and one leg
    // on its last day makes up the rest, so March opens as printed.
    let rows = dated(&app, "Minveo Depot").await;
    let february: Vec<&(String, i64, i64)> = rows
        .iter()
        .filter(|(date, ..)| date.starts_with("2021-02"))
        .collect();
    assert_eq!(
        february,
        [
            &("2021-02-04".to_string(), 250_00, 1_936_61),
            &("2021-02-26".to_string(), -100_00, 1_836_61),
            &("2021-02-28".to_string(), -259_55, 1_577_06),
        ]
    );
    let march = import_of(&app, "minveo-march").await;
    assert!(march.flagged(), "{march:?}");
    // The depot holds March's units, though the month's buy has none.
    let held: Vec<(String, i64)> = sqlx::query_as(
        "SELECT security.isin, sum(units) FROM trade \
         JOIN security ON security.id = trade.security_id \
         GROUP BY security.isin HAVING sum(units) <> 0 ORDER BY security.isin",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(
        held,
        [
            ("DE000A0BBBB0".to_string(), 2 * UNIT),
            ("IE0000000001".to_string(), 22 * UNIT),
            ("LU0000000004".to_string(), 2 * UNIT),
        ]
    );

    // Once it is there, it takes the leg's place, and March adds up.
    upload(
        &app,
        &[("Vermögensübersicht zum 28.02.2021.pdf", &sample("minveo"))],
    )
    .await;
    let rows = dated(&app, "Minveo Depot").await;
    assert!(
        rows.iter()
            .all(|(date, amount, _)| !(date == "2021-02-28" && *amount == -259_55))
    );
    assert_eq!(rows.last().map(|row| row.2), Some(1_377_06 + 500_00));
    assert!(!import_of(&app, "minveo-march").await.flagged());
    assert_eq!(
        trades(&app).await.last(),
        Some(&trade("buy", "IE0000000001", 6 * UNIT, "change"))
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_trades_of_a_statement_taken_out_go_and_leave_no_empty_transaction() {
    let app = minveo_app().await;
    january_and_february(&app).await;
    // February's bookings taken out, as when it is forgotten: a trade's
    // transaction is kept for its trade, the others go.
    let february: i64 =
        sqlx::query_scalar("SELECT id FROM document WHERE period_end = '2021-02-28'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
    for statement in [
        "DELETE FROM leg WHERE document_id = ?",
        "DELETE FROM statement_import WHERE document_id = ?",
    ] {
        sqlx::query(statement)
            .bind(february)
            .execute(app.ledger.pool())
            .await
            .unwrap();
    }
    sqlx::query(
        "DELETE FROM txn WHERE NOT EXISTS (SELECT 1 FROM leg WHERE leg.txn_id = txn.id) \
           AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id) \
           AND NOT EXISTS (SELECT 1 FROM split WHERE split.txn_id = txn.id)",
    )
    .execute(app.ledger.pool())
    .await
    .unwrap();
    crate::import::depot_import::catch_up(&app.ledger)
        .await
        .unwrap();

    let empty: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM txn WHERE NOT EXISTS (SELECT 1 FROM leg WHERE leg.txn_id = txn.id) \
           AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id)",
    )
    .fetch_one(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(empty, 0);
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM trade JOIN txn ON txn.id = trade.txn_id \
         WHERE txn.date LIKE '2021-02-%' AND trade.units_from <> 'adjustment'",
    )
    .fetch_one(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(left, 0, "February's trades went with its bookings");
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_deposit_two_of_kmymoneys_legs_fit_is_proposed_and_the_owner_confirms_one() {
    // KMyMoney has February's deposit twice, as the owner's two of 500,00
    // on 07.09.2020.
    let mut history = kmymoney();
    history
        .transactions
        .push(transfer("2021-02-04", REFERENCE, CASH, 250_00));
    let app = app(&history).await;
    january_and_february(&app).await;

    let proposed: my_money_types::ProposedTransfers =
        get_json(&app, my_money_types::PROPOSED_TRANSFERS_PATH).await;
    let deposit = proposed
        .transfers
        .iter()
        .find(|proposed| proposed.leg.account_name == "Minveo Depot")
        .unwrap_or_else(|| panic!("the deposit is proposed: {proposed:?}"));
    assert_eq!(deposit.candidates.len(), 2);
    let confirmed = request(
        &app,
        "POST",
        &my_money_types::transfer_path(deposit.leg.id),
        Some(&serde_json::json!({ "other": deposit.candidates[0].id })),
    )
    .await;
    assert_eq!(confirmed.status(), axum::http::StatusCode::NO_CONTENT);

    let into = rows(&app, "Minveo Depot")
        .await
        .into_iter()
        .find(|row| row.amount == 250_00)
        .unwrap();
    assert_eq!(
        into.transfer.map(|other| other.row_id),
        Some(deposit.candidates[0].id)
    );
    app.ledger.close().await.unwrap();
}
