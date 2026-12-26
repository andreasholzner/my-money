//! The report of income and spending per category (US-50): over a period,
//! in the reporting currency (US-53), each amount converted at the rate of
//! its own booking date.
//!
//! What counts: every part of a transaction in a category (US-42), a
//! proposed one (US-39) included; and the legs of transactions without a
//! category, on a line of their own. A transfer counts on neither side:
//! matched, joined, open (US-48), the history's, or a leg derived on an
//! account without imported statements (US-80); nor do legs proposed as a
//! transfer (US-47), which are only counted. An opening balance and a trade
//! are no income or spending either.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{CategoryTotal, ReportQuery, ReportingCurrency, SpendingReport};
use time::{Date, macros::format_description};

use crate::language::Language;
use crate::ledger::Ledger;
use crate::reporting_currency::Converter;
use crate::split::PROPOSED;
use crate::transfer::{INCOME_OR_SPENDING, PROPOSED_TRANSFER};

mod transactions;
pub use transactions::transactions;
mod trends;
pub use trends::{choice_of_device as trend_choice_of_device, choose as choose_trends, trends};

const DAY_FORMAT: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day]");

/// GET [`my_money_types::SPENDING_REPORT_PATH`]: the report over the days of
/// a [`ReportQuery`], its categories named in the device's language. `400`
/// for days that are none, or a last before the first.
pub async fn spending(
    State(ledger): State<Ledger>,
    language: Language,
    query: Result<Query<ReportQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some((from, through)) = days(&query.from, &query.through) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match read(&ledger, language, from, through, query.currency).await {
        Ok(report) => Json(report).into_response(),
        Err(error) => {
            tracing::error!("Reading the report failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The days `from` through `through`, `YYYY-MM-DD`; `None` for days that
/// are none, or a last before the first.
fn days(from: &str, through: &str) -> Option<(Date, Date)> {
    let from = Date::parse(from, DAY_FORMAT).ok()?;
    let through = Date::parse(through, DAY_FORMAT).ok()?;
    (from <= through).then_some((from, through))
}

/// The top category of `id`, following `parent` up; at most as many steps
/// as there are categories, a loop or not.
pub(super) fn top(parent: &HashMap<i64, Option<i64>>, mut id: i64) -> i64 {
    for _ in 0..=parent.len() {
        match parent.get(&id) {
            Some(Some(up)) => id = *up,
            _ => break,
        }
    }
    id
}

/// The top categories that count as income, with everything under them:
/// those most of whose parts, in `parts` (a category and an amount each),
/// bring money in. The others count as spending. The beancount export (US-9)
/// files them so too.
pub(crate) fn income_tops(
    parent: &HashMap<i64, Option<i64>>,
    parts: impl IntoIterator<Item = (i64, i64)>,
) -> HashSet<i64> {
    let mut leaning: HashMap<i64, i64> = HashMap::new();
    for (category, amount) in parts {
        *leaning.entry(top(parent, category)).or_default() += amount.signum();
    }
    leaning
        .into_iter()
        .filter(|(_, leaning)| *leaning > 0)
        .map(|(category, _)| category)
        .collect()
}

/// The legs of a transaction without a category that count: neither in a
/// transfer nor proposed as one, nor derived, an opening balance, on a depot
/// or of a trade; `?1` and `?2` bind the first and last day. Of each, what
/// `select` names.
fn without_category(select: &str) -> String {
    format!(
        "SELECT {select} \
     FROM leg JOIN txn ON txn.id = leg.txn_id JOIN account ON account.id = leg.account_id \
     WHERE coalesce(leg.date, txn.date) BETWEEN ?1 AND ?2 \
       AND leg.status IN {INCOME_OR_SPENDING} \
       AND leg.source NOT IN ('opening', 'derived') \
       AND NOT account.depot \
       AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id) \
       AND NOT EXISTS (SELECT 1 FROM split WHERE split.txn_id = txn.id)"
    )
}

/// Each category's parent, and the top categories that count as income
/// ([`income_tops`]), decided over all of the ledger's parts.
pub(super) async fn income_categories(
    ledger: &Ledger,
) -> anyhow::Result<(HashMap<i64, Option<i64>>, HashSet<i64>)> {
    let parent: HashMap<i64, Option<i64>> = sqlx::query_as("SELECT id, parent_id FROM category")
        .fetch_all(ledger.pool())
        .await?
        .into_iter()
        .collect();
    // A category the app only proposes is not decided yet, as in the export.
    let all_parts: Vec<(i64, i64)> = sqlx::query_as(&format!(
        "SELECT category_id, amount FROM split WHERE NOT ifnull({PROPOSED}, 0)"
    ))
    .fetch_all(ledger.pool())
    .await?;
    let income = income_tops(&parent, all_parts);
    Ok((parent, income))
}

/// The report over the days `from` through `through`, in `currency`.
pub async fn read(
    ledger: &Ledger,
    language: Language,
    from: Date,
    through: Date,
    currency: ReportingCurrency,
) -> anyhow::Result<SpendingReport> {
    let (first, last) = (from.format(DAY_FORMAT)?, through.format(DAY_FORMAT)?);
    let categories: Vec<(i64, Option<i64>, String, String)> =
        sqlx::query_as("SELECT id, parent_id, name_de, name_no FROM category")
            .fetch_all(ledger.pool())
            .await?;
    let (_, income) = income_categories(ledger).await?;

    // Every part in the period: its category, whether only proposed, its
    // amount, currency and day.
    let parts: Vec<(i64, bool, i64, String, String)> = sqlx::query_as(&format!(
        "SELECT split.category_id, {PROPOSED}, split.amount, split.currency, txn.date \
         FROM split JOIN txn ON txn.id = split.txn_id \
         WHERE txn.date BETWEEN ?1 AND ?2"
    ))
    .bind(&first)
    .bind(&last)
    .fetch_all(ledger.pool())
    .await?;
    let without: Vec<(i64, String, String)> = sqlx::query_as(&without_category(
        "leg.amount, account.currency, coalesce(leg.date, txn.date)",
    ))
    .bind(&first)
    .bind(&last)
    .fetch_all(ledger.pool())
    .await?;
    let proposed_transfers: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE {PROPOSED_TRANSFER} AND coalesce(leg.date, txn.date) BETWEEN ?1 AND ?2",
    ))
    .bind(&first)
    .bind(&last)
    .fetch_one(ledger.pool())
    .await?;

    let mut converter = Converter::new(ledger, currency);
    let currencies: BTreeSet<&str> = parts
        .iter()
        .map(|part| part.3.as_str())
        .chain(without.iter().map(|leg| leg.1.as_str()))
        .filter(|code| *code != currency.code())
        .collect();
    for code in &currencies {
        converter.prefetch(code, from, through).await;
    }
    let mut missing = BTreeSet::new();
    // Each category's own total and how much of it is only proposed.
    let mut own: HashMap<i64, (i64, i64)> = HashMap::new();
    for (category, proposed, amount, code, day) in &parts {
        let Some(amount) = converter
            .convert(*amount, code, Date::parse(day, DAY_FORMAT)?)
            .await
        else {
            missing.insert(code.clone());
            continue;
        };
        let entry = own.entry(*category).or_default();
        entry.0 += amount;
        if *proposed {
            entry.1 += amount;
        }
    }
    let (mut without_in, mut without_out) = (0, 0);
    for (amount, code, day) in &without {
        let Some(amount) = converter
            .convert(*amount, code, Date::parse(day, DAY_FORMAT)?)
            .await
        else {
            missing.insert(code.clone());
            continue;
        };
        if amount > 0 {
            without_in += amount;
        } else {
            without_out += amount;
        }
    }

    let mut children: BTreeMap<Option<i64>, Vec<(i64, String)>> = BTreeMap::new();
    for (id, parent, name_de, name_no) in categories {
        let name = match language {
            Language::German => name_de,
            Language::Norwegian => name_no,
        };
        children.entry(parent).or_default().push((id, name));
    }
    let (mut income_side, mut spending_side) = (Vec::new(), Vec::new());
    for total in totals(&children, &own, None, 0) {
        if income.contains(&total.id) {
            income_side.push(total);
        } else {
            spending_side.push(total);
        }
    }
    Ok(SpendingReport {
        currency,
        income: income_side,
        spending: spending_side,
        without_category_in: without_in,
        without_category_out: without_out,
        proposed_transfers: proposed_transfers as u64,
        missing: missing.into_iter().collect(),
    })
}

/// The totals of the categories under `parent`, each with its own, those
/// with nothing in the period left out, the largest first, then by name.
fn totals(
    children: &BTreeMap<Option<i64>, Vec<(i64, String)>>,
    own: &HashMap<i64, (i64, i64)>,
    parent: Option<i64>,
    depth: usize,
) -> Vec<CategoryTotal> {
    // Deeper than there are categories only in a loop.
    if depth > children.values().map(Vec::len).sum::<usize>() {
        return Vec::new();
    }
    let mut totals: Vec<(bool, CategoryTotal)> = children
        .get(&parent)
        .into_iter()
        .flatten()
        .map(|(id, name)| {
            let subcategories = totals(children, own, Some(*id), depth + 1);
            let own = own.get(id).copied();
            let total = CategoryTotal {
                id: *id,
                name: name.clone(),
                total: own.map_or(0, |own| own.0)
                    + subcategories.iter().map(|c| c.total).sum::<i64>(),
                proposed: own.map_or(0, |own| own.1)
                    + subcategories.iter().map(|c| c.proposed).sum::<i64>(),
                subcategories,
            };
            (own.is_some() || !total.subcategories.is_empty(), total)
        })
        .collect();
    totals.retain(|(any, _)| *any);
    let mut totals: Vec<CategoryTotal> = totals.into_iter().map(|(_, total)| total).collect();
    totals.sort_by_cached_key(|total| {
        (
            std::cmp::Reverse(total.total.unsigned_abs()),
            total.name.to_lowercase(),
        )
    });
    totals
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use std::sync::Arc;

    use my_money_types::{CategoryTotal, ReportTransactions, SpendingReport};
    use time::macros::date;

    use crate::exchange_rate::{ExchangeRates, tests::Bank};
    use crate::history::{Account, Category, History, Leg, Split, Transaction};
    use crate::test_app::{self, App, get_json};

    const HAUSHALT: usize = 0;
    const LEBENSMITTEL: usize = 1;
    const OBST: usize = 2;
    const GEHALT: usize = 3;
    const REISEN: usize = 4;
    const ZINSEN: usize = 5;

    const BRUKSKONTO: usize = 0;
    const N26: usize = 1;
    const SPARKONTO: usize = 2;

    fn account(name: &str, currency: &str) -> Account {
        Account {
            name: name.into(),
            currency: currency.into(),
            bank: None,
            closed: false,
            depot: false,
            loan: false,
            number: None,
            iban: None,
        }
    }

    fn category(name: &str, parent: Option<usize>) -> Category {
        Category {
            name_de: name.into(),
            name_no: format!("{name} (no)"),
            parent,
        }
    }

    /// A transaction on `account` of `amount`, split into `parts`, each a
    /// category and its amount, in the account's `currency`.
    fn txn(
        date: &str,
        account: usize,
        currency: &str,
        amount: i64,
        parts: &[(usize, i64)],
    ) -> Transaction {
        Transaction {
            date: date.into(),
            payee: None,
            legs: vec![Leg {
                account,
                amount,
                statement_text: None,
            }],
            splits: parts
                .iter()
                .map(|&(category, amount)| Split {
                    category,
                    amount,
                    currency: currency.into(),
                })
                .collect(),
            trades: Vec::new(),
            opening: false,
        }
    }

    /// A history with March 2024 in it: a salary, groceries in a category
    /// under a category, fruit a level deeper, a purchase split between two
    /// categories, a refund, groceries paid in euros, money in and out
    /// without a category, and a transfer between two accounts.
    pub(super) fn history() -> History {
        let nok =
            |date, amount, parts: &[(usize, i64)]| txn(date, BRUKSKONTO, "NOK", amount, parts);
        let mut transfer = nok("2024-03-20", -1_000_00, &[]);
        transfer.legs.push(Leg {
            account: SPARKONTO,
            amount: 1_000_00,
            statement_text: None,
        });
        History {
            accounts: vec![
                account("Brukskonto", "NOK"),
                account("N26 Konto", "EUR"),
                account("Sparkonto", "NOK"),
            ],
            categories: vec![
                category("Haushalt", None),
                category("Lebensmittel", Some(HAUSHALT)),
                category("Obst", Some(LEBENSMITTEL)),
                category("Gehalt", None),
                category("Reisen", None),
                category("Zinsen", None),
            ],
            transactions: vec![
                nok("2023-07-01", -50_00, &[(REISEN, -50_00)]),
                nok("2024-02-01", 30_000_00, &[(GEHALT, 30_000_00)]),
                nok("2024-02-29", -999_00, &[(LEBENSMITTEL, -999_00)]),
                nok("2024-01-31", 10_00, &[(ZINSEN, 10_00)]),
                nok("2024-02-29", 10_00, &[(ZINSEN, 10_00)]),
                nok("2024-03-31", -5_00, &[(ZINSEN, -5_00)]),
                nok("2024-03-01", 30_000_00, &[(GEHALT, 30_000_00)]),
                nok("2024-03-05", -500_00, &[(LEBENSMITTEL, -500_00)]),
                nok("2024-03-06", -100_00, &[(OBST, -100_00)]),
                nok(
                    "2024-03-07",
                    -300_00,
                    &[(LEBENSMITTEL, -200_00), (HAUSHALT, -100_00)],
                ),
                nok("2024-03-10", 50_00, &[(LEBENSMITTEL, 50_00)]),
                txn("2024-03-12", N26, "EUR", -10_00, &[(LEBENSMITTEL, -10_00)]),
                nok("2024-03-15", 200_00, &[]),
                // The savings account's opening balance in KMyMoney.
                Transaction {
                    opening: true,
                    ..txn("2024-03-02", SPARKONTO, "NOK", 5_000_00, &[])
                },
                nok("2024-03-16", -80_00, &[]),
                transfer,
                nok("2024-04-01", -777_00, &[(LEBENSMITTEL, -777_00)]),
            ],
            ..History::default()
        }
    }

    /// Norges Bank, with euros at 11 kroner from 1 March 2024 and at 11.50
    /// from the 12th.
    pub(super) fn bank() -> Arc<Bank> {
        let bank = Arc::new(Bank::default());
        bank.publish("EUR", date!(2024 - 03 - 01), "11.00");
        bank.publish("EUR", date!(2024 - 03 - 12), "11.50");
        bank
    }

    /// The app over [`history`], brought in step as the server is when it
    /// starts, which gives the transfer's legs their status.
    pub(super) async fn app(bank: &Arc<Bank>) -> App {
        let app = test_app::app_with_rates(&history(), ExchangeRates::new(bank.clone())).await;
        app.ledger.change(async |_| Ok(())).await.unwrap();
        app
    }

    pub(super) async fn report(
        app: &App,
        from: &str,
        through: &str,
        currency: &str,
    ) -> SpendingReport {
        get_json(
            app,
            &format!(
                "{}?from={from}&through={through}&currency={currency}",
                my_money_types::SPENDING_REPORT_PATH
            ),
        )
        .await
    }

    fn total(name: &str, total: i64, subcategories: Vec<CategoryTotal>) -> CategoryTotal {
        CategoryTotal {
            id: 0,
            name: name.into(),
            total,
            proposed: 0,
            subcategories,
        }
    }

    /// The report's categories without their ids, which the ledger gives.
    fn without_ids(mut categories: Vec<CategoryTotal>) -> Vec<CategoryTotal> {
        for category in &mut categories {
            category.id = 0;
            category.subcategories = without_ids(std::mem::take(&mut category.subcategories));
        }
        categories
    }

    #[tokio::test]
    async fn a_categorys_total_holds_its_subcategories_at_every_level_and_a_refund_lowers_it() {
        let bank = bank();
        let app = app(&bank).await;

        let march = report(&app, "2024-03-01", "2024-03-31", "NOK").await;

        assert_eq!(
            without_ids(march.income),
            [
                total("Gehalt", 30_000_00, vec![]),
                total("Zinsen", -5_00, vec![])
            ]
        );
        // Lebensmittel: -500 - 200 + 50 and 10 euros at 11.50; Obst under it.
        assert_eq!(
            without_ids(march.spending),
            [total(
                "Haushalt",
                -965_00,
                vec![total(
                    "Lebensmittel",
                    -865_00,
                    vec![total("Obst", -100_00, vec![])]
                )]
            )]
        );
        // The transfer counts on neither side.
        assert_eq!(march.without_category_in, 200_00);
        assert_eq!(march.without_category_out, -80_00);
        assert_eq!(march.proposed_transfers, 0);
        assert_eq!(march.missing, Vec::<String>::new());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_category_most_of_whose_parts_bring_money_in_is_income_even_in_a_period_it_lost() {
        let app = app(&bank()).await;

        let march = report(&app, "2024-03-01", "2024-03-31", "NOK").await;

        // Zinsen brought money in twice before, so its charge is income's.
        let zinsen = march.income.iter().find(|c| c.name == "Zinsen").unwrap();
        assert_eq!(zinsen.total, -5_00);
        assert!(march.spending.iter().all(|c| c.name != "Zinsen"));
        assert_eq!(march.total_income(), 30_000_00 - 5_00 + 200_00);
        assert_eq!(march.total_spending(), 965_00 + 80_00);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn every_amount_is_converted_at_the_rate_of_its_own_day_asked_once_for_the_period() {
        let bank = bank();
        let app = app(&bank).await;

        let march = report(&app, "2024-03-01", "2024-03-31", "EUR").await;

        // At 11 kroner a euro until the 11th, at 11.50 from the 12th.
        assert_eq!(
            without_ids(march.income),
            [
                total("Gehalt", 2_727_27, vec![]),
                total("Zinsen", -43, vec![])
            ]
        );
        // -500, -200 and +50 kroner at 11, the 10 euros as they are.
        assert_eq!(
            without_ids(march.spending),
            [total(
                "Haushalt",
                -87_26,
                vec![total(
                    "Lebensmittel",
                    -78_17,
                    vec![total("Obst", -9_09, vec![])]
                )]
            )]
        );
        assert_eq!(march.without_category_in, 17_39);
        assert_eq!(march.without_category_out, -6_96);
        assert_eq!(bank.requests(), 1, "one request for the month's rates");

        report(&app, "2024-03-01", "2024-03-31", "EUR").await;
        assert_eq!(bank.requests(), 1, "the rates are kept");
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_amount_whose_rate_cannot_be_fetched_is_left_out_and_its_currency_named() {
        let bank = bank();
        bank.reachable(false);
        let app = app(&bank).await;

        let march = report(&app, "2024-03-01", "2024-03-31", "NOK").await;

        // Without the 10 euros.
        let haushalt = &march.spending[0];
        assert_eq!(haushalt.total, -850_00);
        assert_eq!(march.missing, ["EUR"]);
        assert_eq!(march.total_income(), 30_000_00 - 5_00 + 200_00);
        assert_eq!(
            bank.requests(),
            1,
            "Norges Bank is asked only once it failed"
        );

        bank.reachable(true);
        let march = report(&app, "2024-03-01", "2024-03-31", "NOK").await;
        assert_eq!(march.spending[0].total, -965_00);
        assert_eq!(march.missing, Vec::<String>::new());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn days_that_are_none_or_a_last_before_the_first_are_refused() {
        let app = app(&bank()).await;
        for query in [
            "from=2024-03-01&through=2024-02-29",
            "from=2024-02-30&through=2024-03-31",
            "from=März&through=2024-03-31",
            "through=2024-03-31",
        ] {
            let path = format!("{}?{query}", my_money_types::SPENDING_REPORT_PATH);
            let response = test_app::request(&app, "GET", &path, None).await;
            assert_eq!(
                response.status(),
                axum::http::StatusCode::BAD_REQUEST,
                "{query}"
            );
        }
        app.ledger.close().await.unwrap();
    }

    /// The transactions behind the total `of`, a query's end, over the
    /// days `from` through `through` in `currency`.
    async fn transactions(
        app: &App,
        from: &str,
        through: &str,
        currency: &str,
        of: &str,
    ) -> ReportTransactions {
        get_json(
            app,
            &format!(
                "{}?from={from}&through={through}&currency={currency}{of}",
                my_money_types::REPORT_TRANSACTIONS_PATH
            ),
        )
        .await
    }

    /// The id of the category of the German name `name_de`.
    pub(super) async fn category_id(app: &App, name_de: &str) -> i64 {
        sqlx::query_scalar("SELECT id FROM category WHERE name_de = ?")
            .bind(name_de)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap()
    }

    /// A line's date, category, amount in its account's currency and in the
    /// reporting currency.
    type Shown<'a> = (&'a str, Option<&'a str>, i64, &'a str, Option<i64>);

    /// Each line as [`Shown`].
    fn shown(lines: &ReportTransactions) -> Vec<Shown<'_>> {
        lines
            .lines
            .iter()
            .map(|line| {
                (
                    line.date.as_str(),
                    line.category.as_deref(),
                    line.amount,
                    line.currency.as_str(),
                    line.converted,
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn a_categorys_transactions_hold_its_subcategories_and_of_a_split_only_its_parts_in_it() {
        let app = app(&bank()).await;
        let haushalt = category_id(&app, "Haushalt").await;

        let march = transactions(
            &app,
            "2024-03-01",
            "2024-03-31",
            "NOK",
            &format!("&category={haushalt}"),
        )
        .await;

        let food = Some("Haushalt › Lebensmittel");
        assert_eq!(
            shown(&march),
            [
                ("2024-03-12", food, -10_00, "EUR", Some(-115_00)),
                ("2024-03-10", food, 50_00, "NOK", Some(50_00)),
                ("2024-03-07", food, -200_00, "NOK", Some(-200_00)),
                (
                    "2024-03-07",
                    Some("Haushalt"),
                    -100_00,
                    "NOK",
                    Some(-100_00)
                ),
                (
                    "2024-03-06",
                    Some("Haushalt › Lebensmittel › Obst"),
                    -100_00,
                    "NOK",
                    Some(-100_00)
                ),
                ("2024-03-05", food, -500_00, "NOK", Some(-500_00)),
            ]
        );
        let report = report(&app, "2024-03-01", "2024-03-31", "NOK").await;
        assert_eq!(march.total, report.spending[0].total);
        let n26 = &march.lines[0];
        assert_eq!(n26.account_name, "N26 Konto");
        assert_eq!(n26.transaction_amount, -10_00);
        let split = &march.lines[2];
        assert_eq!(split.transaction_amount, -300_00);
        assert_eq!(split.splits.len(), 2);
        assert_eq!(split.row_id, march.lines[3].row_id);
        assert!(split.may.split && !split.may.category);
        assert!(march.lines[1].may.category);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_transactions_without_a_category_are_those_of_each_side_transfers_left_out() {
        let app = app(&bank()).await;
        let without = async |direction: &str| {
            transactions(
                &app,
                "2024-03-01",
                "2024-03-31",
                "NOK",
                &format!("&direction={direction}"),
            )
            .await
        };

        let (money_in, money_out) = (without("in").await, without("out").await);

        // Neither the transfer nor the savings account's opening balance.
        assert_eq!(
            shown(&money_in),
            [("2024-03-15", None, 200_00, "NOK", Some(200_00))]
        );
        assert_eq!(
            shown(&money_out),
            [("2024-03-16", None, -80_00, "NOK", Some(-80_00))]
        );
        let report = report(&app, "2024-03-01", "2024-03-31", "NOK").await;
        assert_eq!(money_in.total, report.without_category_in);
        assert_eq!(money_out.total, report.without_category_out);
        assert_eq!(money_in.lines[0].account_name, "Brukskonto");
        assert!(money_in.lines[0].may.category);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_categorys_own_transactions_leave_out_those_of_its_subcategories() {
        let app = app(&bank()).await;
        let haushalt = category_id(&app, "Haushalt").await;

        let own = transactions(
            &app,
            "2024-03-01",
            "2024-03-31",
            "NOK",
            &format!("&category={haushalt}&own=true"),
        )
        .await;

        assert_eq!(
            shown(&own),
            [(
                "2024-03-07",
                Some("Haushalt"),
                -100_00,
                "NOK",
                Some(-100_00)
            )]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn in_euros_the_lines_add_up_to_the_reports_number_each_at_its_own_days_rate() {
        let app = app(&bank()).await;
        let food = category_id(&app, "Lebensmittel").await;
        let of = format!("&category={food}");

        let march = transactions(&app, "2024-03-01", "2024-03-31", "EUR", &of).await;

        let converted: Vec<Option<i64>> = march.lines.iter().map(|l| l.converted).collect();
        // -500, -200, +50 kroner at 11 to the euro; the 10 euros as they are.
        assert_eq!(
            converted,
            [
                Some(-10_00),
                Some(4_55),
                Some(-18_18),
                Some(-9_09),
                Some(-45_45)
            ]
        );
        let report = report(&app, "2024-03-01", "2024-03-31", "EUR").await;
        assert_eq!(march.total, report.spending[0].subcategories[0].total);
        assert_eq!(march.currency, my_money_types::ReportingCurrency::Eur);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_line_whose_rate_cannot_be_fetched_is_shown_but_left_out_of_the_total() {
        let bank = bank();
        bank.reachable(false);
        let app = app(&bank).await;
        let food = category_id(&app, "Lebensmittel").await;

        let march = transactions(
            &app,
            "2024-03-01",
            "2024-03-31",
            "NOK",
            &format!("&category={food}"),
        )
        .await;

        assert_eq!(march.lines.len(), 5);
        assert_eq!(march.lines[0].converted, None);
        assert_eq!(march.missing, ["EUR"]);
        assert_eq!(march.total, -500_00 - 200_00 + 50_00 - 100_00);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_total_no_report_has_is_refused_and_no_such_category_not_found() {
        let app = app(&bank()).await;
        let path = |query: &str| {
            format!(
                "{}?from=2024-03-01&through=2024-03-31&{query}",
                my_money_types::REPORT_TRANSACTIONS_PATH
            )
        };
        for (query, status) in [
            ("category=1&direction=in", 400),
            ("own=true", 400),
            ("currency=NOK", 400),
            ("category=März", 400),
            ("category=999", 404),
        ] {
            let response = test_app::request(&app, "GET", &path(query), None).await;
            assert_eq!(response.status().as_u16(), status, "{query}");
        }
        let response = test_app::request(
            &app,
            "GET",
            &format!(
                "{}?from=2024-03-31&through=2024-03-01",
                my_money_types::REPORT_TRANSACTIONS_PATH
            ),
            None,
        )
        .await;
        assert_eq!(response.status().as_u16(), 400);
        app.ledger.close().await.unwrap();
    }

    mod imported {
        use super::*;
        use crate::test_app::{changed_all, sample};

        /// A transaction of the history on the DNB current account to
        /// `payee` in `category`.
        fn earlier(date: &str, payee: &str, amount: i64, category: usize) -> Transaction {
            Transaction {
                payee: Some(payee.into()),
                ..txn(date, 0, "NOK", amount, &[(category, amount)])
            }
        }

        /// The DNB current account's statement of January 2025 imported,
        /// Ishavskraft's bill then categorized automatically and Jula's only
        /// proposed (US-38, US-39), and its 10,000 kroner out on the 17th
        /// proposed as a transfer to two savings accounts, as both had
        /// 10,000 kroner in (US-47).
        async fn app() -> App {
            let mut accounts = test_app::accounts();
            accounts.push(test_app::account(
                "DNB Sparekonto",
                "DNB",
                Some("1234.60.33334"),
            ));
            let app = test_app::app(&History {
                accounts,
                categories: vec![
                    category("Strom", None),
                    category("Lebensmittel", None),
                    category("Sonstiges", None),
                ],
                transactions: vec![
                    earlier("2024-10-31", "Ishavskraft AS", -390_00, 0),
                    earlier("2024-11-29", "Ishavskraft AS", -410_00, 0),
                    earlier("2024-11-30", "Jula Tromsø AS", -99_00, 1),
                    // Sonstiges: as much money in as out, so spending; the
                    // salary of January is only proposed in it.
                    earlier("2024-12-02", "Irgendwer", -10_00, 2),
                    earlier("2024-12-24", "Eksempel Arbeid AS", 100_00, 2),
                ],
                ..History::default()
            })
            .await;
            let savings = changed_all(
                "dnb-sparekonto",
                &[
                    ("22.07.25  22.07.25", "18.01.25  18.01.25"),
                    ("170.000,00", " 10.000,00"),
                    ("120.000,00", " 20.000,00"),
                    ("152.250,00", " 92.250,00"),
                ],
            );
            let pluss = changed_all(
                "dnb-savings",
                &[
                    ("31.03.25  01.04.25", "19.01.25  19.01.25"),
                    ("50.000,00", "10.000,00"),
                    ("152.250,00", "112.250,00"),
                ],
            );
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings),
                    ("pluss.pdf", &pluss),
                ],
            )
            .await;
            app
        }

        #[tokio::test]
        async fn a_proposed_category_counts_and_shows_how_much_is_only_proposed() {
            let app = app().await;

            let january = report(&app, "2025-01-01", "2025-01-31", "NOK").await;

            let strom = january.spending.iter().find(|c| c.name == "Strom").unwrap();
            assert_eq!((strom.total, strom.proposed), (-472_91, 0));
            let food = january
                .spending
                .iter()
                .find(|c| c.name == "Lebensmittel")
                .unwrap();
            assert_eq!((food.total, food.proposed), (-209_70, -209_70));
            app.ledger.close().await.unwrap();
        }

        #[tokio::test]
        async fn a_proposed_category_is_marked_and_set_on_its_row_moves_to_the_other_category() {
            let app = app().await;
            let (food, power) = (
                category_id(&app, "Lebensmittel").await,
                category_id(&app, "Strom").await,
            );
            let of = |category: i64| format!("&category={category}");

            let january = transactions(&app, "2025-01-01", "2025-01-31", "NOK", &of(food)).await;
            let jula = &january.lines[0];
            assert_eq!(jula.payee.as_deref(), Some("Jula Tromsø AS"));
            assert_eq!(jula.category_guess, Some(my_money_types::Guess::Proposed));
            assert_eq!(jula.account_name, "DNB brukskonto");

            test_app::set_category(&app, jula.row_id, "Strom").await;

            let food_after = transactions(&app, "2025-01-01", "2025-01-31", "NOK", &of(food)).await;
            let power_after =
                transactions(&app, "2025-01-01", "2025-01-31", "NOK", &of(power)).await;
            assert_eq!(food_after.total, january.total - jula.amount);
            let moved = power_after
                .lines
                .iter()
                .find(|line| line.row_id == jula.row_id)
                .expect("Jula's transaction in Strom");
            assert_eq!(moved.category_guess, None);
            let report = report(&app, "2025-01-01", "2025-01-31", "NOK").await;
            let strom = report.spending.iter().find(|c| c.name == "Strom").unwrap();
            assert_eq!(power_after.total, strom.total);
            app.ledger.close().await.unwrap();
        }

        #[tokio::test]
        async fn a_part_only_proposed_does_not_decide_a_categorys_side_as_in_the_export() {
            let app = app().await;

            let january = report(&app, "2025-01-01", "2025-01-31", "NOK").await;

            let other = january
                .spending
                .iter()
                .find(|c| c.name == "Sonstiges")
                .expect("Sonstiges on the spending side");
            assert_eq!((other.total, other.proposed), (42_683_21, 42_683_21));
            app.ledger.close().await.unwrap();
        }

        #[tokio::test]
        async fn legs_proposed_as_a_transfer_count_on_neither_side_but_are_counted() {
            let app = app().await;

            let january = report(&app, "2025-01-01", "2025-01-31", "NOK").await;
            // The 10,000 kroner out and in on both savings accounts.
            assert_eq!(january.proposed_transfers, 3);
            let before = report(&app, "2024-01-01", "2024-12-31", "NOK").await;
            assert_eq!(before.proposed_transfers, 0);

            // Rejected, the legs are income and spending without a category.
            let out: i64 = sqlx::query_scalar(
                "SELECT id FROM leg WHERE amount = -1000000 AND source = 'statement'",
            )
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
            let response =
                test_app::request(&app, "POST", &my_money_types::not_transfer_path(out), None)
                    .await;
            assert!(response.status().is_success(), "{}", response.status());
            let rejected = report(&app, "2025-01-01", "2025-01-31", "NOK").await;
            assert_eq!(rejected.proposed_transfers, 0);
            assert_eq!(
                rejected.without_category_out,
                january.without_category_out - 10_000_00
            );
            assert_eq!(
                rejected.without_category_in,
                january.without_category_in + 2 * 10_000_00
            );
            app.ledger.close().await.unwrap();
        }
    }
}
