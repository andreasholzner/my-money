//! The converted history (US-13): what the conversion command on the
//! notebook sends to the app, as JSON, and the figures both sides compute to
//! check it before anything is replaced.
//!
//! Within the history, accounts, categories and securities are referred to by
//! their position in its lists; in the figures, by name, as they are reported.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The last day of the history: from the next day on, transactions come from
/// imported statements (the cutover).
pub const LAST_DAY: &str = "2024-12-31";

/// The last month the figures cover.
pub const LAST_MONTH: &str = "2024-12";

/// One run of the conversion: the history to put in place of the ledger's
/// content, and the figures it must match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Upload {
    pub history: History,
    pub figures: Figures,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub accounts: Vec<Account>,
    /// Each category comes after its parent.
    pub categories: Vec<Category>,
    pub securities: Vec<Security>,
    pub prices: Vec<Price>,
    pub transactions: Vec<Transaction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    pub currency: String,
    pub bank: Option<String>,
    pub closed: bool,
    /// Holds securities rather than money.
    pub depot: bool,
    /// Money owed, such as the house loan: its balance is negative.
    #[serde(default)]
    pub loan: bool,
    /// The account's number and its IBAN, as KMyMoney has them: the
    /// statements of the account are found by either (US-18).
    #[serde(default)]
    pub number: Option<String>,
    #[serde(default)]
    pub iban: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub name_de: String,
    pub name_no: String,
    /// The position of its parent, listed before it.
    pub parent: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Security {
    pub name: String,
    pub symbol: Option<String>,
    pub currency: String,
}

/// The price of one unit of a security on a date, as an exact fraction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub security: usize,
    pub date: String,
    pub currency: String,
    pub numerator: i64,
    pub denominator: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transaction {
    /// `YYYY-MM-DD`.
    pub date: String,
    pub payee: Option<String>,
    pub legs: Vec<Leg>,
    pub splits: Vec<Split>,
    pub trades: Vec<Trade>,
    /// An account's opening balance in KMyMoney, booked against its equity:
    /// neither income nor spending (US-50). Its legs are kept as opening
    /// balances, as that of an account made from its first statement.
    #[serde(default)]
    pub opening: bool,
}

/// What a transaction does to one of the owner's accounts, in its currency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Leg {
    pub account: usize,
    pub amount: i64,
    pub statement_text: Option<String>,
}

/// A part of a transaction in one category: negative for spending.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Split {
    pub category: usize,
    pub amount: i64,
    pub currency: String,
}

/// A security moving in a depot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trade {
    pub depot: usize,
    pub security: usize,
    pub kind: TradeKind,
    /// Millionths of a unit; negative when units leave the depot.
    pub units: i64,
    pub amount: i64,
    pub currency: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TradeKind {
    Buy,
    Sell,
    Add,
    Remove,
    Dividend,
}

impl TradeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TradeKind::Buy => "buy",
            TradeKind::Sell => "sell",
            TradeKind::Add => "add",
            TradeKind::Remove => "remove",
            TradeKind::Dividend => "dividend",
        }
    }
}

/// The figures the history is checked against: every account's balance and
/// every security's units at every month end, and every category's total per
/// year and currency. A figure that is zero is left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Figures {
    pub balances: Vec<Figure>,
    pub units: Vec<Figure>,
    pub category_totals: Vec<Figure>,
}

/// One figure: of an account, a security or a category (with its currency,
/// as `Name (EUR)`), at the end of a month (`YYYY-MM`) or in a year (`YYYY`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Figure {
    pub of: String,
    pub period: String,
    pub value: i64,
}

/// A category's name as the figures report it: its German names from the
/// top down, `Parent:Name`, at any depth.
pub fn category_name<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names.into_iter().collect::<Vec<_>>().join(":")
}

/// Every category's name as the figures report it ([`category_name`]), by
/// its id in the ledger.
pub(crate) async fn category_names(
    db: &mut sqlx::SqliteConnection,
) -> sqlx::Result<std::collections::HashMap<i64, String>> {
    let all: std::collections::HashMap<i64, (Option<i64>, String)> =
        sqlx::query_as::<_, (i64, Option<i64>, String)>(
            "SELECT id, parent_id, name_de FROM category",
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|(id, parent, name)| (id, (parent, name)))
        .collect();
    let path = |id: i64| {
        let mut names = Vec::new();
        let mut at = Some(id);
        // At most as deep as there are categories, a loop or not.
        while let Some((parent, name)) = at.and_then(|id| all.get(&id)) {
            names.push(name.as_str());
            if names.len() > all.len() {
                break;
            }
            at = *parent;
        }
        names.reverse();
        category_name(names)
    };
    Ok(all.keys().map(|&id| (id, path(id))).collect())
}

