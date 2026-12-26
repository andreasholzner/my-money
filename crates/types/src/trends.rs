//! Category trends (US-52): chosen categories per month or per year, from
//! the ledger's first transaction to today, and the choice the device
//! remembers.

use serde::{Deserialize, Serialize};

use crate::ReportPeriod;

/// Where the trends come from, asked with a [`TrendQuery`] and answered
/// with [`Trends`].
pub const TRENDS_PATH: &str = "/api/reports/trends";

/// Where the device keeps its [`TrendChoice`]: a `PUT` of one, answered
/// `204` with the cookie that keeps it.
pub const TREND_CHOICE_PATH: &str = "/api/trend-choice";

/// How many categories the trends show at most.
pub const MAX_TREND_CATEGORIES: usize = 6;

/// How many months the moving average runs over.
pub const MOVING_MONTHS: usize = 12;

/// Per month or per year.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrendStep {
    #[default]
    Month,
    Year,
}

impl TrendStep {
    /// As the query and the cookie write it.
    pub fn code(self) -> &'static str {
        match self {
            TrendStep::Month => "month",
            TrendStep::Year => "year",
        }
    }

    /// The step written `code`; `None` for none.
    pub fn from_code(code: &str) -> Option<TrendStep> {
        [TrendStep::Month, TrendStep::Year]
            .into_iter()
            .find(|step| step.code() == code)
    }

    /// The months or years from the one the day `first` is in through the
    /// one of `through` (`YYYY-MM-DD`), in order; none if either is no day
    /// or `through` comes first.
    pub fn periods(self, first: &str, through: &str) -> Vec<ReportPeriod> {
        let (Some(mut at), Some(last)) = (
            ReportPeriod::month_of(first),
            ReportPeriod::month_of(through),
        ) else {
            return Vec::new();
        };
        if self == TrendStep::Year {
            at = ReportPeriod::Year { year: at.year() };
        }
        let last = match self {
            TrendStep::Month => last,
            TrendStep::Year => ReportPeriod::Year { year: last.year() },
        };
        let mut periods = Vec::new();
        while at.from() <= last.from() {
            let next = at.next();
            periods.push(at);
            at = next;
        }
        periods
    }
}

/// The categories the device shows the trends of, at most
/// [`MAX_TREND_CATEGORIES`], and per month or per year; kept in a cookie.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrendChoice {
    /// The categories' ids, in the order chosen.
    pub categories: Vec<i64>,
    /// Per month or per year.
    pub by: TrendStep,
}

impl TrendChoice {
    /// As the cookie keeps it: `month-3.7.12`.
    pub fn code(&self) -> String {
        let ids: Vec<String> = self.categories.iter().map(i64::to_string).collect();
        format!("{}-{}", self.by.code(), ids.join("."))
    }

    /// The choice the cookie `code` keeps; `None` if it keeps none, or more
    /// categories than are shown.
    pub fn from_code(code: &str) -> Option<TrendChoice> {
        let (by, ids) = code.split_once('-')?;
        let categories = if ids.is_empty() {
            Vec::new()
        } else {
            ids.split('.')
                .map(|id| id.parse().ok())
                .collect::<Option<Vec<i64>>>()?
        };
        (categories.len() <= MAX_TREND_CATEGORIES).then_some(TrendChoice {
            categories,
            by: TrendStep::from_code(by)?,
        })
    }
}

/// The trends asked for: of which categories, per month or year, through
/// which day, in which currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrendQuery {
    /// The categories' ids, separated by commas.
    pub categories: String,
    /// Per month or per year.
    pub by: TrendStep,
    /// Today on the device, `YYYY-MM-DD`: the last period is the one it is in.
    pub through: String,
    #[serde(default)]
    pub currency: crate::ReportingCurrency,
}

impl TrendQuery {
    /// The query for the trends of `choice` through the day `through`, in
    /// `currency`.
    pub fn new(
        choice: &TrendChoice,
        through: String,
        currency: crate::ReportingCurrency,
    ) -> TrendQuery {
        let ids: Vec<String> = choice.categories.iter().map(i64::to_string).collect();
        TrendQuery {
            categories: ids.join(","),
            by: choice.by,
            through,
            currency,
        }
    }

    /// The categories' ids; `None` if one is no id.
    pub fn ids(&self) -> Option<Vec<i64>> {
        if self.categories.is_empty() {
            return Some(Vec::new());
        }
        self.categories
            .split(',')
            .map(|id| id.trim().parse().ok())
            .collect()
    }
}

/// The trends of the chosen categories (US-52): an amount per period for
/// each, in the reporting currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trends {
    /// The reporting currency, which every amount is in.
    pub currency: crate::ReportingCurrency,
    /// Per month or per year.
    pub by: TrendStep,
    /// The months or years, the oldest first: from the one of the ledger's
    /// first transaction through the one of the day asked for, which is
    /// not over yet and counts whole.
    pub periods: Vec<ReportPeriod>,
    /// The chosen categories, in the order chosen; one no longer in the
    /// ledger is left out.
    pub trends: Vec<Trend>,
    /// The currencies of the amounts left out, as their rate is missing
    /// (US-53), in alphabetical order.
    pub missing: Vec<String>,
}

