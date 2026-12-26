//! The report of income and spending per category (US-50): what the server
//! sends, and the periods it is asked for.

use serde::{Deserialize, Serialize};

/// The period a report covers: a month, a year, or from a chosen first to a
/// chosen last day, both included. Days are `YYYY-MM-DD`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportPeriod {
    Month { year: i32, month: u8 },
    Year { year: i32 },
    Days { from: String, through: String },
}

/// Whether `year` has a 29 February.
fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// How many days `month` of `year` has.
fn days_in(year: i32, month: u8) -> u8 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The day, `YYYY-MM-DD`.
fn day(year: i32, month: u8, day: u8) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

impl ReportPeriod {
    /// The year it is in, or starts in.
    pub fn year(&self) -> i32 {
        match self {
            ReportPeriod::Month { year, .. } | ReportPeriod::Year { year } => *year,
            ReportPeriod::Days { from, .. } => {
                from.get(0..4).and_then(|y| y.parse().ok()).unwrap_or(0)
            }
        }
    }

    /// The month the day `date` (`YYYY-MM-DD`) is in; `None` if it is no day.
    pub fn month_of(date: &str) -> Option<ReportPeriod> {
        let year = date.get(0..4)?.parse().ok()?;
        let month: u8 = date.get(5..7)?.parse().ok()?;
        (date.len() == 10 && (1..=12).contains(&month))
            .then_some(ReportPeriod::Month { year, month })
    }

    /// Its first day.
    pub fn from(&self) -> String {
        match self {
            ReportPeriod::Month { year, month } => day(*year, *month, 1),
            ReportPeriod::Year { year } => day(*year, 1, 1),
            ReportPeriod::Days { from, .. } => from.clone(),
        }
    }

    /// Its last day.
    pub fn through(&self) -> String {
        match self {
            ReportPeriod::Month { year, month } => day(*year, *month, days_in(*year, *month)),
            ReportPeriod::Year { year } => day(*year, 12, 31),
            ReportPeriod::Days { through, .. } => through.clone(),
        }
    }

    /// The month or year before; chosen days stay as they are.
    pub fn previous(&self) -> ReportPeriod {
        match self {
            ReportPeriod::Month { year, month: 1 } => ReportPeriod::Month {
                year: year - 1,
                month: 12,
            },
            ReportPeriod::Month { year, month } => ReportPeriod::Month {
                year: *year,
                month: month - 1,
            },
            ReportPeriod::Year { year } => ReportPeriod::Year { year: year - 1 },
            ReportPeriod::Days { .. } => self.clone(),
        }
    }

    /// The month or year after; chosen days stay as they are.
    pub fn next(&self) -> ReportPeriod {
        match self {
            ReportPeriod::Month { year, month: 12 } => ReportPeriod::Month {
                year: year + 1,
                month: 1,
            },
            ReportPeriod::Month { year, month } => ReportPeriod::Month {
                year: *year,
                month: month + 1,
            },
            ReportPeriod::Year { year } => ReportPeriod::Year { year: year + 1 },
            ReportPeriod::Days { .. } => self.clone(),
        }
    }

    /// The twelve full months before this period's first month, as days.
    pub fn twelve_months_before(&self) -> ReportPeriod {
        let first = ReportPeriod::month_of(&self.from()).unwrap_or(ReportPeriod::Year { year: 0 });
        let mut start = first.clone();
        for _ in 0..12 {
            start = start.previous();
        }
        ReportPeriod::Days {
            from: start.from(),
            through: first.previous().through(),
        }
    }
}

/// Where the report of income and spending per category comes from (US-50),
/// asked with a [`ReportQuery`].
pub const SPENDING_REPORT_PATH: &str = "/api/reports/spending";

/// The days a report is asked for, both included, and its currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReportQuery {
    /// The first day, `YYYY-MM-DD`.
    pub from: String,
    /// The last day.
    pub through: String,
    #[serde(default)]
    pub currency: crate::ReportingCurrency,
}

/// Income and spending per category over a period (US-50), every amount in
/// the reporting currency. A category's total is its money in minus its
/// money out, so a spending category's is negative and a refund raises it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpendingReport {
    pub currency: crate::ReportingCurrency,
    /// The top categories that count as income, the largest first.
    pub income: Vec<CategoryTotal>,
    /// The top categories that count as spending, the largest first.
    pub spending: Vec<CategoryTotal>,
    /// The money in of the transactions without a category.
    pub without_category_in: i64,
    /// Their money out, negative.
    pub without_category_out: i64,
    /// How many legs in the period are proposed as a transfer (US-47),
    /// counted neither as income nor as spending.
    pub proposed_transfers: u64,
    /// The currencies of the amounts left out, as their rate is missing, in
    /// alphabetical order (US-53).
    pub missing: Vec<String>,
}

