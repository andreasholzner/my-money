//! What a depot import books, kept through the depot booking module's
//! interface: a depot booking stays while it is wanted unchanged, with
//! what the owner set on it, and goes once it is not; an import's depot
//! bookings are its own.
#![allow(clippy::inconsistent_digit_grouping)] // amounts as units and hundredths, units in millionths

use super::*;
use crate::history::{Account, Category, History, Leg, Security, Transaction};
use crate::ledger::Ledger;
use crate::test_app::{self, App};
use my_money_types::Money;

const UNIT: i64 = 1_000_000;

/// A depot booking as the tests read it back: by its day, its payee's name, the
/// legs of its transaction, by their account's name, and its trade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Booked {
    pub day: String,
    pub payee: Option<String>,
    pub legs: Vec<(String, i64)>,
    pub trade: Option<BookedTrade>,
    /// Added to a transaction a statement booked, not made.
    pub added: bool,
}

/// A depot booking's trade, by its depot's and its security's names, with the
/// security's ISIN and symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookedTrade {
    pub depot: String,
    pub security: String,
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub kind: String,
    pub units: i64,
    pub amount: i64,
    pub currency: String,
    pub units_from: String,
}

/// What `importer` has booked, by day, then in the order it booked them.
pub(crate) async fn booked(ledger: &Ledger, importer: Importer) -> Vec<Booked> {
    type Row = (
        String,
        Option<String>,
        i64,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<i64>,
        Option<String>,
        Option<String>,
    );
    // A made depot booking's trade is the one on its transaction.
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT txn.date, payee.name, txn.id, depot_booking.trade_id, \
                depot.name, security.name, security.isin, security.symbol, \
                trade.kind, trade.units, trade.amount, trade.currency, trade.units_from \
         FROM depot_booking JOIN txn ON txn.id = depot_booking.txn_id \
         LEFT JOIN payee ON payee.id = txn.payee_id \
         LEFT JOIN trade ON trade.id = coalesce(depot_booking.trade_id, \
             (SELECT id FROM trade WHERE trade.txn_id = txn.id)) \
         LEFT JOIN account AS depot ON depot.id = trade.depot_id \
         LEFT JOIN security ON security.id = trade.security_id \
         WHERE depot_booking.importer = ? \
         ORDER BY txn.date, depot_booking.rowid",
    )
    .bind(importer.code())
    .fetch_all(ledger.pool())
    .await
    .unwrap();
    let mut booked = Vec::new();
    for (
        day,
        payee,
        txn,
        added,
        depot,
        security,
        isin,
        symbol,
        kind,
        units,
        amount,
        currency,
        units_from,
    ) in rows
    {
        let legs: Vec<(String, i64)> = sqlx::query_as(
            "SELECT account.name, leg.amount FROM leg JOIN account ON account.id = leg.account_id \
             WHERE leg.txn_id = ? ORDER BY leg.id",
        )
        .bind(txn)
        .fetch_all(ledger.pool())
        .await
        .unwrap();
        booked.push(Booked {
            day,
            payee,
            legs,
            trade: kind.map(|kind| BookedTrade {
                depot: depot.unwrap(),
                security: security.unwrap(),
                isin,
                symbol,
                kind,
                units: units.unwrap(),
                amount: amount.unwrap(),
                currency: currency.unwrap(),
                units_from: units_from.unwrap(),
            }),
            added: added.is_some(),
        });
    }
    booked
}

const GIRO: usize = 0;

/// A giro account and a depot, a fund, a category, and a transaction on
/// the giro as a statement would book it: a debit of 100 on 2025-03-03.
fn history() -> History {
    let account = |name: &str, depot: bool| Account {
        depot,
        currency: "EUR".into(),
        ..test_app::account(name, "Beispielbank", None)
    };
    History {
        accounts: vec![account("Giro", false), account("Depot", true)],
        categories: vec![Category {
            name_de: "Dividende".into(),
            name_no: "Utbytte".into(),
            parent: None,
        }],
        securities: vec![Security {
            name: "Beispielfonds".into(),
            symbol: None,
            currency: "EUR".into(),
        }],
        transactions: vec![Transaction {
            date: "2025-03-03".into(),
            payee: None,
            legs: vec![Leg {
                account: GIRO,
                amount: -100_00,
                statement_text: None,
            }],
            splits: vec![],
            trades: vec![],
            opening: false,
        }],
        ..History::default()
    }
}

