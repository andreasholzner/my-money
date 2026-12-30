//! The prices of the securities through the price module's interface:
//! which one counts, and what each need fetches, from a fake Yahoo
//! Finance on the ledger's fixed day.
#![allow(clippy::inconsistent_digit_grouping)] // amounts as units and hundredths, units in millionths
use std::sync::{Arc, Mutex};

use my_money_types::{NoPrice, NoPriceReason, PriceProblem, PriceSource};
use time::Date;

use super::*;
use crate::history::{Account, History, Leg, Security, Trade, TradeKind, Transaction};
use crate::test_app::{self, App};
use time::macros::date;

const UNIT: i64 = 1_000_000;

/// Yahoo Finance as the tests need it: the securities it knows, the
/// prices it gives, what it was asked, and whether it can be reached.
#[derive(Default)]
pub(crate) struct Yahoo {
    symbols: Mutex<Vec<(&'static str, &'static str)>>,
    prices: Mutex<Vec<(&'static str, Date, i64)>>,
    asked: Mutex<Vec<String>>,
    offline: Mutex<bool>,
}

impl Yahoo {
    pub(crate) fn list(&self, isin: &'static str, symbol: &'static str) {
        self.symbols.lock().unwrap().push((isin, symbol));
    }
    /// A price of `symbol` on `day` in hundredths of a euro.
    pub(crate) fn price(&self, symbol: &'static str, day: Date, cents: i64) {
        self.prices.lock().unwrap().push((symbol, day, cents));
    }
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
    fn reachable(&self, reachable: bool) {
        *self.offline.lock().unwrap() = !reachable;
    }
}

impl Source for Arc<Yahoo> {
    fn find(&self, isin: &str) -> anyhow::Result<Option<String>> {
        self.asked.lock().unwrap().push(format!("find {isin}"));
        if *self.offline.lock().unwrap() {
            anyhow::bail!("no connection");
        }
        let symbols = self.symbols.lock().unwrap();
        Ok(symbols
            .iter()
            .find(|(listed, _)| *listed == isin)
            .map(|(_, symbol)| symbol.to_string()))
    }
    fn fetch(&self, symbol: &str, from: Date, through: Date) -> anyhow::Result<Option<Vec<Close>>> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("fetch {symbol} {from} {through}"));
        if *self.offline.lock().unwrap() {
            anyhow::bail!("no connection");
        }
        if !self
            .symbols
            .lock()
            .unwrap()
            .iter()
            .any(|(_, s)| *s == symbol)
            || symbol == "DELISTED.F"
        {
            return Ok(None);
        }
        Ok(Some(
            self.prices
                .lock()
                .unwrap()
                .iter()
                .filter(|(priced, day, _)| *priced == symbol && (from..=through).contains(day))
                .map(|(_, day, cents)| Close {
                    day: *day,
                    currency: "EUR".into(),
                    price: (*cents, 100),
                })
                .collect(),
        ))
    }
}

fn trade(date: &str, security: usize, kind: TradeKind, units: i64) -> Transaction {
    Transaction {
        date: date.into(),
        payee: None,
        legs: vec![Leg {
            account: 0,
            amount: -units / 10_000,
            statement_text: None,
        }],
        splits: vec![],
        trades: vec![Trade {
            depot: 1,
            security,
            kind,
            units,
            amount: units / 10_000,
            currency: "EUR".into(),
        }],
        opening: false,
    }
}

fn account(name: &str, depot: bool) -> Account {
    Account {
        name: name.into(),
        currency: "EUR".into(),
        bank: Some("ING".into()),
        closed: false,
        depot,
        loan: false,
        number: None,
        iban: None,
    }
}

// The positions in the history's list of securities.
const SOLD: usize = 0;
const HELD: usize = 1;

