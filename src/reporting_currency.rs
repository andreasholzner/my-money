//! The reporting currency (US-53): NOK or EUR, chosen on each device and
//! kept in a cookie of its own, as the language is (US-7). The overview and
//! the reports show every amount in it, converted at Norges Bank's rate
//! (US-45) of its own day.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use my_money_types::{Money, ReportingCurrency};
use time::{Date, OffsetDateTime};

use crate::auth;
use crate::exchange_rate::{NoRate, Rate};
use crate::ledger::Ledger;

/// The cookie that keeps the reporting currency chosen on a device.
pub const COOKIE_NAME: &str = "my_money_reporting_currency";

/// The reporting currency the device of `headers` has chosen; NOK if none.
pub fn of_device(headers: &axum::http::HeaderMap) -> ReportingCurrency {
    auth::cookie_value(headers, COOKIE_NAME)
        .and_then(ReportingCurrency::from_code)
        .unwrap_or_default()
}

/// PUT [`my_money_types::REPORTING_CURRENCY_PATH`]: the device switches to
/// the reporting currency sent, which its cookie keeps.
pub async fn switch(currency: Result<Json<ReportingCurrency>, JsonRejection>) -> Response {
    let Ok(Json(currency)) = currency else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    (
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            auth::device_choice_cookie(COOKIE_NAME, currency.code()),
        )],
    )
        .into_response()
}

/// The day whose rate is the latest: the last that is over, as a rate is
/// kept only once its day is (US-45), so it is fetched once, not on every
/// look at the overview.
pub fn latest_day() -> Date {
    OffsetDateTime::now_utc()
        .date()
        .previous_day()
        .expect("today has a day before it")
}