/// Adds up movements into [`Figures`]: the command does it from the
/// KMyMoney file, the app from the ledger, each from its own data.
#[derive(Default)]
pub struct FiguresBuilder {
    balances: BTreeMap<String, BTreeMap<String, i64>>,
    units: BTreeMap<String, BTreeMap<String, i64>>,
    category_totals: BTreeMap<(String, String), i64>,
}

impl FiguresBuilder {
    /// `amount` moved on `account` on `date` (`YYYY-MM-DD`).
    pub fn balance(&mut self, account: &str, date: &str, amount: i64) {
        add_by_month(&mut self.balances, account, date, amount);
    }

    /// `units` of `security` moved on `date`.
    pub fn units(&mut self, security: &str, date: &str, units: i64) {
        add_by_month(&mut self.units, security, date, units);
    }

    /// `amount` in `currency` assigned to `category` on `date`.
    pub fn category(&mut self, category: &str, currency: &str, date: &str, amount: i64) {
        let of = format!("{category} ({currency})");
        *self
            .category_totals
            .entry((of, date[..4].to_string()))
            .or_default() += amount;
    }

    pub fn build(self) -> Figures {
        Figures {
            balances: month_ends(self.balances),
            units: month_ends(self.units),
            category_totals: self
                .category_totals
                .into_iter()
                .filter(|(_, value)| *value != 0)
                .map(|((of, period), value)| Figure { of, period, value })
                .collect(),
        }
    }
}

fn add_by_month(
    movements: &mut BTreeMap<String, BTreeMap<String, i64>>,
    of: &str,
    date: &str,
    amount: i64,
) {
    *movements
        .entry(of.to_string())
        .or_default()
        .entry(date[..7].to_string())
        .or_default() += amount;
}

/// The running total at every month end, from the first month with a
/// movement up to [`LAST_MONTH`].
fn month_ends(movements: BTreeMap<String, BTreeMap<String, i64>>) -> Vec<Figure> {
    let mut figures = Vec::new();
    for (of, by_month) in movements {
        let Some(first) = by_month.keys().next().cloned() else {
            continue;
        };
        let mut total = 0;
        let mut month = first;
        while month.as_str() <= LAST_MONTH {
            total += by_month.get(&month).copied().unwrap_or(0);
            if total != 0 {
                figures.push(Figure {
                    of: of.clone(),
                    period: month.clone(),
                    value: total,
                });
            }
            month = next_month(&month);
        }
    }
    figures
}

/// The month after `month` (`YYYY-MM`).
fn next_month(month: &str) -> String {
    let year: i32 = month[..4].parse().expect("a month is YYYY-MM");
    let number: u32 = month[5..7].parse().expect("a month is YYYY-MM");
    if number == 12 {
        format!("{:04}-01", year + 1)
    } else {
        format!("{year:04}-{:02}", number + 1)
    }
}

/// The app's answer when the history does not match the figures: nothing
/// was replaced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Refusal {
    pub differences: Vec<Difference>,
}

/// A figure that differs, naming what it is of and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    pub kind: FigureKind,
    pub of: String,
    pub period: String,
    /// From the KMyMoney file.
    pub expected: i64,
    /// From the history as the app stored it.
    pub actual: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FigureKind {
    Balance,
    Units,
    CategoryTotal,
}

/// Every figure in which `actual` differs from `expected`, a missing one
/// counting as zero.
pub fn differences(expected: &Figures, actual: &Figures) -> Vec<Difference> {
    let mut differences = Vec::new();
    for (kind, expected, actual) in [
        (FigureKind::Balance, &expected.balances, &actual.balances),
        (FigureKind::Units, &expected.units, &actual.units),
        (
            FigureKind::CategoryTotal,
            &expected.category_totals,
            &actual.category_totals,
        ),
    ] {
        let mut both: BTreeMap<(&str, &str), (i64, i64)> = BTreeMap::new();
        for figure in expected {
            both.entry((&figure.of, &figure.period)).or_default().0 += figure.value;
        }
        for figure in actual {
            both.entry((&figure.of, &figure.period)).or_default().1 += figure.value;
        }
        for ((of, period), (expected, actual)) in both {
            if expected != actual {
                differences.push(Difference {
                    kind,
                    of: of.to_string(),
                    period: period.to_string(),
                    expected,
                    actual,
                });
            }
        }
    }
    differences
}