/// A category's total, its subcategories' included, at every level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CategoryTotal {
    /// The category's id in the ledger.
    pub id: i64,
    /// Its own name, in the device's language.
    pub name: String,
    /// Its money in minus its money out, its subcategories' included.
    pub total: i64,
    /// How much of the total is only proposed (US-39).
    pub proposed: i64,
    /// Those with anything in the period, the largest first.
    pub subcategories: Vec<CategoryTotal>,
}

/// Where the transactions behind a report's total come from (US-51), asked
/// with a [`ReportTransactionsQuery`] and answered with
/// [`ReportTransactions`].
pub const REPORT_TRANSACTIONS_PATH: &str = "/api/reports/transactions";

/// Which money in or out of the transactions without a category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Money in: income.
    In,
    /// Money out: spending.
    Out,
}

/// The total of a report whose transactions to send: over the days of a
/// report, in its currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReportTransactionsQuery {
    /// The first day, `YYYY-MM-DD`.
    pub from: String,
    /// The last day.
    pub through: String,
    #[serde(default)]
    pub currency: crate::ReportingCurrency,
    /// The category, with its subcategories at every level; without one,
    /// the transactions without a category.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<i64>,
    /// Only the category's own, none of its subcategories': the report's
    /// line "… direkt".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// Of the transactions without a category, the money in or the money
    /// out, as the report's two sides have them: one of them always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
}

/// The transactions behind a report's total (US-51), the newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReportTransactions {
    /// The reporting currency, which `total` is in.
    pub currency: crate::ReportingCurrency,
    /// The newest first.
    pub lines: Vec<ReportLine>,
    /// The lines' amounts in the reporting currency added up: the report's
    /// number.
    pub total: i64,
    /// The currencies of the lines left out of the total, as their rate is
    /// missing (US-53), in alphabetical order.
    pub missing: Vec<String>,
}

/// A transaction behind a report's total; of a split transaction, one of
/// its parts in the category.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReportLine {
    /// The transaction's row on its account, which it leads to and whose
    /// category is set by it.
    pub row_id: i64,
    /// The account of that row.
    pub account_id: i64,
    pub account_name: String,
    /// The booking date, `YYYY-MM-DD`.
    pub date: String,
    /// The transaction's payee, if it has one.
    pub payee: Option<String>,
    /// For a transaction without a payee, what names it.
    pub statement_text: Option<String>,
    /// The part's category, `Parent › Name` in the device's language; none
    /// without one.
    pub category: Option<String>,
    /// Whether the app set it automatically (US-38) or only proposed it
    /// (US-39).
    pub category_guess: Option<crate::Guess>,
    /// The part's amount, or the transaction's, in its account's currency.
    pub amount: i64,
    /// The currency the part was made in: its account's.
    pub currency: String,
    /// The same in the reporting currency; none if its rate is missing.
    pub converted: Option<i64>,
    /// The whole transaction's amount on the account, which a split divides.
    pub transaction_amount: i64,
    /// All the transaction's parts, to change its split by (US-42).
    pub splits: Vec<crate::SplitLine>,
    /// What the owner may do with it (ADR-0010).
    pub may: crate::May,
}

/// On the overview: what was spent this month so far, beside the monthly
/// average of the twelve full months before, and the currencies left out
/// of either, as their rate is missing, in alphabetical order.
#[derive(Clone, Debug, PartialEq)]
pub struct ThisMonth {
    pub spent: i64,
    pub monthly_average: i64,
    pub missing: Vec<String>,
}

impl ThisMonth {
    /// From the report of this month and that of the twelve months before.
    pub fn of(this: &SpendingReport, before: &SpendingReport) -> ThisMonth {
        let missing: std::collections::BTreeSet<&String> =
            this.missing.iter().chain(&before.missing).collect();
        ThisMonth {
            spent: this.total_spending(),
            monthly_average: crate::trends::average(before.total_spending(), 12),
            missing: missing.into_iter().cloned().collect(),
        }
    }
}

impl SpendingReport {
    /// All income: the income categories and the money in without a
    /// category.
    pub fn total_income(&self) -> i64 {
        self.income.iter().map(|c| c.total).sum::<i64>() + self.without_category_in
    }

    /// All spending, as the amount spent: positive.
    pub fn total_spending(&self) -> i64 {
        -(self.spending.iter().map(|c| c.total).sum::<i64>() + self.without_category_out)
    }

    /// The income less the spending.
    pub fn difference(&self) -> i64 {
        self.total_income() - self.total_spending()
    }
}