/// Each of `amounts` in `currency` at the rates of `day`, by the code of the
/// currency it is in; one whose rate is missing is left out. Nothing is asked
/// for an amount of zero, nor, once Norges Bank cannot be reached, for any
/// rate the ledger does not keep.
pub async fn convert_all(
    ledger: &Ledger,
    amounts: &[Money],
    currency: ReportingCurrency,
    day: Date,
) -> BTreeMap<String, i64> {
    let mut reachable = true;
    let mut rates: BTreeMap<String, Option<Rate>> = BTreeMap::new();
    let mut converted = BTreeMap::new();
    for money in amounts {
        if money.amount == 0 || money.currency == currency.code() {
            converted.insert(money.currency.clone(), money.amount);
            continue;
        }
        let mut rate_of = async |code: &str| -> Option<Rate> {
            if let Some(rate) = rates.get(code) {
                return *rate;
            }
            let rate = if reachable {
                match ledger.exchange_rates().nok_per(ledger, code, day).await {
                    Ok(rate) => Some(rate),
                    Err(NoRate::Unreachable { .. }) => {
                        reachable = false;
                        None
                    }
                    Err(NoRate::NotPublished { .. }) => None,
                }
            } else {
                ledger
                    .exchange_rates()
                    .kept_nok_per(ledger, code, day)
                    .await
            };
            rates.insert(code.to_string(), rate);
            rate
        };
        let (Some(from), Some(to)) = (
            rate_of(&money.currency).await,
            rate_of(currency.code()).await,
        ) else {
            continue;
        };
        converted.insert(
            money.currency.clone(),
            Rate::convert(money.amount, from, to),
        );
    }
    converted
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use axum::{body::Body, http::Request};
    use my_money_types::{Device, Overview};

    use crate::exchange_rate::{ExchangeRates, tests::Bank};
    use crate::history::{Account, History, Leg, Transaction};
    use crate::test_app::{self, App, get_json, request, text};

    fn account(name: &str, currency: &str, closed: bool) -> Account {
        Account {
            name: name.into(),
            currency: currency.into(),
            bank: None,
            closed,
            depot: false,
            loan: false,
            number: None,
            iban: None,
        }
    }

    /// 1,000 kroner, 300 euros and 100 Swedish kronor in accounts of their
    /// own, an old account in dollars at zero, over Norges Bank as `bank`.
    async fn app_in_three_currencies(bank: &Arc<Bank>) -> App {
        let balances = [1_000_00, 300_00, 100_00, 0];
        test_app::app_with_rates(
            &History {
                accounts: vec![
                    account("Brukskonto", "NOK", false),
                    account("N26 Konto", "EUR", false),
                    account("Sparkonto", "SEK", false),
                    account("Old account", "USD", true),
                ],
                transactions: balances
                    .into_iter()
                    .enumerate()
                    .map(|(account, amount)| Transaction {
                        date: "2024-06-01".into(),
                        payee: None,
                        legs: vec![Leg {
                            account,
                            amount,
                            statement_text: None,
                        }],
                        splits: vec![],
                        trades: vec![],
                    })
                    .collect(),
                ..History::default()
            },
            ExchangeRates::new(bank.clone()),
        )
        .await
    }

    /// Norges Bank, with yesterday's rates of EUR and SEK published.
    fn bank() -> Arc<Bank> {
        let bank = Arc::new(Bank::default());
        bank.publish("EUR", super::latest_day(), "11.70");
        bank.publish("SEK", super::latest_day(), "1.10");
        bank
    }

    fn converted(pairs: &[(&str, i64)]) -> std::collections::BTreeMap<String, i64> {
        pairs
            .iter()
            .map(|(currency, amount)| (currency.to_string(), *amount))
            .collect()
    }

    #[tokio::test]
    async fn the_overview_converts_the_net_worth_of_every_currency_at_the_latest_rate() {
        let bank = bank();
        let app = app_in_three_currencies(&bank).await;

        let in_euros: Overview = get_json(&app, "/api/overview?currency=EUR").await;
        assert_eq!(in_euros.reporting_currency, ReportingCurrency::Eur);
        // 1,000 NOK / 11.70; 100 SEK × 1.10 / 11.70; the dollars are none.
        assert_eq!(
            in_euros.converted,
            converted(&[("EUR", 300_00), ("NOK", 85_47), ("SEK", 9_40), ("USD", 0)])
        );
        let in_kroner: Overview = get_json(&app, "/api/overview").await;
        assert_eq!(in_kroner.reporting_currency, ReportingCurrency::Nok);
        assert_eq!(
            in_kroner.converted,
            converted(&[
                ("EUR", 3_510_00),
                ("NOK", 1_000_00),
                ("SEK", 110_00),
                ("USD", 0)
            ])
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_currency_whose_rate_cannot_be_fetched_is_missing_until_it_can() {
        let bank = bank();
        bank.reachable(false);
        let app = app_in_three_currencies(&bank).await;

        let offline: Overview = get_json(&app, "/api/overview?currency=EUR").await;
        assert_eq!(offline.converted, converted(&[("EUR", 300_00), ("USD", 0)]));
        assert_eq!(
            bank.requests(),
            1,
            "Norges Bank is asked only once it failed"
        );
        assert_eq!(offline.total(false).missing, ["NOK", "SEK"]);

        bank.reachable(true);
        let online: Overview = get_json(&app, "/api/overview?currency=EUR").await;
        assert_eq!(online.total(false).missing, Vec::<String>::new());
        assert_eq!(online.total(false).amount.amount, 300_00 + 85_47 + 9_40);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_currency_norges_bank_has_no_rate_for_is_missing() {
        let bank = Arc::new(Bank::default());
        bank.publish("EUR", super::latest_day(), "11.70");
        let app = app_in_three_currencies(&bank).await;

        let overview: Overview = get_json(&app, "/api/overview?currency=EUR").await;
        assert_eq!(overview.total(false).missing, ["SEK"]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_device_remembers_the_reporting_currency_switched_to() {
        let app = app_in_three_currencies(&bank()).await;
        let device = async |cookie: &str| -> Device {
            let request = Request::get(my_money_types::DEVICE_PATH)
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap();
            let response = test_app::send(&app.router, request).await;
            serde_json::from_str(&text(response).await).unwrap()
        };
        assert_eq!(
            device(&app.session).await.reporting_currency,
            ReportingCurrency::Nok
        );

        let path = my_money_types::REPORTING_CURRENCY_PATH;
        let switched = request(&app, "PUT", path, Some(&serde_json::json!("EUR"))).await;
        assert_eq!(switched.status(), StatusCode::NO_CONTENT);
        let set_cookie = switched.headers()[header::SET_COOKIE].to_str().unwrap();
        let kept = set_cookie.split(';').next().unwrap();
        assert_eq!(kept, "my_money_reporting_currency=EUR");
        let cookie = format!("{kept}; {}", app.session);
        assert_eq!(
            device(&cookie).await.reporting_currency,
            ReportingCurrency::Eur
        );

        let unknown = request(&app, "PUT", path, Some(&serde_json::json!("SEK"))).await;
        assert_eq!(unknown.status(), StatusCode::UNPROCESSABLE_ENTITY);
        app.ledger.close().await.unwrap();
    }
}
