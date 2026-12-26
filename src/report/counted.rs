//! The counted amounts (GLOSSARY.md) of a selection over a period: what the
//! report (US-50), the transactions behind its totals (US-51) and the
//! trends (US-52) count, each amount on its own day, as income or as
//! spending, converted into the reporting currency (US-53) at that day's
//! rate.

use std::collections::{BTreeSet, HashMap, HashSet};

use time::Date;

use my_money_types::{Categories, Money, ReportingCurrency};

use super::DAY_FORMAT;
use crate::ledger::Ledger;
use crate::split::{By, PROPOSED};
use crate::transfer::INCOME_OR_SPENDING;

/// Which amounts to count.
#[derive(Clone, Copy, Debug)]
pub(super) enum Selection<'a> {
    /// Every counted amount.
    All,
    /// The parts in these categories, each just as given: the caller
    /// expands a category into its subcategories.
    Categories(&'a [i64]),
    /// The legs without a category.
    Without,
}

/// On which side an amount counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Income,
    Spending,
}

/// An amount a report counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CountedAmount {
    /// Its category; `None` for a leg without one.
    pub category: Option<i64>,
    /// Who set the category; [`By::Owner`] for a leg without one.
    pub by: By,
    /// The day it counts on.
    pub day: Date,
    /// Its amount in `currency`.
    pub amount: i64,
    pub currency: String,
    /// The amount in the reporting currency; `None` when a rate is missing.
    pub converted: Option<i64>,
    pub side: Side,
    /// Its transaction, and the leg its row is on: the leg itself for one
    /// without a category, else the transaction's first not on a depot;
    /// `None` for a transaction without a leg.
    pub txn_id: i64,
    pub row_id: Option<i64>,
}

/// The counted amounts of a selection, the oldest first and in a
/// transaction in the order of its parts.
#[derive(Debug)]
pub(super) struct Counted {
    pub amounts: Vec<CountedAmount>,
    sides: Sides,
}

impl Counted {
    /// The currencies a rate is missing for among the amounts, those a
    /// caller left out not counted.
    pub(super) fn missing(&self) -> Vec<String> {
        let missing: BTreeSet<&str> = self
            .amounts
            .iter()
            .filter(|amount| amount.converted.is_none())
            .map(|amount| amount.currency.as_str())
            .collect();
        missing.into_iter().map(str::to_string).collect()
    }

    /// The side the parts in `category` count on.
    pub(super) fn side_of(&self, category: i64) -> Side {
        self.sides.of(category)
    }
}

/// The side of each category: income for those under a top category most
/// of whose parts, over all of the ledger, bring money in; a part the app
/// only proposes is not decided yet, as in the export (US-9).
#[derive(Debug)]
struct Sides {
    /// The categories that count as income, at every level.
    income: HashSet<i64>,
}

impl Sides {
    async fn of_ledger(ledger: &Ledger, categories: &Categories) -> anyhow::Result<Sides> {
        let parts: Vec<(i64, i64)> = sqlx::query_as(&format!(
            "SELECT category_id, amount FROM split WHERE NOT ifnull({PROPOSED}, 0)"
        ))
        .fetch_all(ledger.pool())
        .await?;
        let income = income_tops(categories, parts)
            .into_iter()
            .flat_map(|top| categories.under(top).unwrap_or_default())
            .collect();
        Ok(Sides { income })
    }

    fn of(&self, category: i64) -> Side {
        if self.income.contains(&category) {
            Side::Income
        } else {
            Side::Spending
        }
    }
}

/// The top categories that count as income, each with everything under it:
/// those most of whose parts, in `parts` (a category and an amount each),
/// bring money in. The others count as spending. The beancount export (US-9)
/// files them so too.
pub(crate) fn income_tops(
    categories: &Categories,
    parts: impl IntoIterator<Item = (i64, i64)>,
) -> HashSet<i64> {
    let mut leaning: HashMap<i64, i64> = HashMap::new();
    for (category, amount) in parts {
        if let Some(top) = categories.top(category) {
            *leaning.entry(top).or_default() += amount.signum();
        }
    }
    leaning
        .into_iter()
        .filter(|(_, leaning)| *leaning > 0)
        .map(|(category, _)| category)
        .collect()
}