/// The ledger's ids the depot bookings need.
struct Ids {
    giro: i64,
    depot: i64,
    fund: i64,
    /// The giro's transaction.
    debit: i64,
}

async fn ids(app: &App) -> Ids {
    let account = async |name: &str| -> i64 {
        sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
            .bind(name)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap()
    };
    Ids {
        giro: account("Giro").await,
        depot: account("Depot").await,
        fund: sqlx::query_scalar("SELECT id FROM security")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap(),
        debit: sqlx::query_scalar("SELECT id FROM txn")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap(),
    }
}

fn trade(ids: &Ids, kind: &'static str, units: i64, amount: i64) -> Trade {
    Trade {
        depot: ids.depot,
        security: ids.fund,
        kind,
        units,
        money: Money {
            amount,
            currency: "EUR".into(),
        },
        units_from: UnitsFrom::Printed,
    }
}

/// A dividend of `amount` paid onto the giro on 2025-05-02.
fn dividend(ids: &Ids, amount: i64) -> DepotBooking {
    DepotBooking::Made(Made {
        day: "2025-05-02".into(),
        payee: Some("Beispielfonds".into()),
        leg: Some((ids.giro, amount)),
        trade: Some(Trade {
            units_from: UnitsFrom::None,
            ..trade(ids, "dividend", 0, amount)
        }),
    })
}

/// A buy of `units` for 100, added to the giro's debit.
fn paid_buy(ids: &Ids, units: i64) -> DepotBooking {
    DepotBooking::Added(Added {
        txn: ids.debit,
        trade: trade(ids, "buy", units, 100_00),
    })
}

async fn keep_as(app: &App, importer: Importer, wanted: &[DepotBooking]) {
    let mut tx = app.ledger.pool().begin().await.unwrap();
    keep(&mut tx, importer, wanted).await.unwrap();
    tx.commit().await.unwrap();
}

fn dividend_booked(amount: i64) -> Booked {
    Booked {
        day: "2025-05-02".into(),
        payee: Some("Beispielfonds".into()),
        legs: vec![("Giro".into(), amount)],
        trade: Some(BookedTrade {
            depot: "Depot".into(),
            security: "Beispielfonds".into(),
            isin: None,
            symbol: None,
            kind: "dividend".into(),
            units: 0,
            amount,
            currency: "EUR".into(),
            units_from: "none".into(),
        }),
        added: false,
    }
}

fn buy_booked(units: i64) -> Booked {
    Booked {
        day: "2025-03-03".into(),
        payee: None,
        legs: vec![("Giro".into(), -100_00)],
        trade: Some(BookedTrade {
            depot: "Depot".into(),
            security: "Beispielfonds".into(),
            isin: None,
            symbol: None,
            kind: "buy".into(),
            units,
            amount: 100_00,
            currency: "EUR".into(),
            units_from: "printed".into(),
        }),
        added: true,
    }
}

/// The category of the transaction of the giro's leg of `amount`.
async fn category_of(app: &App, amount: i64) -> Option<String> {
    sqlx::query_scalar(
        "SELECT category.name_de FROM leg JOIN split ON split.txn_id = leg.txn_id \
         JOIN category ON category.id = split.category_id WHERE leg.amount = ?",
    )
    .bind(amount)
    .fetch_optional(app.ledger.pool())
    .await
    .unwrap()
}