/// A history of a fund bought and sold, and one bought and held.
fn history() -> History {
    let security = |name: &str| Security {
        name: name.into(),
        symbol: None,
        currency: "EUR".into(),
    };
    History {
        accounts: vec![account("Diba Giro", false), account("DiBa Depot", true)],
        categories: vec![],
        securities: vec![security("Fonds A"), security("Fonds B")],
        prices: vec![],
        transactions: vec![
            trade("2025-01-06", SOLD, TradeKind::Buy, 10 * UNIT),
            trade("2025-01-08", SOLD, TradeKind::Sell, -10 * UNIT),
            trade("2025-02-03", HELD, TradeKind::Buy, 5 * UNIT),
        ],
    }
}

/// The app over a ledger holding `history()`, fetching its prices from
/// a fake Yahoo Finance, and the ids of its two securities, each with
/// an ISIN.
async fn app() -> (App, Arc<Yahoo>, [i64; 2]) {
    let yahoo = Arc::new(Yahoo::default());
    let app = test_app::app_with_prices(&history(), OnlinePrices::new(yahoo.clone())).await;
    let mut ids = [0; 2];
    for (id, (name, isin)) in ids
        .iter_mut()
        .zip([("Fonds A", "DE0000000011"), ("Fonds B", "DE0000000029")])
    {
        *id = sqlx::query_scalar("UPDATE security SET isin = ? WHERE name = ? RETURNING id")
            .bind(isin)
            .bind(name)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
    }
    (app, yahoo, ids)
}

/// Each price as (day, cents, origin).
fn days(prices: &Prices) -> Vec<(&str, i64, PriceSource)> {
    prices
        .all()
        .iter()
        .map(|price| {
            assert_eq!(price.currency, "EUR");
            assert_eq!(price.price.1, 100);
            (price.day.as_str(), price.price.0, price.source)
        })
        .collect()
}