/// An amount as found, before it is converted.
#[derive(sqlx::FromRow)]
struct Found {
    category: Option<i64>,
    origin: Option<String>,
    day: String,
    amount: i64,
    currency: String,
    txn_id: i64,
    row_id: Option<i64>,
    /// The part's or the leg's own id, for the order within a transaction.
    id: i64,
}

/// The parts in the period, `?1` and `?2` binding its first and last day,
/// `?3` the categories, unless `all`.
fn parts(all: bool) -> String {
    let in_categories = if all {
        ""
    } else {
        "AND split.category_id IN (SELECT value FROM json_each(?3))"
    };
    format!(
        "SELECT split.category_id AS category, split.origin, txn.date AS day, split.amount, \
                split.currency, txn.id AS txn_id, split.id, \
                (SELECT row.id FROM leg AS row \
                 JOIN account AS on_account ON on_account.id = row.account_id \
                 WHERE row.txn_id = txn.id ORDER BY on_account.depot, row.id LIMIT 1) AS row_id \
         FROM split JOIN txn ON txn.id = split.txn_id \
         WHERE txn.date BETWEEN ?1 AND ?2 {in_categories}"
    )
}

/// The legs of a transaction without a category that count: neither in a
/// transfer nor proposed as one, nor derived, an opening balance, the
/// bookings of a statement missing (US-82), on a depot or of a trade other
/// than a distribution; `?1` and `?2` bind the first and last day.
fn without_category() -> String {
    format!(
        "SELECT NULL AS category, NULL AS origin, coalesce(leg.date, txn.date) AS day, leg.amount, \
            account.currency, txn.id AS txn_id, leg.id, leg.id AS row_id \
     FROM leg JOIN txn ON txn.id = leg.txn_id JOIN account ON account.id = leg.account_id \
     WHERE coalesce(leg.date, txn.date) BETWEEN ?1 AND ?2 \
       AND leg.status IN {INCOME_OR_SPENDING} \
       AND leg.source NOT IN ('opening', 'derived', 'gap') \
       AND NOT account.depot \
       AND NOT {} \
       AND NOT EXISTS (SELECT 1 FROM split WHERE split.txn_id = txn.id)",
        crate::transfer::traded!("txn.id")
    )
}