/// A category's amounts, one per period, its subcategories' included.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trend {
    /// The category's id in the ledger.
    pub id: i64,
    /// `Parent › Name`, in the device's language.
    pub name: String,
    /// Whether it counts as income, as in the report (US-50); otherwise as
    /// spending.
    pub income: bool,
    /// One per period: income as the money in less the money out, spending
    /// as the amount spent, so a refund lowers it.
    pub amounts: Vec<i64>,
}

impl Trend {
    /// The sign its amounts have in the report's totals: income as it is,
    /// spending negative.
    pub fn sign(&self) -> i64 {
        if self.income { 1 } else { -1 }
    }
}

/// The average a month of `sum` over `months`, half an øre rounded away
/// from zero.
pub(crate) fn average(sum: i64, months: i64) -> i64 {
    (2 * sum + sum.signum() * months) / (2 * months)
}

/// The moving average over [`MOVING_MONTHS`] of `amounts`, one a month,
/// the last of which is not over: none for a month with fewer months
/// before it, nor for the last one, which would pull it down.
pub fn moving_average(amounts: &[i64]) -> Vec<Option<i64>> {
    let complete = amounts.len().saturating_sub(1);
    (0..amounts.len())
        .map(|at| {
            if at >= complete || at + 1 < MOVING_MONTHS {
                return None;
            }
            let sum: i64 = amounts[at + 1 - MOVING_MONTHS..=at].iter().sum();
            Some(average(sum, MOVING_MONTHS as i64))
        })
        .collect()
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    #[test]
    fn the_months_run_from_the_first_days_through_todays_over_the_year() {
        let months = TrendStep::Month.periods("2023-11-30", "2024-02-01");
        assert_eq!(
            months,
            [
                ReportPeriod::Month {
                    year: 2023,
                    month: 11
                },
                ReportPeriod::Month {
                    year: 2023,
                    month: 12
                },
                ReportPeriod::Month {
                    year: 2024,
                    month: 1
                },
                ReportPeriod::Month {
                    year: 2024,
                    month: 2
                },
            ]
        );
        assert_eq!(
            TrendStep::Year.periods("2022-12-31", "2024-01-01"),
            [
                ReportPeriod::Year { year: 2022 },
                ReportPeriod::Year { year: 2023 },
                ReportPeriod::Year { year: 2024 },
            ]
        );
        assert_eq!(TrendStep::Month.periods("2024-03-01", "2024-02-29"), []);
        assert_eq!(TrendStep::Month.periods("", "2024-02-29"), []);
    }

    #[test]
    fn the_moving_average_needs_twelve_months_and_leaves_out_the_month_not_over() {
        let mut amounts = vec![100_00; 11];
        amounts.extend([1_300_00, 700_00, 5]);
        assert_eq!(
            moving_average(&amounts),
            [
                vec![None; 11],
                // 11 × 100 + 1,300 over 12; then the first 100 is out.
                vec![Some(200_00), Some(250_00), None],
            ]
            .concat()
        );
        // Rounded half away from zero, refunds too.
        let mut odd = vec![0; 11];
        odd.extend([6, 0]);
        assert_eq!(moving_average(&odd)[11], Some(1));
        odd[11] = -6;
        assert_eq!(moving_average(&odd)[11], Some(-1));
        assert_eq!(moving_average(&[]), []);
    }

    #[test]
    fn the_choice_is_kept_by_its_code_and_only_up_to_six_categories() {
        let choice = TrendChoice {
            categories: vec![3, 7, 12],
            by: TrendStep::Year,
        };
        assert_eq!(choice.code(), "year-3.7.12");
        assert_eq!(TrendChoice::from_code("year-3.7.12"), Some(choice));
        assert_eq!(
            TrendChoice::from_code("month-"),
            Some(TrendChoice::default())
        );
        assert_eq!(TrendChoice::from_code("month-1.2.3.4.5.6.7"), None);
        assert_eq!(TrendChoice::from_code("week-1"), None);
        assert_eq!(TrendChoice::from_code("month-1.x"), None);
    }

    #[test]
    fn the_query_names_the_categories_by_their_ids() {
        let choice = TrendChoice {
            categories: vec![3, 7],
            by: TrendStep::Month,
        };
        let query = TrendQuery::new(&choice, "2024-04-15".into(), Default::default());
        assert_eq!(query.categories, "3,7");
        assert_eq!(query.ids(), Some(vec![3, 7]));
        assert_eq!(
            TrendQuery {
                categories: String::new(),
                ..query.clone()
            }
            .ids(),
            Some(vec![])
        );
        assert_eq!(
            TrendQuery {
                categories: "3,März".into(),
                ..query
            }
            .ids(),
            None
        );
    }
}