/// `part`'s share of `whole`, in whole percent, half up; none of nothing.
pub fn share(part: i64, whole: i64) -> Option<i64> {
    if whole == 0 {
        return None;
    }
    let (part, whole) = (i128::from(part), i128::from(whole));
    let percent = (200 * part + whole) / (2 * whole);
    Some(percent as i64)
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    #[test]
    fn a_month_runs_from_its_first_to_its_last_day_and_steps_over_the_year() {
        let january = ReportPeriod::Month {
            year: 2025,
            month: 1,
        };
        assert_eq!(january.from(), "2025-01-01");
        assert_eq!(january.through(), "2025-01-31");
        assert_eq!(
            january.previous(),
            ReportPeriod::Month {
                year: 2024,
                month: 12
            }
        );
        assert_eq!(january.next().through(), "2025-02-28");
        assert_eq!(
            ReportPeriod::Month {
                year: 2024,
                month: 2
            }
            .through(),
            "2024-02-29"
        );
        assert_eq!(
            ReportPeriod::Month {
                year: 2100,
                month: 2
            }
            .through(),
            "2100-02-28"
        );
        assert_eq!(
            ReportPeriod::Month {
                year: 2000,
                month: 2
            }
            .through(),
            "2000-02-29"
        );
        assert_eq!(
            ReportPeriod::Month {
                year: 2024,
                month: 12
            }
            .next(),
            january
        );
    }

    #[test]
    fn a_year_runs_from_new_year_to_new_years_eve() {
        let year = ReportPeriod::Year { year: 2024 };
        assert_eq!(
            (year.from(), year.through()),
            ("2024-01-01".into(), "2024-12-31".into())
        );
        assert_eq!(year.previous(), ReportPeriod::Year { year: 2023 });
        assert_eq!(year.next(), ReportPeriod::Year { year: 2025 });
    }

    #[test]
    fn a_period_of_chosen_days_is_as_chosen_and_has_no_neighbours() {
        let chosen = ReportPeriod::Days {
            from: "2024-03-05".into(),
            through: "2024-04-02".into(),
        };
        assert_eq!(chosen.from(), "2024-03-05");
        assert_eq!(chosen.through(), "2024-04-02");
        assert_eq!(chosen.previous(), chosen);
        assert_eq!(chosen.next(), chosen);
    }

    #[test]
    fn the_month_of_a_day_and_the_twelve_full_months_before_it() {
        let month = ReportPeriod::month_of("2025-03-17").unwrap();
        assert_eq!(
            month,
            ReportPeriod::Month {
                year: 2025,
                month: 3
            }
        );
        assert_eq!(
            month.twelve_months_before(),
            ReportPeriod::Days {
                from: "2024-03-01".into(),
                through: "2025-02-28".into(),
            }
        );
        assert_eq!(ReportPeriod::month_of("2025-13-01"), None);
        assert_eq!(ReportPeriod::month_of("soon"), None);
    }

    fn category(name: &str, total: i64) -> CategoryTotal {
        CategoryTotal {
            id: 0,
            name: name.into(),
            total,
            proposed: 0,
            subcategories: Vec::new(),
        }
    }

    #[test]
    fn the_totals_count_the_categories_and_what_is_without_one_on_each_side() {
        let report = SpendingReport {
            currency: crate::ReportingCurrency::Nok,
            income: vec![category("Gehalt", 50_000_00), category("Zinsen", 100_00)],
            // A refund larger than what was spent counts against the spending.
            spending: vec![category("Haushalt", -3_000_00), category("Reisen", 200_00)],
            without_category_in: 400_00,
            without_category_out: -1_500_00,
            proposed_transfers: 0,
            missing: Vec::new(),
        };
        assert_eq!(report.total_income(), 50_500_00);
        assert_eq!(report.total_spending(), 4_300_00);
        assert_eq!(report.difference(), 46_200_00);
    }

    #[test]
    fn a_share_is_in_whole_percent_and_none_of_nothing() {
        assert_eq!(share(1_000, 4_000), Some(25));
        assert_eq!(share(-1_000, -3_000), Some(33));
        assert_eq!(share(2, 3), Some(67));
        assert_eq!(share(5, 0), None);
    }

    fn spent(spending: i64, missing: &[&str]) -> SpendingReport {
        SpendingReport {
            currency: crate::ReportingCurrency::Nok,
            income: Vec::new(),
            spending: vec![category("Haushalt", -spending)],
            without_category_in: 0,
            without_category_out: 0,
            proposed_transfers: 0,
            missing: missing.iter().map(|code| code.to_string()).collect(),
        }
    }

    #[test]
    fn this_month_stands_beside_the_monthly_average_of_the_twelve_before() {
        let this = spent(4_000_00, &["SEK"]);
        let before = spent(12 * 3_000_00 + 6, &["EUR", "SEK"]);

        let month = ThisMonth::of(&this, &before);

        assert_eq!(month.spent, 4_000_00);
        // Half an øre rounds away from zero, as the moving average does.
        assert_eq!(month.monthly_average, 3_000_01);
        assert_eq!(month.missing, ["EUR", "SEK"]);
        // Refunds above the spending: the average below zero, rounded so too.
        let refunded = ThisMonth::of(&this, &spent(-6, &[]));
        assert_eq!(refunded.monthly_average, -1);
        assert_eq!(refunded.missing, ["SEK"]);
    }
}