/// The amounts `selection` counts on the days `from` through `through`, in
/// `currency`.
pub(super) async fn counted(
    ledger: &Ledger,
    categories: &Categories,
    from: Date,
    through: Date,
    selection: Selection<'_>,
    currency: ReportingCurrency,
) -> anyhow::Result<Counted> {
    let (first, last) = (from.format(DAY_FORMAT)?, through.format(DAY_FORMAT)?);
    let mut found: Vec<Found> = Vec::new();
    if let Selection::All | Selection::Categories(_) = selection {
        let sql = parts(matches!(selection, Selection::All));
        let mut query = sqlx::query_as(&sql).bind(&first).bind(&last);
        if let Selection::Categories(categories) = selection {
            query = query.bind(serde_json::to_string(categories)?);
        }
        found.extend(query.fetch_all(ledger.pool()).await?);
    }
    if let Selection::All | Selection::Without = selection {
        found.extend(
            sqlx::query_as(&without_category())
                .bind(&first)
                .bind(&last)
                .fetch_all(ledger.pool())
                .await?,
        );
    }
    found.sort_by(|a, b| (&a.day, a.txn_id, a.id).cmp(&(&b.day, b.txn_id, b.id)));

    let sides = Sides::of_ledger(ledger, categories).await?;
    let days = found
        .iter()
        .map(|found| Date::parse(&found.day, DAY_FORMAT))
        .collect::<Result<Vec<_>, _>>()?;
    let to_convert: Vec<(Money, Date)> = found
        .iter()
        .zip(&days)
        .map(|(found, day)| {
            let (amount, currency) = (found.amount, found.currency.clone());
            (Money { currency, amount }, *day)
        })
        .collect();
    let converted = ledger.rates().convert(&to_convert, currency.code()).await;
    let mut amounts = Vec::with_capacity(found.len());
    for ((found, day), converted) in found.into_iter().zip(days).zip(converted) {
        let side = match found.category {
            Some(category) => sides.of(category),
            None if found.amount > 0 => Side::Income,
            None => Side::Spending,
        };
        amounts.push(CountedAmount {
            category: found.category,
            by: By::of(found.origin.as_deref()),
            day,
            amount: found.amount,
            currency: found.currency,
            converted,
            side,
            txn_id: found.txn_id,
            row_id: found.row_id,
        });
    }
    Ok(Counted { amounts, sides })
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use time::macros::date;

    use my_money_types::Guess;

    use super::super::tests::{app, bank, category_id, history, imported, txn};
    use super::*;
    use crate::exchange_rate::ExchangeRates;
    use crate::history::Transaction;
    use crate::test_app::App;

    /// Each amount's day, category name, amount and currency.
    async fn shown(ledger: &Ledger, counted: &Counted) -> Vec<(Date, Option<String>, i64, String)> {
        let mut shown = Vec::new();
        for amount in &counted.amounts {
            let name = match amount.category {
                Some(id) => Some(
                    sqlx::query_scalar("SELECT name_de FROM category WHERE id = ?")
                        .bind(id)
                        .fetch_one(ledger.pool())
                        .await
                        .unwrap(),
                ),
                None => None,
            };
            shown.push((amount.day, name, amount.amount, amount.currency.clone()));
        }
        shown
    }

    #[tokio::test]
    async fn the_parts_and_the_legs_without_a_category_count_transfers_and_openings_not() {
        let app = app(&bank()).await;

        let march = counted(
            &app.ledger,
            &crate::category::load(app.ledger.pool()).await.unwrap(),
            date!(2024 - 03 - 01),
            date!(2024 - 03 - 31),
            Selection::All,
            ReportingCurrency::Nok,
        )
        .await
        .unwrap();

        let some = |name: &str| Some(name.to_string());
        let (nok, eur) = ("NOK".to_string(), "EUR".to_string());
        assert_eq!(
            shown(&app.ledger, &march).await,
            [
                (
                    date!(2024 - 03 - 01),
                    some("Gehalt"),
                    30_000_00,
                    nok.clone()
                ),
                (
                    date!(2024 - 03 - 05),
                    some("Lebensmittel"),
                    -500_00,
                    nok.clone()
                ),
                (date!(2024 - 03 - 06), some("Obst"), -100_00, nok.clone()),
                (
                    date!(2024 - 03 - 07),
                    some("Lebensmittel"),
                    -200_00,
                    nok.clone()
                ),
                (
                    date!(2024 - 03 - 07),
                    some("Haushalt"),
                    -100_00,
                    nok.clone()
                ),
                (
                    date!(2024 - 03 - 10),
                    some("Lebensmittel"),
                    50_00,
                    nok.clone()
                ),
                (date!(2024 - 03 - 12), some("Lebensmittel"), -10_00, eur),
                (date!(2024 - 03 - 15), None, 200_00, nok.clone()),
                (date!(2024 - 03 - 16), None, -80_00, nok.clone()),
                (date!(2024 - 03 - 31), some("Zinsen"), -5_00, nok),
            ]
        );
        assert_eq!(march.missing(), Vec::<String>::new());
        app.ledger.close().await.unwrap();
    }

    async fn march(app: &App, selection: Selection<'_>, currency: ReportingCurrency) -> Counted {
        counted(
            &app.ledger,
            &crate::category::load(app.ledger.pool()).await.unwrap(),
            date!(2024 - 03 - 01),
            date!(2024 - 03 - 31),
            selection,
            currency,
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn categories_count_just_as_given_and_without_only_the_legs_without_one() {
        let app = app(&bank()).await;
        let (food, fruit) = (
            category_id(&app, "Lebensmittel").await,
            category_id(&app, "Obst").await,
        );

        let chosen = march(&app, Selection::Categories(&[food]), ReportingCurrency::Nok).await;
        let without = march(&app, Selection::Without, ReportingCurrency::Nok).await;

        // Obst only when given too.
        let amounts =
            |counted: &Counted| -> Vec<i64> { counted.amounts.iter().map(|a| a.amount).collect() };
        assert_eq!(amounts(&chosen), [-500_00, -200_00, 50_00, -10_00]);
        let both = march(
            &app,
            Selection::Categories(&[food, fruit]),
            ReportingCurrency::Nok,
        )
        .await;
        assert_eq!(amounts(&both), [-500_00, -100_00, -200_00, 50_00, -10_00]);
        assert_eq!(amounts(&without), [200_00, -80_00]);
        assert!(without.amounts.iter().all(|a| a.category.is_none()));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_first_and_last_day_count_and_a_leg_without_a_category_is_its_own_row() {
        let app = app(&bank()).await;
        let zinsen = category_id(&app, "Zinsen").await;

        let counted = |from, through| {
            let app = &app;
            async move {
                counted(
                    &app.ledger,
                    &crate::category::load(app.ledger.pool()).await.unwrap(),
                    from,
                    through,
                    Selection::Categories(&[zinsen]),
                    ReportingCurrency::Nok,
                )
                .await
                .unwrap()
                .amounts
                .iter()
                .map(|a| a.day)
                .collect::<Vec<_>>()
            }
        };
        assert_eq!(
            counted(date!(2024 - 02 - 29), date!(2024 - 03 - 31)).await,
            [date!(2024 - 02 - 29), date!(2024 - 03 - 31)]
        );
        assert_eq!(
            counted(date!(2024 - 03 - 01), date!(2024 - 03 - 30)).await,
            Vec::<Date>::new()
        );

        let without = march(&app, Selection::Without, ReportingCurrency::Nok).await;
        let rows: Vec<i64> = sqlx::query_scalar(
            "SELECT leg.id FROM leg JOIN txn ON txn.id = leg.txn_id \
             WHERE txn.date IN ('2024-03-15', '2024-03-16') ORDER BY txn.date",
        )
        .fetch_all(app.ledger.pool())
        .await
        .unwrap();
        let found: Vec<i64> = without.amounts.iter().filter_map(|a| a.row_id).collect();
        assert_eq!(found, rows);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn every_amount_is_converted_at_the_rate_of_its_own_day_asked_once_for_the_period() {
        let bank = bank();
        let app = app(&bank).await;
        let food = category_id(&app, "Lebensmittel").await;

        let chosen = march(&app, Selection::Categories(&[food]), ReportingCurrency::Eur).await;

        // -500, -200 and +50 kroner at 11 to the euro until the 11th; the 10
        // euros as they are.
        let converted: Vec<Option<i64>> = chosen.amounts.iter().map(|a| a.converted).collect();
        assert_eq!(
            converted,
            [Some(-45_45), Some(-18_18), Some(4_55), Some(-10_00)]
        );
        let salary = march(&app, Selection::All, ReportingCurrency::Eur).await;
        assert_eq!(salary.amounts[0].converted, Some(2_727_27));
        // The 200 kroner in on the 15th at 11.50.
        let without = march(&app, Selection::Without, ReportingCurrency::Eur).await;
        assert_eq!(without.amounts[0].converted, Some(17_39));
        assert_eq!(bank.requests(), 1, "one request for the month's rates");
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_amount_whose_rate_cannot_be_fetched_has_no_value_and_its_currency_is_named() {
        let bank = bank();
        bank.reachable(false);
        let app = app(&bank).await;

        let all = march(&app, Selection::All, ReportingCurrency::Nok).await;

        let without_value: Vec<(i64, &str)> = all
            .amounts
            .iter()
            .filter(|a| a.converted.is_none())
            .map(|a| (a.amount, a.currency.as_str()))
            .collect();
        assert_eq!(without_value, [(-10_00, "EUR")]);
        assert_eq!(all.missing(), ["EUR"]);
        assert_eq!(
            bank.requests(),
            1,
            "Norges Bank is asked only once it failed"
        );

        bank.reachable(true);
        let all = march(&app, Selection::All, ReportingCurrency::Nok).await;
        assert!(all.amounts.iter().all(|a| a.converted.is_some()));
        assert_eq!(all.missing(), Vec::<String>::new());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_part_counts_on_its_top_categorys_side_over_the_whole_ledger_a_leg_by_its_sign() {
        let app = app(&bank()).await;
        let (zinsen, fruit) = (
            category_id(&app, "Zinsen").await,
            category_id(&app, "Obst").await,
        );

        let all = march(&app, Selection::All, ReportingCurrency::Nok).await;

        let side = |amount: i64| {
            all.amounts
                .iter()
                .find(|a| a.amount == amount)
                .map(|a| a.side)
                .unwrap()
        };
        // Zinsen brought money in twice before, so its charge is income's.
        assert_eq!(side(-5_00), Side::Income);
        // A refund of groceries is spending's.
        assert_eq!(side(50_00), Side::Spending);
        assert_eq!(side(-100_00), Side::Spending);
        assert_eq!(side(200_00), Side::Income);
        assert_eq!(side(-80_00), Side::Spending);
        assert_eq!(all.side_of(zinsen), Side::Income);
        assert_eq!(all.side_of(fruit), Side::Spending);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_amount_says_who_set_its_category_and_a_proposed_part_does_not_decide_a_side() {
        let app = imported::app().await;
        let other = category_id(&app, "Sonstiges").await;

        let january = counted(
            &app.ledger,
            &crate::category::load(app.ledger.pool()).await.unwrap(),
            date!(2025 - 01 - 01),
            date!(2025 - 01 - 31),
            Selection::All,
            ReportingCurrency::Nok,
        )
        .await
        .unwrap();

        let bys: Vec<By> = january
            .amounts
            .iter()
            .filter(|a| a.category.is_some())
            .map(|a| a.by)
            .collect();
        assert!(bys.contains(&By::App(Guess::Automatic)));
        assert!(bys.contains(&By::App(Guess::Proposed)));
        assert!(
            january
                .amounts
                .iter()
                .filter(|a| a.category.is_none())
                .all(|a| a.by == By::Owner)
        );
        // Sonstiges: as much in as out before; January's salary only proposed.
        assert_eq!(january.side_of(other), Side::Spending);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_part_of_a_transaction_without_a_leg_counts_without_a_row() {
        let mut history = history();
        history.transactions.push(Transaction {
            legs: Vec::new(),
            ..txn("2024-03-20", 0, "NOK", -40_00, &[(4, -40_00)])
        });
        let app = crate::test_app::app_with_rates(&history, ExchangeRates::new(bank())).await;

        let all = march(&app, Selection::All, ReportingCurrency::Nok).await;

        let travel: Vec<(i64, Option<i64>)> = all
            .amounts
            .iter()
            .filter(|a| a.day == date!(2024 - 03 - 20) && a.category.is_some())
            .map(|a| (a.amount, a.row_id))
            .collect();
        assert_eq!(travel, [(-40_00, None)]);
        app.ledger.close().await.unwrap();
    }
}
