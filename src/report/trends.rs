//! Category trends (US-52): chosen categories, each with its subcategories,
//! per month or per year from the ledger's first transaction through the
//! month or year of the device's day, in the reporting currency (US-53), each amount converted
//! at the rate of its booking date, as the report converts it (US-50). A
//! category counts as income or as spending as there. The device keeps its
//! choice in a cookie, as it keeps the reporting currency.

use axum::{
    Json,
    extract::{Query, State, rejection::JsonRejection, rejection::QueryRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use my_money_types::{
    MAX_TREND_CATEGORIES, ReportPeriod, ReportingCurrency, Trend, TrendChoice, TrendQuery,
    TrendStep, Trends,
};
use std::collections::BTreeSet;
use time::Date;

use super::{DAY_FORMAT, income_categories, top, transactions::with_subcategories};
use crate::auth;
use crate::language::Language;
use crate::ledger::Ledger;
use crate::reporting_currency::Converter;

/// The cookie that keeps the device's [`TrendChoice`].
pub const COOKIE_NAME: &str = "my_money_trend_choice";

/// The trend choice the device of `headers` keeps; none chosen if none.
pub fn choice_of_device(headers: &HeaderMap) -> TrendChoice {
    auth::cookie_value(headers, COOKIE_NAME)
        .and_then(TrendChoice::from_code)
        .unwrap_or_default()
}

/// PUT [`my_money_types::TREND_CHOICE_PATH`]: the device keeps the choice
/// sent in its cookie. `422` for more categories than are shown.
pub async fn choose(choice: Result<Json<TrendChoice>, JsonRejection>) -> Response {
    let Ok(Json(choice)) = choice else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    if choice.categories.len() > MAX_TREND_CATEGORIES {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    }
    (
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            auth::device_choice_cookie(COOKIE_NAME, &choice.code()),
        )],
    )
        .into_response()
}