/// The owner gives the transaction of the giro's leg of `amount` the
/// category "Dividende" (US-41), as the request does, though not as a
/// change of the ledger: that would run the imports, which book what the
/// tests book under their name anew.
async fn owner_categorizes(app: &App, amount: i64) {
    let mut tx = app.ledger.pool().begin().await.unwrap();
    let leg: i64 = sqlx::query_scalar("SELECT id FROM leg WHERE amount = ?")
        .bind(amount)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let category: i64 = sqlx::query_scalar("SELECT id FROM category WHERE name_de = 'Dividende'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    crate::split::owner_sets(&mut tx, leg, category)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn a_depot_booking_wanted_unchanged_stays_with_what_the_owner_set_on_it() {
    let app = test_app::app(&history()).await;
    let ids = ids(&app).await;
    keep_as(&app, Importer::Ing, &[dividend(&ids, 12_34)]).await;
    owner_categorizes(&app, 12_34).await;

    keep_as(&app, Importer::Ing, &[dividend(&ids, 12_34)]).await;

    assert_eq!(
        booked(&app.ledger, Importer::Ing).await,
        [dividend_booked(12_34)]
    );
    assert_eq!(category_of(&app, 12_34).await.as_deref(), Some("Dividende"));
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_depot_booking_changed_in_anything_it_books_is_booked_anew() {
    let app = test_app::app(&history()).await;
    let ids = ids(&app).await;
    keep_as(&app, Importer::Ing, &[dividend(&ids, 12_34)]).await;
    owner_categorizes(&app, 12_34).await;

    keep_as(&app, Importer::Ing, &[dividend(&ids, 12_35)]).await;

    assert_eq!(
        booked(&app.ledger, Importer::Ing).await,
        [dividend_booked(12_35)]
    );
    assert_eq!(category_of(&app, 12_35).await, None);
    assert_eq!(category_of(&app, 12_34).await, None);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn a_made_depot_booking_no_longer_wanted_goes_with_its_transaction() {
    let app = test_app::app(&history()).await;
    let ids = ids(&app).await;
    keep_as(&app, Importer::Ing, &[dividend(&ids, 12_34)]).await;

    keep_as(&app, Importer::Ing, &[]).await;

    assert_eq!(booked(&app.ledger, Importer::Ing).await, []);
    let transactions: i64 = sqlx::query_scalar("SELECT count(*) FROM txn")
        .fetch_one(app.ledger.pool())
        .await
        .unwrap();
    assert_eq!(transactions, 1, "the giro's debit alone");
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn an_added_trade_no_longer_wanted_goes_leaving_the_statements_transaction() {
    let app = test_app::app(&history()).await;
    let ids = ids(&app).await;
    keep_as(&app, Importer::DnbFunds, &[paid_buy(&ids, 3 * UNIT)]).await;
    assert_eq!(
        booked(&app.ledger, Importer::DnbFunds).await,
        [buy_booked(3 * UNIT)]
    );

    keep_as(&app, Importer::DnbFunds, &[]).await;

    assert_eq!(booked(&app.ledger, Importer::DnbFunds).await, []);
    let left: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT txn.id, leg.amount FROM txn JOIN leg ON leg.txn_id = txn.id \
         WHERE NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id)",
    )
    .fetch_all(app.ledger.pool())
    .await
    .unwrap();
    assert_eq!(left, [(ids.debit, -100_00)]);
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn two_equal_depot_bookings_stay_two() {
    let app = test_app::app(&history()).await;
    let ids = ids(&app).await;
    let twice = [dividend(&ids, 12_34), dividend(&ids, 12_34)];
    keep_as(&app, Importer::Ing, &twice).await;
    keep_as(&app, Importer::Ing, &twice).await;

    assert_eq!(
        booked(&app.ledger, Importer::Ing).await,
        [dividend_booked(12_34), dividend_booked(12_34)]
    );

    keep_as(&app, Importer::Ing, &twice[..1]).await;

    assert_eq!(
        booked(&app.ledger, Importer::Ing).await,
        [dividend_booked(12_34)]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn an_imports_keep_leaves_anothers_depot_bookings_alone() {
    let app = test_app::app(&history()).await;
    let ids = ids(&app).await;
    keep_as(&app, Importer::Ing, &[dividend(&ids, 12_34)]).await;
    keep_as(&app, Importer::DnbFunds, &[paid_buy(&ids, 3 * UNIT)]).await;

    keep_as(&app, Importer::Union, &[]).await;
    keep_as(&app, Importer::Minveo, &[]).await;

    assert_eq!(
        booked(&app.ledger, Importer::Ing).await,
        [dividend_booked(12_34)]
    );
    assert_eq!(
        booked(&app.ledger, Importer::DnbFunds).await,
        [buy_booked(3 * UNIT)]
    );
    app.ledger.close().await.unwrap();
}

#[tokio::test]
async fn the_trades_an_import_booked_are_listed_made_and_added_alike() {
    let app = test_app::app(&history()).await;
    let ids = ids(&app).await;
    keep_as(&app, Importer::Ing, &[dividend(&ids, 12_34)]).await;
    keep_as(&app, Importer::DnbFunds, &[paid_buy(&ids, 3 * UNIT)]).await;

    let mut tx = app.ledger.pool().begin().await.unwrap();
    let listed = trades(&mut tx, Importer::DnbFunds).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].day.as_str(), listed[0].units),
        ("2025-03-03", 3 * UNIT)
    );
    app.ledger.close().await.unwrap();
}
