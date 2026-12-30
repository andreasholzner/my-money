//! The table of all securities (US-61): a row per security per depot,
//! grouped under its depot, with its units, the cost basis of the units
//! held, their value at the latest price, the gains unrealized and
//! realized and the distributions, each in the depot's currency; a total
//! per depot, and one over all depots in the reporting currency (US-53).
//! Read only: nothing here changes the ledger, but the prices fetched
//! online for the securities held (US-59).

use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};

use std::collections::BTreeMap;

use my_money_types::{
    DepotSecurities, Money, PriceSource, ReportingCurrency, Securities, SecuritiesQuery,
    SecurityPrice, SecurityRow, SecurityTotals,
};
use time::{Date, macros::format_description};

use crate::holdings;
use crate::ledger::Ledger;
use crate::online_price::{self, Origin, Price};
use crate::reporting_currency;

mod graph;
pub use graph::graph;

const DAY_FORMAT: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day]");

/// GET [`my_money_types::SECURITIES_PATH`]: every security of every depot,
/// the total over all depots in the reporting currency of a
/// [`SecuritiesQuery`].
pub async fn table(
    State(ledger): State<Ledger>,
    query: Result<Query<SecuritiesQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match read(&ledger, query.currency).await {
        Ok(securities) => Json(securities).into_response(),
        Err(error) => {
            tracing::error!("Reading the securities failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Every security of every depot, and the depots' totals added up in
/// `currency` at the latest rate.
async fn read(ledger: &Ledger, currency: ReportingCurrency) -> anyhow::Result<Securities> {
    let depots = of_depots(ledger).await?;
    let day = reporting_currency::latest_day(ledger);
    let mut total = SecurityTotals::zero(currency.code());
    let mut missing: Vec<String> = Vec::new();
    let mut rates = ledger.rates();
    for depot in &depots {
        let SecurityTotals {
            cost,
            value,
            unrealized,
            realized,
            distributions,
            ..
        } = depot.total;
        let amounts: Vec<(Money, Date)> = [cost, value, unrealized, realized, distributions]
            .iter()
            .map(|&amount| {
                let money = Money {
                    currency: depot.currency.clone(),
                    amount,
                };
                (money, day)
            })
            .collect();
        let converted: Option<Vec<i64>> = rates
            .convert(&amounts, currency.code())
            .await
            .into_iter()
            .collect();
        match converted.and_then(|converted| <[i64; 5]>::try_from(converted).ok()) {
            Some([cost, value, unrealized, realized, distributions]) => {
                total.add(&SecurityTotals {
                    currency: total.currency.clone(),
                    cost,
                    value,
                    unrealized,
                    realized,
                    distributions,
                });
            }
            None => {
                if !missing.contains(&depot.currency) {
                    missing.push(depot.currency.clone());
                }
            }
        }
    }
    missing.sort();
    Ok(Securities {
        depots,
        reporting_currency: currency,
        total,
        missing,
    })
}

/// Each depot that ever held a security, by name, with its securities as
/// they stand today, each in the depot's currency.
pub(crate) async fn of_depots(ledger: &Ledger) -> anyhow::Result<Vec<DepotSecurities>> {
    let today = ledger.today().format(DAY_FORMAT)?;
    let mut rows: BTreeMap<(String, i64, String, i64), (String, SecurityRow)> = BTreeMap::new();
    let empty = |id: i64, name: &str| SecurityRow {
        id,
        name: name.to_string(),
        units: 0,
        cost: 0,
        price: None,
        value: None,
        unrealized: None,
        realized: 0,
        distributions: 0,
    };
    for holding in holdings::on(ledger, &today).await? {
        let key = (
            holding.held.depot.clone(),
            holding.held.depot_id,
            holding.held.security.clone(),
            holding.held.security_id,
        );
        let row = SecurityRow {
            units: holding.position.units(),
            cost: holding.position.cost(),
            realized: holding.position.gains(),
            ..empty(holding.held.security_id, &holding.held.security)
        };
        rows.insert(key, (holding.held.currency, row));
    }
    let mut rates = ledger.rates();
    for distribution in distributions(ledger, &today).await? {
        let money = if distribution.currency == distribution.depot_currency {
            Some(distribution.amount)
        } else if let Some(legs) = distribution.legs.filter(|legs| *legs != 0) {
            Some(legs)
        } else {
            let day = Date::parse(&distribution.day, DAY_FORMAT)?;
            let money = Money {
                currency: distribution.currency.clone(),
                amount: distribution.amount,
            };
            rates
                .convert(&[(money, day)], &distribution.depot_currency)
                .await[0]
        };
        let key = (
            distribution.depot.clone(),
            distribution.depot_id,
            distribution.security.clone(),
            distribution.security_id,
        );
        let (_, row) = rows.entry(key).or_insert_with(|| {
            (
                distribution.depot_currency.clone(),
                empty(distribution.security_id, &distribution.security),
            )
        });
        row.distributions += money.unwrap_or(0);
    }

    let held: Vec<i64> = rows
        .values()
        .filter(|(_, row)| !row.sold())
        .map(|(_, row)| row.id)
        .collect();
    let prices = online_price::prices(ledger, &held).await?;
    for (currency, row) in rows.values_mut() {
        if row.sold() {
            continue;
        }
        let Some(price) = prices
            .get(&row.id)
            .and_then(|prices| latest(prices, currency))
        else {
            continue;
        };
        let (numerator, denominator) = price.price;
        let value = Money {
            currency: price.currency.clone(),
            amount: value_of(row.units, numerator, denominator),
        };
        let day = Date::parse(&price.day, DAY_FORMAT)?;
        row.value = rates.convert(&[(value, day)], currency).await[0];
        row.unrealized = row.value.map(|value| value - row.cost);
        row.price = Some(shown(price));
    }

    let mut depots: Vec<DepotSecurities> = Vec::new();
    for ((depot, depot_id, _, _), (currency, row)) in rows {
        if depots.last().is_none_or(|last| last.id != depot_id) {
            depots.push(DepotSecurities {
                id: depot_id,
                name: depot,
                total: SecurityTotals::zero(&currency),
                currency,
                securities: Vec::new(),
            });
        }
        let last = depots.last_mut().expect("a depot was just pushed");
        last.total.add_row(&row);
        last.securities.push(row);
    }
    Ok(depots)
}

/// A price kept, as a view shows it, with where it came from.
pub(crate) fn shown(price: &Price) -> SecurityPrice {
    let (numerator, denominator) = price.price;
    SecurityPrice {
        day: price.day.clone(),
        currency: price.currency.clone(),
        numerator,
        denominator,
        source: match price.origin {
            Origin::History => PriceSource::History,
            Origin::Document(id) => PriceSource::Document { id },
            Origin::Fetched => PriceSource::Fetched,
            Origin::Entered => PriceSource::Entered,
        },
    }
}

/// The latest of `prices`, ordered by day: of its day, the one in
/// `currency` if there is one.
pub(crate) fn latest<'a>(prices: &'a [Price], currency: &str) -> Option<&'a Price> {
    let last = prices.last()?;
    prices
        .iter()
        .filter(|price| price.day == last.day)
        .find(|price| price.currency == currency)
        .or(Some(last))
}

/// The value of `units` millionths of a unit at a price of `numerator` /
/// `denominator`, in minor units, rounded half away from zero.
fn value_of(units: i64, numerator: i64, denominator: i64) -> i64 {
    let scaled = i128::from(units) * i128::from(numerator) * 100;
    let divisor = i128::from(denominator) * 1_000_000;
    let rounded = (scaled.abs() + divisor / 2) / divisor;
    i64::try_from(rounded * scaled.signum()).unwrap_or(i64::MAX)
}

/// A distribution: its money as booked, and the money on the accounts in
/// its depot's currency.
#[derive(sqlx::FromRow)]
struct Distribution {
    depot_id: i64,
    depot: String,
    depot_currency: String,
    security_id: i64,
    security: String,
    day: String,
    amount: i64,
    currency: String,
    legs: Option<i64>,
}

/// Every distribution up to `day`.
async fn distributions(ledger: &Ledger, day: &str) -> sqlx::Result<Vec<Distribution>> {
    sqlx::query_as(
        "SELECT depot.id AS depot_id, depot.name AS depot, depot.currency AS depot_currency, \
                security.id AS security_id, security.name AS security, txn.date AS day, \
                trade.amount, trade.currency, \
                (SELECT sum(leg.amount) FROM leg JOIN account ON account.id = leg.account_id \
                 WHERE leg.txn_id = txn.id AND account.currency = depot.currency) AS legs \
         FROM trade JOIN txn ON txn.id = trade.txn_id \
         JOIN account AS depot ON depot.id = trade.depot_id \
         JOIN security ON security.id = trade.security_id \
         WHERE trade.kind = 'dividend' AND txn.date <= ?",
    )
    .bind(day)
    .fetch_all(ledger.pool())
    .await
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)] // amounts as units and hundredths, units in millionths
pub(super) mod tests {
    use super::*;
    use crate::exchange_rate::{ExchangeRates, tests::Bank};
    use crate::history::{
        Account, Category, History, Leg, Price as HistoryPrice, Security, Split, Trade, TradeKind,
        Transaction,
    };
    use crate::online_price::{OnlinePrices, tests::Yahoo};
    use crate::test_app::{self, get_json};
    use my_money_types::Overview;
    use std::sync::Arc;
    use time::macros::date;

    pub(super) const UNIT: i64 = 1_000_000;
    // The positions in the history's lists.
    const GIRO: usize = 0;
    const DEPOT: usize = 1;
    const LOAD: usize = 0;
    const HELD: usize = 0;
    const SOLD: usize = 1;

    pub(super) fn account(name: &str, currency: &str, depot: bool) -> Account {
        Account {
            name: name.into(),
            currency: currency.into(),
            bank: Some("ING".into()),
            closed: false,
            depot,
            loan: false,
            number: None,
            iban: None,
        }
    }

    pub(super) fn security(name: &str, currency: &str) -> Security {
        Security {
            name: name.into(),
            symbol: None,
            currency: currency.into(),
        }
    }

    /// A trade of KMyMoney's in EUR: its value, the money on the giro
    /// account and the load booked with it.
    fn traded(
        date: &str,
        security: usize,
        kind: TradeKind,
        units: i64,
        amount: i64,
        giro: i64,
        load: i64,
    ) -> Transaction {
        Transaction {
            date: date.into(),
            payee: None,
            legs: vec![Leg {
                account: GIRO,
                amount: giro,
                statement_text: None,
            }],
            splits: if load == 0 {
                vec![]
            } else {
                vec![Split {
                    category: LOAD,
                    amount: -load,
                    currency: "EUR".into(),
                }]
            },
            trades: vec![Trade {
                depot: DEPOT,
                security,
                kind,
                units,
                amount,
                currency: "EUR".into(),
            }],
            opening: false,
        }
    }

    pub(super) fn price(
        security: usize,
        date: &str,
        numerator: i64,
        denominator: i64,
    ) -> HistoryPrice {
        HistoryPrice {
            security,
            date: date.into(),
            currency: "EUR".into(),
            numerator,
            denominator,
        }
    }

    /// The DiBa depot: 10 units of Fonds A bought for 100 EUR and a load of
    /// 5 EUR, a distribution of 7.50 EUR on them, and 12.50 EUR their latest
    /// price; 5 units of Fonds B bought for 100 EUR and sold for 130 EUR.
    pub(super) fn history() -> History {
        History {
            accounts: vec![
                account("Diba Giro", "EUR", false),
                account("DiBa Depot", "EUR", true),
            ],
            categories: vec![Category {
                name_de: "Ausgabeaufschlag".into(),
                name_no: "Tegningsprovisjon".into(),
                parent: None,
            }],
            securities: vec![security("Fonds A", "EUR"), security("Fonds B", "EUR")],
            prices: vec![
                price(HELD, "2024-06-28", 11_00, 100),
                price(HELD, "2024-12-31", 125, 10),
            ],
            transactions: vec![
                traded(
                    "2020-01-10",
                    HELD,
                    TradeKind::Buy,
                    10 * UNIT,
                    100_00,
                    -105_00,
                    5_00,
                ),
                traded(
                    "2021-01-10",
                    SOLD,
                    TradeKind::Buy,
                    5 * UNIT,
                    100_00,
                    -100_00,
                    0,
                ),
                traded(
                    "2022-01-10",
                    SOLD,
                    TradeKind::Sell,
                    -5 * UNIT,
                    -130_00,
                    130_00,
                    0,
                ),
                traded("2023-05-02", HELD, TradeKind::Dividend, 0, 7_50, 7_50, 0),
            ],
        }
    }

    #[tokio::test]
    async fn each_security_of_a_depot_has_its_units_cost_value_at_the_latest_price_gains_and_distributions()
     {
        let app = test_app::app(&history()).await;

        let securities: Securities = get_json(&app, "/api/securities?currency=EUR").await;

        let depot_id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = 'DiBa Depot'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM security ORDER BY name")
            .fetch_all(app.ledger.pool())
            .await
            .unwrap();
        assert_eq!(
            securities.depots,
            vec![DepotSecurities {
                id: depot_id,
                name: "DiBa Depot".into(),
                currency: "EUR".into(),
                securities: vec![
                    SecurityRow {
                        id: ids[0],
                        name: "Fonds A".into(),
                        units: 10 * UNIT,
                        cost: 105_00,
                        price: Some(SecurityPrice {
                            day: "2024-12-31".into(),
                            currency: "EUR".into(),
                            numerator: 125,
                            denominator: 10,
                            source: PriceSource::History,
                        }),
                        value: Some(125_00),
                        unrealized: Some(20_00),
                        realized: 0,
                        distributions: 7_50,
                    },
                    SecurityRow {
                        id: ids[1],
                        name: "Fonds B".into(),
                        units: 0,
                        cost: 0,
                        price: None,
                        value: None,
                        unrealized: None,
                        realized: 30_00,
                        distributions: 0,
                    },
                ],
                total: SecurityTotals {
                    currency: "EUR".into(),
                    cost: 105_00,
                    value: 125_00,
                    unrealized: 20_00,
                    realized: 30_00,
                    distributions: 7_50,
                },
            }]
        );
        assert_eq!(securities.total, securities.depots[0].total);
        assert_eq!(securities.missing, Vec::<String>::new());
    }

    /// A trade of `units` of `security` in `depot` for `amount` of
    /// `currency`, without money on an account.
    pub(super) fn bought(
        date: &str,
        depot: usize,
        security: usize,
        units: i64,
        (amount, currency): (i64, &str),
    ) -> Transaction {
        Transaction {
            date: date.into(),
            payee: None,
            legs: vec![],
            splits: vec![],
            trades: vec![Trade {
                depot,
                security,
                kind: TradeKind::Buy,
                units,
                amount,
                currency: currency.into(),
            }],
            opening: false,
        }
    }

    #[tokio::test]
    async fn a_price_in_another_currency_is_converted_at_its_days_rate_and_the_depots_own_wins_that_day()
     {
        let mut history = history();
        history.securities.push(security("Fonds C", "USD"));
        history
            .transactions
            .push(bought("2024-03-01", DEPOT, 2, 10 * UNIT, (150_00, "EUR")));
        history.prices.push(HistoryPrice {
            currency: "USD".into(),
            ..price(2, "2024-12-31", 20, 1)
        });
        // Fonds A's price in dollars that day gives way to its price in euros.
        history.prices.push(HistoryPrice {
            currency: "USD".into(),
            ..price(HELD, "2024-12-31", 99, 1)
        });
        let bank = Arc::new(Bank::default());
        bank.publish("EUR", date!(2024 - 12 - 31), "11.70");
        bank.publish("USD", date!(2024 - 12 - 31), "10.00");
        let app = test_app::app_with_rates(&history, ExchangeRates::new(bank)).await;

        let securities: Securities = get_json(&app, "/api/securities").await;

        let rows = &securities.depots[0].securities;
        assert_eq!(
            rows.iter()
                .map(|row| (row.name.as_str(), row.value, row.unrealized))
                .collect::<Vec<_>>(),
            vec![
                ("Fonds A", Some(125_00), Some(20_00)),
                ("Fonds B", None, None),
                // 200 USD = 2,000 NOK = 170.94 EUR.
                ("Fonds C", Some(170_94), Some(20_94)),
            ]
        );
        assert_eq!(rows[2].price.as_ref().unwrap().currency, "USD");
    }

    #[tokio::test]
    async fn the_total_over_all_depots_is_in_the_reporting_currency_at_the_latest_rate_naming_those_left_out()
     {
        let mut history = history();
        history.accounts.push(Account {
            bank: Some("DNB".into()),
            ..account("Aksjesparekonto", "NOK", true)
        });
        history.accounts.push(account("Avanza", "SEK", true));
        history.securities.push(security("DNB Teknologi", "NOK"));
        history.securities.push(security("Fond D", "SEK"));
        history
            .transactions
            .push(bought("2024-03-01", 2, 2, 100 * UNIT, (1_000_00, "NOK")));
        history
            .transactions
            .push(bought("2024-03-01", 3, 3, UNIT, (100_00, "SEK")));
        history.prices.push(HistoryPrice {
            currency: "NOK".into(),
            ..price(2, "2024-12-31", 12, 1)
        });
        let bank = Arc::new(Bank::default());
        bank.publish(
            "EUR",
            crate::clock::TEST_DAY.previous_day().unwrap(),
            "11.70",
        );
        let app = test_app::app_with_rates(&history, ExchangeRates::new(bank)).await;

        let securities: Securities = get_json(&app, "/api/securities?currency=EUR").await;

        assert_eq!(
            securities
                .depots
                .iter()
                .map(|depot| depot.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Aksjesparekonto", "Avanza", "DiBa Depot"]
        );
        // 1,000 NOK = 85.47 EUR, 1,200 NOK = 102.56 EUR, 200 NOK = 17.09 EUR.
        assert_eq!(
            securities.total,
            SecurityTotals {
                currency: "EUR".into(),
                cost: 105_00 + 85_47,
                value: 125_00 + 102_56,
                unrealized: 20_00 + 17_09,
                realized: 30_00,
                distributions: 7_50,
            }
        );
        assert_eq!(securities.missing, vec!["SEK".to_string()]);
    }

    #[tokio::test]
    async fn a_price_fetched_online_is_shown_as_fetched() {
        let mut history = history();
        history.prices.clear();
        let yahoo = Arc::new(Yahoo::default());
        let app = test_app::app_with_prices(&history, OnlinePrices::new(yahoo.clone())).await;
        sqlx::query("UPDATE security SET isin = 'DE0000000011' WHERE name = 'Fonds A'")
            .execute(app.ledger.pool())
            .await
            .unwrap();
        yahoo.list("DE0000000011", "0P0000A.F");
        yahoo.price("0P0000A.F", date!(2025 - 01 - 06), 13_00);

        let securities: Securities = get_json(&app, "/api/securities").await;

        let held = &securities.depots[0].securities[0];
        assert_eq!(
            held.price,
            Some(SecurityPrice {
                day: "2025-01-06".into(),
                currency: "EUR".into(),
                numerator: 13_00,
                denominator: 100,
                source: PriceSource::Fetched,
            })
        );
        assert_eq!(held.value, Some(130_00));
    }

    #[tokio::test]
    async fn the_overview_lists_each_depot_with_the_value_of_its_securities_in_the_net_worth() {
        let mut history = history();
        // A depot that holds nothing any more counts as closed.
        history.accounts.push(account("Altdepot", "EUR", true));
        history
            .transactions
            .push(bought("2019-03-01", 2, SOLD, UNIT, (10_00, "EUR")));
        history.transactions.push(Transaction {
            trades: vec![Trade {
                kind: TradeKind::Sell,
                units: -UNIT,
                amount: -12_00,
                ..bought("2019-06-01", 2, SOLD, 0, (0, "EUR")).trades[0].clone()
            }],
            ..bought("2019-06-01", 2, SOLD, 0, (0, "EUR"))
        });
        let app = test_app::app(&history).await;

        let overview: Overview = get_json(&app, "/api/overview").await;

        let accounts: Vec<(&str, i64, bool, bool)> = overview
            .accounts()
            .map(|account| {
                (
                    account.name.as_str(),
                    account.balance,
                    account.closed,
                    account.securities,
                )
            })
            .collect();
        assert_eq!(
            accounts,
            vec![
                ("DiBa Depot", 125_00, false, true),
                ("Altdepot", 0, true, true),
                ("Diba Giro", -105_00 - 100_00 + 130_00 + 7_50, false, false),
            ]
        );
        assert_eq!(
            overview.net_worth,
            vec![Money {
                currency: "EUR".into(),
                amount: -67_50 + 125_00,
            }]
        );
    }

    #[tokio::test]
    async fn a_price_read_from_a_document_names_it() {
        let mut history = history();
        history.prices.clear();
        let app = test_app::app(&history).await;
        let pool = app.ledger.pool();
        let document: i64 = sqlx::query_scalar(
            "INSERT INTO document (path, sha256, uploaded_name, uploaded_at) \
             VALUES ('a.pdf', x'00', 'a.pdf', '2025-02-01') RETURNING id",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator, document_id) \
             SELECT id, '2025-01-31', 'EUR', 1_310, 100, ? FROM security WHERE name = 'Fonds A'",
        )
        .bind(document)
        .execute(pool)
        .await
        .unwrap();

        let securities: Securities = get_json(&app, "/api/securities").await;

        let held = &securities.depots[0].securities[0];
        assert_eq!(
            held.price.as_ref().map(|price| &price.source),
            Some(&PriceSource::Document { id: document })
        );
        assert_eq!(held.value, Some(131_00));
    }
}