/// GET [`my_money_types::TRENDS_PATH`], the categories named in the
/// device's language. `400` for a day that is none, an id that is none, or
/// more categories than are shown.
pub async fn trends(
    State(ledger): State<Ledger>,
    language: Language,
    query: Result<Query<TrendQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(through) = Date::parse(&query.through, DAY_FORMAT) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(ids) = query.ids().filter(|ids| ids.len() <= MAX_TREND_CATEGORIES) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match read(&ledger, language, &ids, query.by, through, query.currency).await {
        Ok(trends) => Json(trends).into_response(),
        Err(error) => {
            tracing::error!("Reading the trends failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// A part of a transaction in a chosen category: its amount, currency and
/// booking date.
type Part = (i64, String, String);

/// The index of the period of the day `date` (`YYYY-MM-DD`) among periods
/// `by` that start with the one of `first`.
fn index(by: TrendStep, first: &ReportPeriod, date: &str) -> Option<usize> {
    let month = |period: &ReportPeriod| match period {
        ReportPeriod::Month { month, .. } => i32::from(*month),
        _ => 1,
    };
    let at = ReportPeriod::month_of(date)?;
    let steps = match by {
        TrendStep::Month => (at.year() - first.year()) * 12 + month(&at) - month(first),
        TrendStep::Year => at.year() - first.year(),
    };
    usize::try_from(steps).ok()
}

/// The trends of the categories `ids` `by` month or year through the one
/// the day `through` is in, in `currency`.
async fn read(
    ledger: &Ledger,
    language: Language,
    ids: &[i64],
    by: TrendStep,
    through: Date,
    currency: ReportingCurrency,
) -> anyhow::Result<Trends> {
    let last = through.format(DAY_FORMAT)?;
    let first: Option<String> = sqlx::query_scalar("SELECT min(date) FROM txn")
        .fetch_one(ledger.pool())
        .await?;
    let first = first.unwrap_or_else(|| last.clone());
    let periods = by.periods(&first, &last);
    // The last month or year whole, as its transactions open (US-51).
    let last = periods.last().map_or(last, ReportPeriod::through);
    let (parent, income) = income_categories(ledger).await?;
    let names = crate::category::names(ledger, language).await?;

    // Each chosen category's parts: amount, currency and day.
    let mut chosen: Vec<(i64, Vec<Part>)> = Vec::new();
    for &id in ids {
        let Some(categories) = with_subcategories(ledger, id, false).await? else {
            continue;
        };
        let parts = sqlx::query_as(
            "SELECT split.amount, split.currency, txn.date \
             FROM split JOIN txn ON txn.id = split.txn_id \
             WHERE txn.date BETWEEN ?1 AND ?2 \
               AND split.category_id IN (SELECT value FROM json_each(?3))",
        )
        .bind(&first)
        .bind(&last)
        .bind(serde_json::to_string(&categories)?)
        .fetch_all(ledger.pool())
        .await?;
        chosen.push((id, parts));
    }

    let mut converter = Converter::new(ledger, currency);
    let currencies: BTreeSet<&str> = chosen
        .iter()
        .flat_map(|(_, parts)| parts.iter().map(|part| part.1.as_str()))
        .filter(|code| *code != currency.code())
        .collect();
    if let Ok(from) = Date::parse(&first, DAY_FORMAT) {
        let through = Date::parse(&last, DAY_FORMAT)?;
        for code in &currencies {
            converter.prefetch(code, from, through).await;
        }
    }
    let mut missing = BTreeSet::new();
    let mut trends = Vec::new();
    for (id, parts) in &chosen {
        let mut trend = Trend {
            id: *id,
            name: names
                .get(id)
                .map(|(name, _)| name.clone())
                .unwrap_or_default(),
            income: income.contains(&top(&parent, *id)),
            amounts: vec![0; periods.len()],
        };
        let sign = trend.sign();
        for (amount, code, day) in parts {
            let Some(converted) = converter
                .convert(*amount, code, Date::parse(day, DAY_FORMAT)?)
                .await
            else {
                missing.insert(code.clone());
                continue;
            };
            let at = periods
                .first()
                .and_then(|first| index(by, first, day))
                .and_then(|at| trend.amounts.get_mut(at));
            if let Some(at) = at {
                *at += sign * converted;
            }
        }
        trends.push(trend);
    }
    Ok(Trends {
        currency,
        by,
        periods,
        trends,
        missing: missing.into_iter().collect(),
    })
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::{body::Body, http::Request};
    use my_money_types::{Device, Trends};

    use super::super::tests::{app, bank, category_id, report};
    use super::*;
    use crate::test_app::{self, App, get_json, request, text};

    async fn trends(app: &App, ids: &[i64], by: &str, through: &str, currency: &str) -> Trends {
        let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
        get_json(
            app,
            &format!(
                "{}?categories={}&by={by}&through={through}&currency={currency}",
                my_money_types::TRENDS_PATH,
                ids.join(",")
            ),
        )
        .await
    }

    /// Each trend's name, whether income, and its amounts.
    fn shown(trends: &Trends) -> Vec<(&str, bool, Vec<i64>)> {
        trends
            .trends
            .iter()
            .map(|trend| (trend.name.as_str(), trend.income, trend.amounts.clone()))
            .collect()
    }

    #[tokio::test]
    async fn each_category_per_month_from_the_first_transaction_with_its_subcategories_and_side() {
        let app = app(&bank()).await;
        let ids = [
            category_id(&app, "Haushalt").await,
            category_id(&app, "Gehalt").await,
            category_id(&app, "Zinsen").await,
            category_id(&app, "Lebensmittel").await,
        ];

        let found = trends(&app, &ids, "month", "2024-04-15", "NOK").await;

        // From July 2023, the first transaction's month, through April 2024.
        assert_eq!(found.periods.len(), 10);
        assert_eq!(
            found.periods[0],
            ReportPeriod::Month {
                year: 2023,
                month: 7
            }
        );
        assert_eq!(
            found.periods[9],
            ReportPeriod::Month {
                year: 2024,
                month: 4
            }
        );
        // Spending as the amount spent, a refund lowering it; income as the
        // money in less the money out.
        let zero = |n: usize| vec![0; n];
        assert_eq!(
            shown(&found),
            [
                (
                    "Haushalt",
                    false,
                    [zero(7), vec![999_00, 965_00, 777_00]].concat()
                ),
                (
                    "Gehalt",
                    true,
                    [zero(7), vec![30_000_00, 30_000_00, 0]].concat()
                ),
                (
                    "Zinsen",
                    true,
                    [zero(6), vec![10_00, 10_00, -5_00, 0]].concat()
                ),
                (
                    "Haushalt › Lebensmittel",
                    false,
                    [zero(7), vec![999_00, 865_00, 777_00]].concat()
                ),
            ]
        );
        assert_eq!(found.missing, Vec::<String>::new());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn per_year_each_category_has_one_amount_a_year_the_last_counted_whole() {
        let app = app(&bank()).await;
        let ids = [
            category_id(&app, "Lebensmittel").await,
            category_id(&app, "Reisen").await,
        ];

        // The year asked in counts whole, as its transactions open whole.
        let found = trends(&app, &ids, "year", "2024-02-10", "NOK").await;

        assert_eq!(
            found.periods,
            [
                ReportPeriod::Year { year: 2023 },
                ReportPeriod::Year { year: 2024 }
            ]
        );
        assert_eq!(
            shown(&found),
            [
                ("Haushalt › Lebensmittel", false, vec![0, 2_641_00]),
                ("Reisen", false, vec![50_00, 0]),
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn in_euros_a_month_is_what_the_report_of_that_month_shows() {
        let app = app(&bank()).await;
        let food = category_id(&app, "Lebensmittel").await;

        let found = trends(&app, &[food], "month", "2024-03-31", "EUR").await;

        let march = report(&app, "2024-03-01", "2024-03-31", "EUR").await;
        assert_eq!(
            found.trends[0].amounts.last().copied(),
            Some(-march.spending[0].subcategories[0].total)
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_amount_whose_rate_cannot_be_fetched_is_left_out_and_its_currency_named() {
        let bank = bank();
        bank.reachable(false);
        let app = app(&bank).await;
        let food = category_id(&app, "Lebensmittel").await;

        let found = trends(&app, &[food], "month", "2024-03-31", "NOK").await;

        // Without the 10 euros of 12 March.
        assert_eq!(found.trends[0].amounts.last().copied(), Some(750_00));
        assert_eq!(found.missing, ["EUR"]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_category_no_longer_in_the_ledger_is_left_out_and_nothing_before_the_first_day() {
        let app = app(&bank()).await;
        let travel = category_id(&app, "Reisen").await;

        let found = trends(&app, &[999, travel], "month", "2023-07-31", "NOK").await;
        assert_eq!(shown(&found), [("Reisen", false, vec![50_00])]);

        let before = trends(&app, &[travel], "month", "2023-06-30", "NOK").await;
        assert_eq!(before.periods, []);
        assert_eq!(before.trends[0].amounts, Vec::<i64>::new());

        let none = trends(&app, &[], "year", "2024-04-15", "NOK").await;
        assert_eq!(none.periods.len(), 2);
        assert_eq!(none.trends, []);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn more_than_six_categories_an_id_or_a_day_that_is_none_are_refused() {
        let app = app(&bank()).await;
        for query in [
            "categories=1,2,3,4,5,6,7&by=month&through=2024-04-15",
            "categories=1,x&by=month&through=2024-04-15",
            "categories=1&by=week&through=2024-04-15",
            "categories=1&by=month&through=2024-02-30",
            "categories=1&by=month",
        ] {
            let path = format!("{}?{query}", my_money_types::TRENDS_PATH);
            let response = request(&app, "GET", &path, None).await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{query}");
        }
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_device_remembers_the_categories_chosen_and_whether_per_month_or_year() {
        let app = app(&bank()).await;
        let device = async |cookie: &str| -> Device {
            let request = Request::get(my_money_types::DEVICE_PATH)
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap();
            let response = test_app::send(&app.router, request).await;
            serde_json::from_str(&text(response).await).unwrap()
        };
        assert_eq!(
            device(&app.session).await.trend_choice,
            TrendChoice::default()
        );

        let choice = TrendChoice {
            categories: vec![3, 1],
            by: TrendStep::Year,
        };
        let path = my_money_types::TREND_CHOICE_PATH;
        let chosen = request(&app, "PUT", path, Some(&serde_json::json!(choice))).await;
        assert_eq!(chosen.status(), StatusCode::NO_CONTENT);
        let set_cookie = chosen.headers()[header::SET_COOKIE].to_str().unwrap();
        let kept = set_cookie.split(';').next().unwrap();
        assert_eq!(kept, "my_money_trend_choice=year-3.1");
        let cookie = format!("{kept}; {}", app.session);
        assert_eq!(device(&cookie).await.trend_choice, choice);

        let seven = serde_json::json!({"categories": [1, 2, 3, 4, 5, 6, 7], "by": "month"});
        let refused = request(&app, "PUT", path, Some(&seven)).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
        app.ledger.close().await.unwrap();
    }
}
