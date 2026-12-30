//! The prices of the securities through the price module's interface:
//! which one counts, and what each need fetches, from a fake Yahoo
//! Finance on the ledger's fixed day.
#![allow(clippy::inconsistent_digit_grouping)] // amounts as units and hundredths, units in millionths
use std::sync::{Arc, Mutex};

use my_money_types::{NoPrice, NoPriceReason, PriceSource};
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
    sqlx::query(
        "INSERT INTO price (security_id, date, currency, numerator, denominator, document_id) \
         VALUES (?1, '2025-01-06', 'EUR', 9_950, 100, NULL), \
                (?1, '2025-01-08', 'EUR', 10_150, 100, ?2)",
    )
    .bind(sold)
    .bind(document)
    .execute(app.ledger.pool())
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
    sqlx::query(
        "INSERT INTO price (security_id, date, currency, numerator, denominator, document_id) \
         VALUES (?1, '2025-01-06', 'USD', 9_950, 100, NULL), \
                (?1, '2025-01-08', 'EUR', 10_150, 100, ?2)",
    )
    .bind(sold)
    .bind(document)
    .execute(app.ledger.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO entered_price (security_id, date, numerator, denominator) \
         VALUES (?1, '2025-01-06', 1, 1), (?1, '2025-01-07', 2, 1), \
                (?1, '2025-01-08', 3, 1), (?1, '2025-01-09', 10_250, 100)",
    )
    .bind(sold)
    .execute(app.ledger.pool())
    .await
    .unwrap();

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
    sqlx::query(
        "INSERT INTO price (security_id, date, currency, numerator, denominator) \
         VALUES (?, '2025-01-06', 'EUR', 9_950, 100)",
    )
    .bind(sold)
    .execute(app.ledger.pool())
    .await
    .unwrap();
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
    sqlx::query(
        "INSERT INTO price (security_id, date, currency, numerator, denominator) \
         VALUES (?1, '2025-01-06', 'EUR', 100, 1), (?1, '2025-01-08', 'EUR', 102, 1), \
                (?1, '2025-01-08', 'USD', 106, 1)",
    )
    .bind(sold)
    .execute(app.ledger.pool())
    .await
    .unwrap();
    let prices = super::of(&app.ledger, &[sold], Need::Kept)
        .await
        .unwrap()
        .remove(&sold)
        .unwrap();
    let on = |day, currency| {
        prices
            .on(day, currency)
            .map(|price| (price.currency.as_str(), price.price.0))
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
