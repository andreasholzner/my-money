//! A security's page (US-60): its latest price, of whatever source, and
//! the prices the owner entered by hand, a last resort for a day no
//! document, the history or the online source has a price for (US-58,
//! US-59). The owner enters, changes and removes them there.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{PriceEntry, SecurityPage, SecurityPrice};
use time::macros::format_description;

use crate::ledger::Ledger;
use crate::price::{self, Need, Refused};

const DAY_FORMAT: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day]");

/// GET [`my_money_types::SECURITY_ROUTE`].
pub async fn page(State(ledger): State<Ledger>, Path(security_id): Path<i64>) -> Response {
    match read(&ledger, security_id).await {
        Ok(Some(page)) => Json(page).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Reading the security {security_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The page of the security `security_id`; `None` for no such security.
/// The prices missing of one still held are fetched first (US-59); a sold
/// one's page puts no security among the things to do.
async fn read(ledger: &Ledger, security_id: i64) -> anyhow::Result<Option<SecurityPage>> {
    let Some((name, currency, isin)): Option<(String, String, Option<String>)> =
        sqlx::query_as("SELECT name, currency, isin FROM security WHERE id = ?")
            .bind(security_id)
            .fetch_optional(ledger.pool())
            .await?
    else {
        return Ok(None);
    };
    let prices = price::of(ledger, &[security_id], Need::Today)
        .await?
        .remove(&security_id)
        .unwrap_or_default();
    let entered = price::entered(ledger, security_id).await?;
    let price = prices
        .on(&ledger.today().format(DAY_FORMAT)?, &currency)
        .map(SecurityPrice::from);
    Ok(Some(SecurityPage {
        id: security_id,
        name,
        currency,
        isin,
        price,
        entered,
    }))
}

/// PUT [`my_money_types::ENTERED_PRICE_ROUTE`]: enters the price of a day,
/// or changes it.
pub async fn enter(
    State(ledger): State<Ledger>,
    Path((security_id, day)): Path<(i64, String)>,
    Json(entry): Json<PriceEntry>,
) -> Response {
    let price = (entry.numerator, entry.denominator);
    match price::enter(&ledger, security_id, &day, price).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(refused)) => refusal(refused),
        Err(error) => {
            tracing::error!("Entering a price of the security {security_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// DELETE [`my_money_types::ENTERED_PRICE_ROUTE`]: removes the price of a
/// day, if one was entered.
pub async fn remove(
    State(ledger): State<Ledger>,
    Path((security_id, day)): Path<(i64, String)>,
) -> Response {
    match price::remove_entered(&ledger, security_id, &day).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(refused)) => refusal(refused),
        Err(error) => {
            tracing::error!("Removing a price of the security {security_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The answer to a price `refused`: 404 for no such security, else 422
/// with why.
fn refusal(refused: Refused) -> Response {
    match refused {
        Refused::NoSecurity => StatusCode::NOT_FOUND.into_response(),
        Refused::Problem(problem) => {
            (StatusCode::UNPROCESSABLE_ENTITY, Json(problem)).into_response()
        }
    }
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)] // prices as units and hundredths
mod tests {
    use axum::http::StatusCode;
    use my_money_types::{
        EnteredPrice, PriceProblem, PriceSource, SecurityPage, SecurityPrice, entered_price_path,
        security_path,
    };
    use serde_json::json;

    use crate::history::{
        Account, History, Price as HistoryPrice, Security, Trade, TradeKind, Transaction,
    };
    use crate::test_app::{self, App, get_json, request, text};

    const UNIT: i64 = 1_000_000;

    /// A depot holding 10 units of Fonds A, priced by the history on
    /// 31.12.2024.
    fn history() -> History {
        History {
            accounts: vec![Account {
                name: "DiBa Depot".into(),
                currency: "EUR".into(),
                bank: Some("ING".into()),
                closed: false,
                depot: true,
                loan: false,
                number: None,
                iban: None,
            }],
            categories: vec![],
            securities: vec![Security {
                name: "Fonds A".into(),
                symbol: None,
                currency: "EUR".into(),
            }],
            prices: vec![HistoryPrice {
                security: 0,
                date: "2024-12-31".into(),
                currency: "EUR".into(),
                numerator: 12_50,
                denominator: 100,
            }],
            transactions: vec![Transaction {
                date: "2024-03-01".into(),
                payee: None,
                legs: vec![],
                splits: vec![],
                trades: vec![Trade {
                    depot: 0,
                    security: 0,
                    kind: TradeKind::Buy,
                    units: 10 * UNIT,
                    amount: 100_00,
                    currency: "EUR".into(),
                }],
                opening: false,
            }],
        }
    }

    async fn app() -> (App, i64) {
        let app = test_app::app(&history()).await;
        let id = sqlx::query_scalar("SELECT id FROM security WHERE name = 'Fonds A'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        (app, id)
    }

    async fn enter(app: &App, id: i64, day: &str, price: (i64, i64)) -> StatusCode {
        let entry = json!({ "numerator": price.0, "denominator": price.1 });
        request(app, "PUT", &entered_price_path(id, day), Some(&entry))
            .await
            .status()
    }

    fn entered(day: &str, numerator: i64, counts: bool) -> EnteredPrice {
        EnteredPrice {
            day: day.into(),
            numerator,
            denominator: 100,
            counts,
        }
    }

    #[tokio::test]
    async fn a_price_entered_by_hand_is_the_latest_and_shows_it_was_entered_by_hand() {
        let (app, id) = app().await;

        assert_eq!(
            enter(&app, id, "2025-03-31", (14_00, 100)).await,
            StatusCode::NO_CONTENT
        );

        let page: SecurityPage = get_json(&app, &security_path(id)).await;
        assert_eq!(
            page,
            SecurityPage {
                id,
                name: "Fonds A".into(),
                currency: "EUR".into(),
                isin: None,
                price: Some(SecurityPrice {
                    day: "2025-03-31".into(),
                    currency: "EUR".into(),
                    numerator: 14_00,
                    denominator: 100,
                    source: PriceSource::Entered,
                }),
                entered: vec![entered("2025-03-31", 14_00, true)],
            }
        );
        let table: my_money_types::Securities = get_json(&app, "/api/securities").await;
        let row = &table.depots[0].securities[0];
        assert_eq!(row.price, page.price);
        assert_eq!(row.value, Some(140_00));
    }

    #[tokio::test]
    async fn a_price_entered_by_hand_is_changed_and_removed() {
        let (app, id) = app().await;
        enter(&app, id, "2025-03-31", (14_00, 100)).await;
        enter(&app, id, "2025-02-28", (13_00, 100)).await;

        assert_eq!(
            enter(&app, id, "2025-03-31", (14_50, 100)).await,
            StatusCode::NO_CONTENT
        );
        let page: SecurityPage = get_json(&app, &security_path(id)).await;
        assert_eq!(
            page.entered,
            [
                entered("2025-03-31", 14_50, true),
                entered("2025-02-28", 13_00, true),
            ]
        );

        let removed = request(&app, "DELETE", &entered_price_path(id, "2025-03-31"), None).await;
        assert_eq!(removed.status(), StatusCode::NO_CONTENT);
        let page: SecurityPage = get_json(&app, &security_path(id)).await;
        assert_eq!(page.entered, [entered("2025-02-28", 13_00, true)]);
        assert_eq!(page.price.map(|price| price.day), Some("2025-02-28".into()));
    }

    #[tokio::test]
    async fn a_price_entered_for_a_day_another_source_has_one_for_does_not_count() {
        let (app, id) = app().await;

        enter(&app, id, "2024-12-31", (99_00, 100)).await;

        let page: SecurityPage = get_json(&app, &security_path(id)).await;
        assert_eq!(page.entered, [entered("2024-12-31", 99_00, false)]);
        let price = page.price.unwrap();
        assert_eq!(
            (price.numerator, price.source),
            (12_50, PriceSource::History)
        );
    }

    #[tokio::test]
    async fn a_price_refused_is_answered_with_why() {
        let (app, id) = app().await;

        for (day, price, problem) in [
            ("2025-03-31", (0, 100), PriceProblem::NotPositive),
            ("2026-12-31", (5, 1), PriceProblem::NoDay),
        ] {
            let entry = json!({ "numerator": price.0, "denominator": price.1 });
            let response = request(&app, "PUT", &entered_price_path(id, day), Some(&entry)).await;
            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY, "{day}");
            let said: PriceProblem = serde_json::from_str(&text(response).await).unwrap();
            assert_eq!(said, problem, "{day}");
        }
        let page: SecurityPage = get_json(&app, &security_path(id)).await;
        assert_eq!(page.entered, []);
    }

    #[tokio::test]
    async fn only_a_security_held_has_its_prices_fetched_for_its_page() {
        let mut sold = history();
        let mut sale = sold.transactions[0].clone();
        sale.date = "2024-09-02".into();
        sale.trades[0].kind = TradeKind::Sell;
        sale.trades[0].units = -10 * UNIT;
        sale.trades[0].amount = -110_00;
        sold.transactions.push(sale);
        for (history, listed) in [(sold, 0), (history(), 1)] {
            let app = test_app::app(&history).await;
            let id: i64 = sqlx::query_scalar("SELECT id FROM security")
                .fetch_one(app.ledger.pool())
                .await
                .unwrap();

            let page: SecurityPage = get_json(&app, &security_path(id)).await;

            assert_eq!(page.price.map(|price| price.day), Some("2024-12-31".into()));
            // Without an ISIN, a look at its prices lists it among the
            // things to do.
            let not_fetched = crate::price::not_fetched(&app.ledger).await.unwrap();
            assert_eq!(not_fetched.len(), listed);
        }
    }

    #[tokio::test]
    async fn no_security_has_no_page_and_takes_no_price() {
        let (app, id) = app().await;

        let missing = id + 1;
        assert_eq!(
            request(&app, "GET", &security_path(missing), None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            enter(&app, missing, "2025-03-31", (1, 1)).await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(
                &app,
                "DELETE",
                &entered_price_path(missing, "2025-03-31"),
                None
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );
    }
}