/// Keeps `prices` of the history of `security`: each (day, currency,
/// hundredths).
async fn history_prices(app: &App, security: i64, prices: &[(&str, &str, i64)]) {
    let mut tx = app.ledger.pool().begin().await.unwrap();
    for &(day, currency, cents) in prices {
        keep_history(&mut tx, security, day, currency, (cents, 100))
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
}

/// A price of `security` in hundredths, as `document` prints it.
fn printed(security: i64, day: &str, currency: &str, cents: i64, document: i64) -> Printed {
    Printed {
        security,
        day: day.into(),
        currency: currency.into(),
        price: (cents, 100),
        document,
    }
}

/// Every price kept of `security` as (day, hundredths, source).
async fn kept(app: &App, security: i64) -> Vec<(String, i64, PriceSource)> {
    super::of(&app.ledger, &[security], Need::Kept)
        .await
        .unwrap()[&security]
        .all()
        .iter()
        .map(|price| {
            (
                price.day.clone(),
                price.price.0 * 100 / price.price.1,
                price.source,
            )
        })
        .collect()
}

/// Two bank documents, filed in order.
async fn two_documents(app: &App) -> (i64, i64) {
    let (first, second) = (
        test_app::another_bank_document(1),
        test_app::another_bank_document(2),
    );
    test_app::upload(app, &[("first.pdf", &first)]).await;
    test_app::upload(app, &[("second.pdf", &second)]).await;
    let (first, second) = (
        test_app::id_of(app, &first).await,
        test_app::id_of(app, &second).await,
    );
    assert!(first < second);
    (first, second)
}

#[tokio::test]
async fn a_sold_securitys_days_from_its_first_buy_through_its_sale_are_fetched_once() {
    let (app, yahoo, [sold, _]) = app().await;
    let ledger = &app.ledger;
    yahoo.list("DE0000000011", "0P0000A.F");
    yahoo.price("0P0000A.F", date!(2025 - 01 - 03), 99_00);
    yahoo.price("0P0000A.F", date!(2025 - 01 - 06), 100_00);
    yahoo.price("0P0000A.F", date!(2025 - 01 - 07), 101_00);
    yahoo.price("0P0000A.F", date!(2025 - 01 - 08), 102_00);
    yahoo.price("0P0000A.F", date!(2025 - 01 - 09), 103_00);

    let prices = super::of(ledger, &[sold], Need::History).await.unwrap();

    assert_eq!(
        days(&prices[&sold]),
        [
            ("2025-01-06", 100_00, PriceSource::Fetched),
            ("2025-01-07", 101_00, PriceSource::Fetched),
            ("2025-01-08", 102_00, PriceSource::Fetched),
        ]
    );
    assert_eq!(
        yahoo.asked(),
        ["find DE0000000011", "fetch 0P0000A.F 2025-01-06 2025-01-08"]
    );
    let again = super::of(ledger, &[sold], Need::History).await.unwrap();
    assert_eq!(again, prices);
    assert_eq!(
        yahoo.asked().len(),
        2,
        "the days kept are not fetched again"
    );
    let symbol: Option<String> =
        sqlx::query_scalar("SELECT yahoo_symbol FROM security WHERE id = ?")
            .bind(sold)
            .fetch_one(ledger.pool())
            .await
            .unwrap();
    assert_eq!(symbol.as_deref(), Some("0P0000A.F"));
    assert_eq!(not_fetched(ledger).await.unwrap(), []);
}

#[tokio::test]
async fn a_held_securitys_days_are_fetched_through_today_and_its_last_week_again_as_prices_come_late()
 {
    let (app, yahoo, [_, held]) = app().await;
    let today = app.ledger.today();
    let yesterday = today.previous_day().unwrap();
    yahoo.list("DE0000000029", "0P0000B.F");
    yahoo.price("0P0000B.F", date!(2025 - 02 - 03), 50_00);
    yahoo.price("0P0000B.F", yesterday, 60_00);

    let prices = super::of(&app.ledger, &[held], Need::History)
        .await
        .unwrap();
    assert_eq!(
        days(&prices[&held]),
        [
            ("2025-02-03", 50_00, PriceSource::Fetched),
            (yesterday.to_string().as_str(), 60_00, PriceSource::Fetched),
        ]
    );
    yahoo.price("0P0000B.F", today, 61_00);
    let week_ago = today - time::Duration::days(7);
    yahoo.price("0P0000B.F", week_ago, 55_00);
    let prices = super::of(&app.ledger, &[held], Need::History)
        .await
        .unwrap();

    assert_eq!(prices[&held].all().last().unwrap().price, (61_00, 100));
    assert!(
        prices[&held]
            .all()
            .iter()
            .any(|price| price.price == (55_00, 100))
    );
    assert_eq!(
        yahoo.asked()[1..],
        [
            format!("fetch 0P0000B.F 2025-02-03 {today}"),
            format!("fetch 0P0000B.F {week_ago} {today}"),
        ]
    );
}

#[tokio::test]
async fn a_price_of_the_history_or_a_document_wins_over_one_fetched_for_the_same_day() {
    let (app, yahoo, [sold, _]) = app().await;
    yahoo.list("DE0000000011", "0P0000A.F");
    for (day, cents) in [
        (date!(2025 - 01 - 06), 100_00),
        (date!(2025 - 01 - 07), 101_00),
        (date!(2025 - 01 - 08), 102_00),
    ] {
        yahoo.price("0P0000A.F", day, cents);
    }
    let document = test_app::another_bank_document(1);
    test_app::upload(&app, &[("document.pdf", &document)]).await;
    let document = test_app::id_of(&app, &document).await;
    history_prices(&app, sold, &[("2025-01-06", "EUR", 99_50)]).await;
    replace_printed(
        &app.ledger,
        &[printed(sold, "2025-01-08", "EUR", 101_50, document)],
    )
    .await
    .unwrap();

    let prices = super::of(&app.ledger, &[sold], Need::History)
        .await
        .unwrap();

    assert_eq!(
        days(&prices[&sold]),
        [
            ("2025-01-06", 99_50, PriceSource::History),
            ("2025-01-07", 101_00, PriceSource::Fetched),
            ("2025-01-08", 101_50, PriceSource::Document { id: document }),
        ]
    );
}

#[tokio::test]
async fn a_price_entered_by_hand_counts_only_on_a_day_no_other_source_has_one() {
    let (app, yahoo, [sold, _]) = app().await;
    yahoo.list("DE0000000011", "0P0000A.F");
    yahoo.price("0P0000A.F", date!(2025 - 01 - 07), 101_00);
    let document = test_app::another_bank_document(1);
    test_app::upload(&app, &[("document.pdf", &document)]).await;
    let document = test_app::id_of(&app, &document).await;
    history_prices(&app, sold, &[("2025-01-06", "USD", 99_50)]).await;
    replace_printed(
        &app.ledger,
        &[printed(sold, "2025-01-08", "EUR", 101_50, document)],
    )
    .await
    .unwrap();
    for (day, price) in [
        ("2025-01-06", (1, 1)),
        ("2025-01-07", (2, 1)),
        ("2025-01-08", (3, 1)),
        ("2025-01-09", (102_50, 100)),
    ] {
        assert_eq!(enter(&app.ledger, sold, day, price).await.unwrap(), Ok(()));
    }

    let prices = super::of(&app.ledger, &[sold], Need::History)
        .await
        .unwrap();

    let days: Vec<(&str, &str, (i64, i64), PriceSource)> = prices[&sold]
        .all()
        .iter()
        .map(|price| {
            (
                price.day.as_str(),
                price.currency.as_str(),
                price.price,
                price.source,
            )
        })
        .collect();
    assert_eq!(
        days,
        [
            // The history's, in another currency, still wins.
            ("2025-01-06", "USD", (99_50, 100), PriceSource::History),
            ("2025-01-07", "EUR", (101_00, 100), PriceSource::Fetched),
            (
                "2025-01-08",
                "EUR",
                (101_50, 100),
                PriceSource::Document { id: document }
            ),
            // In the security's currency.
            ("2025-01-09", "EUR", (102_50, 100), PriceSource::Entered),
        ]
    );
}

#[tokio::test]
async fn a_security_not_found_or_without_an_isin_is_listed_with_why() {
    let (app, yahoo, [sold, held]) = app().await;
    sqlx::query("UPDATE security SET isin = NULL WHERE id = ?")
        .bind(held)
        .execute(app.ledger.pool())
        .await
        .unwrap();

    let prices = super::of(&app.ledger, &[sold, held], Need::History)
        .await
        .unwrap();

    assert_eq!(prices[&sold].all(), []);
    assert_eq!(prices[&held].all(), []);
    assert_eq!(yahoo.asked(), ["find DE0000000011"]);
    assert_eq!(
        not_fetched(&app.ledger).await.unwrap(),
        [
            NoPrice {
                security: "Fonds A".into(),
                reason: NoPriceReason::NotFound,
            },
            NoPrice {
                security: "Fonds B".into(),
                reason: NoPriceReason::NoIsin,
            },
        ]
    );
}

#[tokio::test]
async fn a_symbol_without_prices_is_not_found_and_the_next_security_is_still_fetched() {
    let (app, yahoo, [sold, held]) = app().await;
    yahoo.list("DE0000000011", "DELISTED.F");
    yahoo.list("DE0000000029", "0P0000B.F");
    yahoo.price("0P0000B.F", date!(2025 - 02 - 03), 50_00);

    let prices = super::of(&app.ledger, &[sold, held], Need::History)
        .await
        .unwrap();

    assert_eq!(
        days(&prices[&held]),
        [("2025-02-03", 50_00, PriceSource::Fetched)]
    );
    assert_eq!(
        not_fetched(&app.ledger).await.unwrap(),
        [NoPrice {
            security: "Fonds A".into(),
            reason: NoPriceReason::NotFound,
        }]
    );
}

#[tokio::test]
async fn a_failing_fetch_is_listed_the_view_gets_the_prices_kept_and_the_next_look_tries_again() {
    let (app, yahoo, [sold, held]) = app().await;
    yahoo.list("DE0000000011", "0P0000A.F");
    yahoo.list("DE0000000029", "0P0000B.F");
    yahoo.price("0P0000A.F", date!(2025 - 01 - 07), 101_00);
    yahoo.price("0P0000B.F", date!(2025 - 02 - 03), 50_00);
    history_prices(&app, sold, &[("2025-01-06", "EUR", 99_50)]).await;
    yahoo.reachable(false);

    let offline = super::of(&app.ledger, &[sold, held], Need::History)
        .await
        .unwrap();

    assert_eq!(
        days(&offline[&sold]),
        [("2025-01-06", 99_50, PriceSource::History)]
    );
    assert_eq!(
        yahoo.asked(),
        ["find DE0000000011"],
        "asked once, then no more"
    );
    let failed = |security: &str| NoPrice {
        security: security.into(),
        reason: NoPriceReason::Failed,
    };
    assert_eq!(
        not_fetched(&app.ledger).await.unwrap(),
        [failed("Fonds A"), failed("Fonds B")]
    );

    yahoo.reachable(true);
    let online = super::of(&app.ledger, &[sold, held], Need::History)
        .await
        .unwrap();

    assert_eq!(
        days(&online[&sold]),
        [
            ("2025-01-06", 99_50, PriceSource::History),
            ("2025-01-07", 101_00, PriceSource::Fetched),
        ]
    );
    assert_eq!(
        days(&online[&held]),
        [("2025-02-03", 50_00, PriceSource::Fetched)]
    );
    assert_eq!(not_fetched(&app.ledger).await.unwrap(), []);
}

#[tokio::test]
async fn a_security_without_an_isin_is_found_by_kmymoneys_symbol_when_that_is_one() {
    let (app, yahoo, [sold, held]) = app().await;
    sqlx::query(
        "UPDATE security SET isin = NULL, \
             symbol = CASE id WHEN ?1 THEN 'FR0010135103' ELSE 'FONDIROPA' END",
    )
    .bind(sold)
    .execute(app.ledger.pool())
    .await
    .unwrap();

    super::of(&app.ledger, &[sold, held], Need::History)
        .await
        .unwrap();

    assert_eq!(yahoo.asked(), ["find FR0010135103"]);
    assert_eq!(
        not_fetched(&app.ledger).await.unwrap()[1],
        NoPrice {
            security: "Fonds B".into(),
            reason: NoPriceReason::NoIsin,
        }
    );
}

#[tokio::test]
async fn a_trade_before_the_days_fetched_has_only_the_days_before_them_fetched() {
    let (app, yahoo, [sold, _]) = app().await;
    yahoo.list("DE0000000011", "0P0000A.F");
    super::of(&app.ledger, &[sold], Need::History)
        .await
        .unwrap();
    // The buy turns out to have been a month earlier.
    sqlx::query("UPDATE txn SET date = '2024-12-02' WHERE date = '2025-01-06'")
        .execute(app.ledger.pool())
        .await
        .unwrap();

    super::of(&app.ledger, &[sold], Need::History)
        .await
        .unwrap();

    assert_eq!(
        yahoo.asked(),
        [
            "find DE0000000011",
            "fetch 0P0000A.F 2025-01-06 2025-01-08",
            "fetch 0P0000A.F 2024-12-02 2025-01-05",
        ]
    );
}

#[tokio::test]
async fn todays_value_fetches_only_a_security_still_held_and_the_kept_prices_fetch_none() {
    let (app, yahoo, [sold, held]) = app().await;
    yahoo.list("DE0000000011", "0P0000A.F");
    yahoo.list("DE0000000029", "0P0000B.F");
    yahoo.price("0P0000A.F", date!(2025 - 01 - 07), 101_00);
    yahoo.price("0P0000B.F", date!(2025 - 02 - 03), 50_00);

    let kept = super::of(&app.ledger, &[sold, held], Need::Kept)
        .await
        .unwrap();
    assert!(kept.values().all(|prices| prices.all().is_empty()));
    assert_eq!(yahoo.asked(), Vec::<String>::new());

    let today = super::of(&app.ledger, &[sold, held], Need::Today)
        .await
        .unwrap();
    assert_eq!(today[&sold].all(), []);
    assert_eq!(
        days(&today[&held]),
        [("2025-02-03", 50_00, PriceSource::Fetched)]
    );
    assert!(
        yahoo.asked().iter().all(|asked| !asked.contains("0000A")),
        "{:?}",
        yahoo.asked()
    );
}

#[tokio::test]
async fn the_price_that_counts_on_a_day_is_the_last_on_or_before_it_in_the_currency_named_if_that_day_has_one()
 {
    let (app, _, [sold, _]) = app().await;
    history_prices(
        &app,
        sold,
        &[
            ("2025-01-06", "EUR", 100_00),
            ("2025-01-08", "EUR", 102_00),
            ("2025-01-08", "USD", 106_00),
        ],
    )
    .await;
    let prices = super::of(&app.ledger, &[sold], Need::Kept)
        .await
        .unwrap()
        .remove(&sold)
        .unwrap();
    let on = |day, currency| {
        prices
            .on(day, currency)
            .map(|price| (price.currency.as_str(), price.price.0 / price.price.1))
    };

    assert_eq!(on("2025-01-05", "EUR"), None);
    assert_eq!(on("2025-01-07", "USD"), Some(("EUR", 100)));
    assert_eq!(on("2025-01-08", "USD"), Some(("USD", 106)));
    assert_eq!(on("2025-12-31", "EUR"), Some(("EUR", 102)));
    assert_eq!(on("2025-12-31", "NOK"), Some(("USD", 106)));
    assert!(prices.has("2025-01-08", "USD"));
    assert!(!prices.has("2025-01-07", "EUR"));
}

#[test]
fn a_price_values_units_in_its_currency_rounded_half_away_from_zero() {
    let price = Price {
        day: "2025-01-06".into(),
        currency: "EUR".into(),
        price: (1_005, 1_000),
        source: PriceSource::History,
    };
    assert_eq!(price.value(UNIT / 2).amount, 50);
    assert_eq!(price.value(-UNIT / 2).amount, -50);
    assert_eq!(price.value(3 * UNIT).currency, "EUR");
    assert_eq!(price.value(3 * UNIT).amount, 3_02);
}

#[tokio::test]
async fn a_printed_price_is_kept_with_its_document_and_the_historys_over_it() {
    let (app, _, [sold, held]) = app().await;
    let (document, _) = two_documents(&app).await;
    history_prices(&app, held, &[("2025-03-31", "EUR", 179_50)]).await;

    replace_printed(
        &app.ledger,
        &[
            printed(sold, "2025-03-31", "EUR", 180_00, document),
            printed(held, "2025-03-31", "EUR", 180_00, document),
            printed(held, "2025-03-31", "USD", 0, document),
        ],
    )
    .await
    .unwrap();

    let day = || "2025-03-31".to_string();
    assert_eq!(
        kept(&app, sold).await,
        [(day(), 180_00, PriceSource::Document { id: document })]
    );
    assert_eq!(
        kept(&app, held).await,
        [(day(), 179_50, PriceSource::History)],
        "a price of nothing is none"
    );
}

#[tokio::test]
async fn of_two_documents_the_one_filed_first_is_kept_whichever_comes_first() {
    let (app, _, [sold, _]) = app().await;
    let (first, second) = two_documents(&app).await;

    replace_printed(
        &app.ledger,
        &[
            printed(sold, "2025-03-31", "EUR", 181_00, second),
            printed(sold, "2025-03-31", "EUR", 180_00, first),
            printed(sold, "2025-03-31", "EUR", 181_00, second),
        ],
    )
    .await
    .unwrap();

    assert_eq!(
        kept(&app, sold).await,
        [(
            "2025-03-31".into(),
            180_00,
            PriceSource::Document { id: first }
        )]
    );
}

#[tokio::test]
async fn the_documents_prices_are_replaced_and_the_historys_stay() {
    let (app, _, [sold, _]) = app().await;
    let (document, _) = two_documents(&app).await;
    history_prices(&app, sold, &[("2025-03-31", "EUR", 179_50)]).await;
    let april = printed(sold, "2025-04-30", "EUR", 180_00, document);
    replace_printed(&app.ledger, &[april]).await.unwrap();

    let may = printed(sold, "2025-05-30", "EUR", 182_00, document);
    replace_printed(&app.ledger, &[may]).await.unwrap();

    assert_eq!(
        kept(&app, sold).await,
        [
            ("2025-03-31".into(), 179_50, PriceSource::History),
            (
                "2025-05-30".into(),
                182_00,
                PriceSource::Document { id: document }
            ),
        ]
    );
}

#[tokio::test]
async fn a_price_is_entered_above_zero_for_a_day_up_to_today_of_a_security_there_is() {
    let (app, _, [sold, _]) = app().await;
    let today = app.ledger.today().to_string();
    let tomorrow = app.ledger.today().next_day().unwrap().to_string();
    let refused = |problem| Err(Refused::Problem(problem));

    assert_eq!(
        enter(&app.ledger, sold, &today, (5, 1)).await.unwrap(),
        Ok(())
    );
    assert_eq!(
        enter(&app.ledger, sold, &tomorrow, (5, 1)).await.unwrap(),
        refused(PriceProblem::NoDay)
    );
    for (day, price, problem) in [
        ("2025-03-31", (0, 100), PriceProblem::NotPositive),
        ("2025-03-31", (5, 0), PriceProblem::NotPositive),
        ("2025-02-30", (5, 1), PriceProblem::NoDay),
        ("31.03.2025", (5, 1), PriceProblem::NoDay),
    ] {
        let entered = enter(&app.ledger, sold, day, price).await.unwrap();
        assert_eq!(entered, refused(problem), "{day}");
    }
    let no_security = enter(&app.ledger, 999, &today, (5, 1)).await.unwrap();
    assert_eq!(no_security, Err(Refused::NoSecurity));

    app.ledger.set_today(app.ledger.today().next_day().unwrap());
    assert_eq!(
        enter(&app.ledger, sold, &tomorrow, (6, 1)).await.unwrap(),
        Ok(())
    );
    let removed = remove_entered(&app.ledger, sold, &today).await.unwrap();
    assert_eq!(removed, Ok(()));
    let no_security = remove_entered(&app.ledger, 999, &today).await.unwrap();
    assert_eq!(no_security, Err(Refused::NoSecurity));
    assert_eq!(
        kept(&app, sold).await,
        [(tomorrow.clone(), 6_00, PriceSource::Entered)]
    );
}

/// A price kept, as the importers' tests look at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeptPrice {
    /// Its security's name and ISIN.
    pub name: String,
    pub isin: Option<String>,
    pub day: String,
    pub currency: String,
    pub price: (i64, i64),
    /// The document that prints it; `None` for the history's.
    pub document: Option<i64>,
}

/// Every price kept of every security, through the price module, by day,
/// then by security's name and by currency.
pub(crate) async fn every_price(ledger: &crate::ledger::Ledger) -> Vec<KeptPrice> {
    let securities: Vec<(i64, String, Option<String>)> =
        sqlx::query_as("SELECT id, name, isin FROM security")
            .fetch_all(ledger.pool())
            .await
            .unwrap();
    let ids: Vec<i64> = securities.iter().map(|(id, _, _)| *id).collect();
    let prices = super::of(ledger, &ids, Need::Kept).await.unwrap();
    let mut every: Vec<KeptPrice> = securities
        .iter()
        .flat_map(|(id, name, isin)| {
            prices[id].all().iter().map(|price| KeptPrice {
                name: name.clone(),
                isin: isin.clone(),
                day: price.day.clone(),
                currency: price.currency.clone(),
                price: price.price,
                document: match price.source {
                    PriceSource::Document { id } => Some(id),
                    _ => None,
                },
            })
        })
        .collect();
    every.sort_by(|a, b| (&a.day, &a.name, &a.currency).cmp(&(&b.day, &b.name, &b.currency)));
    every
}
