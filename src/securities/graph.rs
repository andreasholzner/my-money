//! The securities as a graph (US-62): their value and their cost basis on
//! each day of a range, all depots together in the reporting currency, or
//! narrowed to a depot or a security of one. Each day's value takes that
//! day's price, or the last one before it, so a sold security counts until
//! its sale.

use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{GraphDay, Money, SecuritiesGraph, SecuritiesGraphQuery};
use time::{Date, OffsetDateTime};

use super::{DAY_FORMAT, latest, value_of};
use crate::holdings::{self, Change, Position};
use crate::ledger::Ledger;
use crate::online_price::{self, Price};
use crate::reporting_currency;

/// GET [`my_money_types::SECURITIES_GRAPH_PATH`]: the graph a
/// [`SecuritiesGraphQuery`] asks for.
pub async fn graph(
    State(ledger): State<Ledger>,
    query: Result<Query<SecuritiesGraphQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match read(&ledger, &query).await {
        Ok(graph) => Json(graph).into_response(),
        Err(error) => {
            tracing::error!("Reading the graph of the securities failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The graph `query` asks for, through today.
async fn read(ledger: &Ledger, query: &SecuritiesGraphQuery) -> anyhow::Result<SecuritiesGraph> {
    let today = OffsetDateTime::now_utc().date();
    let held: Vec<_> = holdings::changes(ledger, &today.format(DAY_FORMAT)?)
        .await?
        .into_iter()
        .filter(|(held, _)| query.depot.is_none_or(|depot| held.depot_id == depot))
        .filter(|(held, _)| {
            query
                .security
                .is_none_or(|security| held.security_id == security)
        })
        .collect();
    let first = held
        .iter()
        .filter_map(|(_, changes)| changes.first())
        .map(|change| change.day.as_str())
        .min()
        .map(|day| Date::parse(day, DAY_FORMAT))
        .transpose()?;
    let mut graph = SecuritiesGraph {
        reporting_currency: query.currency,
        days: Vec::new(),
        missing: Vec::new(),
    };
    let Some(first) = first else {
        return Ok(graph);
    };
    let from = query
        .range
        .years()
        .map_or(first, |years| years_before(today, years).max(first));
    let days: Vec<Date> = std::iter::successors(Some(from), |day| day.next_day())
        .take_while(|day| *day <= today)
        .collect();
    let mut securities: Vec<i64> = held.iter().map(|(held, _)| held.security_id).collect();
    securities.sort_unstable();
    securities.dedup();
    let prices = online_price::prices(ledger, &securities).await?;

    let no_prices = Vec::new();
    let mut held_on: Vec<HeldOn> = Vec::new();
    for (held, changes) in &held {
        let prices = prices.get(&held.security_id).unwrap_or(&no_prices);
        held_on.extend(on_days(&held.currency, changes, prices, &days)?);
    }

    // Each day's own rate, or for today the latest kept.
    let latest_rate = reporting_currency::latest_day();
    let on_its_day = |money: fn(&HeldOn) -> &Money| -> Vec<(Money, Date)> {
        held_on
            .iter()
            .map(|on| (money(on).clone(), days[on.at].min(latest_rate)))
            .collect()
    };
    let mut rates = ledger.rates();
    let code = query.currency.code();
    let values = rates.convert(&on_its_day(|on| &on.value), code).await;
    let costs = rates.convert(&on_its_day(|on| &on.cost), code).await;

    let mut totals: Vec<GraphDay> = Vec::new();
    for day in &days {
        totals.push(GraphDay {
            day: day.format(DAY_FORMAT)?,
            value: 0,
            cost: 0,
        });
    }
    for ((on, value), cost) in held_on.iter().zip(values).zip(costs) {
        match (value, cost) {
            (Some(value), Some(cost)) => {
                totals[on.at].value += value;
                totals[on.at].cost += cost;
            }
            (value, _) => {
                let currency = if value.is_none() {
                    &on.value.currency
                } else {
                    &on.cost.currency
                };
                if !graph.missing.contains(currency) {
                    graph.missing.push(currency.clone());
                }
            }
        }
    }
    graph.missing.sort();
    graph.days = totals;
    Ok(graph)
}

/// A security a depot holds on one of the graph's days.
struct HeldOn {
    /// Where the day is among the graph's.
    at: usize,
    /// Its units at the day's price, or the last before it, in that
    /// price's currency; while there is none, its cost.
    value: Money,
    /// What its units cost, in the depot's currency.
    cost: Money,
}

/// A security of a depot of `currency` on each of `days` it is held:
/// `changes` booked through each day, first in, first out, and its units
/// valued at the latest of `prices`, ordered by day, that is not after it.
fn on_days(
    currency: &str,
    changes: &[Change],
    prices: &[Price],
    days: &[Date],
) -> anyhow::Result<Vec<HeldOn>> {
    let mut held_on = Vec::new();
    let mut position = Position::default();
    let (mut booked, mut priced) = (0, 0);
    for (at, day) in days.iter().enumerate() {
        let day = day.format(DAY_FORMAT)?;
        while booked < changes.len() && changes[booked].day <= day {
            position.apply(&changes[booked]);
            booked += 1;
        }
        while priced < prices.len() && prices[priced].day <= day {
            priced += 1;
        }
        let units = position.units();
        if units == 0 {
            continue;
        }
        let cost = Money {
            currency: currency.to_string(),
            amount: position.cost(),
        };
        let value = match latest(&prices[..priced], currency) {
            Some(price) => {
                let (numerator, denominator) = price.price;
                Money {
                    currency: price.currency.clone(),
                    amount: value_of(units, numerator, denominator),
                }
            }
            None => cost.clone(),
        };
        held_on.push(HeldOn { at, value, cost });
    }
    Ok(held_on)
}

/// The day `years` years before `day`; for the 29th of February, in a
/// year without one, the 28th.
fn years_before(day: Date, years: i32) -> Date {
    let year = day.year() - years;
    day.replace_year(year).unwrap_or_else(|_| {
        day.replace_day(28)
            .and_then(|day| day.replace_year(year))
            .unwrap_or(day)
    })
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)] // amounts as units and hundredths
mod tests {
    use super::super::tests::{UNIT, account, bought, history, price, security};
    use crate::exchange_rate::{ExchangeRates, tests::Bank};
    use crate::history::Price;
    use crate::test_app::{self, get_json};
    use my_money_types::{GraphDay, SecuritiesGraph};
    use std::sync::Arc;
    use time::OffsetDateTime;
    use time::macros::date;

    /// The graph's day `day`.
    fn on<'a>(graph: &'a SecuritiesGraph, day: &str) -> &'a GraphDay {
        graph
            .days
            .iter()
            .find(|graph_day| graph_day.day == day)
            .unwrap_or_else(|| panic!("no {day} in the graph"))
    }

    fn day(day: &str, value: i64, cost: i64) -> GraphDay {
        GraphDay {
            day: day.into(),
            value,
            cost,
        }
    }

    #[tokio::test]
    async fn each_days_value_takes_that_days_price_or_the_last_before_and_a_sold_security_counts_until_its_sale()
     {
        let app = test_app::app(&history()).await;

        let graph: SecuritiesGraph =
            get_json(&app, "/api/securities-graph?currency=EUR&range=all").await;

        let today = OffsetDateTime::now_utc().date().to_string();
        assert_eq!(
            graph.days.first().map(|d| d.day.as_str()),
            Some("2020-01-10")
        );
        assert_eq!(graph.days.last().map(|d| d.day.clone()), Some(today));
        // Fonds A, bought for 105 EUR with its load, has no price yet: its
        // cost stands for its value.
        assert_eq!(on(&graph, "2020-01-10"), &day("2020-01-10", 105_00, 105_00));
        // Fonds B is held from its purchase for 100 EUR to its sale.
        assert_eq!(on(&graph, "2021-01-10"), &day("2021-01-10", 205_00, 205_00));
        assert_eq!(on(&graph, "2022-01-09"), &day("2022-01-09", 205_00, 205_00));
        assert_eq!(on(&graph, "2022-01-10"), &day("2022-01-10", 105_00, 105_00));
        // 10 units at 11.00 EUR, and on the days after at the same price.
        assert_eq!(on(&graph, "2024-06-28"), &day("2024-06-28", 110_00, 105_00));
        assert_eq!(on(&graph, "2024-07-01"), &day("2024-07-01", 110_00, 105_00));
        assert_eq!(on(&graph, "2024-12-31"), &day("2024-12-31", 125_00, 105_00));
        assert_eq!(graph.days.last().unwrap().value, 125_00);
        assert!(graph.missing.is_empty());
    }

    /// The id of what `sql` selects.
    async fn id(app: &test_app::App, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn choosing_a_depot_or_a_security_narrows_the_graph_to_it() {
        let mut history = history();
        // A second depot (the history's third account), holding Fonds C,
        // bought for 50 EUR.
        history.accounts.push(account("Comdirect", "EUR", true));
        history.securities.push(security("Fonds C", "EUR"));
        history
            .transactions
            .push(bought("2024-03-01", 2, 2, UNIT, (50_00, "EUR")));
        // And Fonds A in it too, bought for 20 EUR.
        history
            .transactions
            .push(bought("2024-03-01", 2, 0, UNIT, (20_00, "EUR")));
        let app = test_app::app(&history).await;
        let comdirect = id(&app, "SELECT id FROM account WHERE name = 'Comdirect'").await;
        let diba = id(&app, "SELECT id FROM account WHERE name = 'DiBa Depot'").await;
        let fonds_a = id(&app, "SELECT id FROM security WHERE name = 'Fonds A'").await;
        let cost_on = |graph: &SecuritiesGraph| on(graph, "2024-03-01").cost;

        let all: SecuritiesGraph =
            get_json(&app, "/api/securities-graph?currency=EUR&range=all").await;
        let depot: SecuritiesGraph = get_json(
            &app,
            &format!("/api/securities-graph?currency=EUR&range=all&depot={comdirect}"),
        )
        .await;
        let security: SecuritiesGraph = get_json(
            &app,
            &format!("/api/securities-graph?currency=EUR&range=all&security={fonds_a}"),
        )
        .await;
        let of_depot: SecuritiesGraph = get_json(
            &app,
            &format!(
                "/api/securities-graph?currency=EUR&range=all&depot={diba}&security={fonds_a}"
            ),
        )
        .await;

        assert_eq!(cost_on(&all), 105_00 + 50_00 + 20_00);
        assert_eq!(cost_on(&depot), 50_00 + 20_00);
        // Comdirect's graph starts with its first purchase.
        assert_eq!(depot.days[0].day, "2024-03-01");
        assert_eq!(cost_on(&security), 105_00 + 20_00);
        assert_eq!(cost_on(&of_depot), 105_00);
    }

    #[tokio::test]
    async fn a_range_of_one_or_five_years_starts_that_long_before_today_with_what_was_held() {
        let app = test_app::app(&history()).await;
        let today = OffsetDateTime::now_utc().date();

        for (range, years) in [("year", 1), ("five_years", 5)] {
            let graph: SecuritiesGraph = get_json(
                &app,
                &format!("/api/securities-graph?currency=EUR&range={range}"),
            )
            .await;

            // On the 29th of February, from the 28th, in a year without one.
            let from = today
                .replace_year(today.year() - years)
                .or_else(|_| {
                    today
                        .replace_day(28)
                        .unwrap()
                        .replace_year(today.year() - years)
                })
                .unwrap();
            assert_eq!(graph.days[0].day, from.to_string(), "{range}");
            assert_eq!(graph.days.last().unwrap().day, today.to_string(), "{range}");
            assert_eq!(graph.days.len(), (today - from).whole_days() as usize + 1);
        }
        let year: SecuritiesGraph =
            get_json(&app, "/api/securities-graph?currency=EUR&range=year").await;
        // Fonds A, bought in 2020, at its price of 12.50 EUR of 2024.
        assert_eq!(year.days[0].value, 125_00);
        assert_eq!(year.days[0].cost, 105_00);
    }

    #[tokio::test]
    async fn each_day_is_in_the_reporting_currency_at_its_own_rate_naming_the_currencies_left_out()
    {
        let mut history = history();
        history
            .accounts
            .push(account("Aksjesparekonto", "NOK", true));
        history.securities.push(security("DNB Teknologi", "NOK"));
        history
            .transactions
            .push(bought("2024-03-01", 2, 2, 100 * UNIT, (1_000_00, "NOK")));
        history.prices.push(Price {
            currency: "NOK".into(),
            ..price(2, "2024-12-31", 12, 1)
        });
        let bank = Arc::new(Bank::default());
        bank.publish("EUR", date!(2024 - 03 - 01), "10.00");
        bank.publish("EUR", date!(2024 - 12 - 31), "12.00");
        let app = test_app::app_with_rates(&history, ExchangeRates::new(bank)).await;

        let graph: SecuritiesGraph =
            get_json(&app, "/api/securities-graph?currency=EUR&range=all").await;

        // Fonds A's 105 EUR, and DNB Teknologi's 1,000 NOK at 10.00 without
        // a price yet; four days later still at the rate of 01.03.2024.
        assert_eq!(on(&graph, "2024-03-01"), &day("2024-03-01", 205_00, 205_00));
        assert_eq!(on(&graph, "2024-03-05"), &day("2024-03-05", 205_00, 205_00));
        // 1,200 NOK and 1,000 NOK at 12.00.
        assert_eq!(
            on(&graph, "2024-12-31"),
            &day("2024-12-31", 125_00 + 100_00, 105_00 + 83_33)
        );
        // No rate for the days since: DNB Teknologi is left out.
        assert_eq!(graph.days.last().unwrap().value, 125_00);
        assert_eq!(graph.missing, vec!["NOK".to_string()]);
    }
}
