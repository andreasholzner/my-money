//! The table of all securities (US-61): a row per security per depot,
//! grouped under its depot, with a total per depot and one over all depots
//! in the reporting currency (US-53).

use serde::{Deserialize, Serialize};

use crate::ReportingCurrency;

/// Where the table of all securities comes from (US-61), with a
/// [`SecuritiesQuery`].
pub const SECURITIES_PATH: &str = "/api/securities";

/// Which reporting currency the table's total over all depots is asked in;
/// NOK without.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SecuritiesQuery {
    #[serde(default)]
    pub currency: ReportingCurrency,
}

/// Every security of every depot, held and sold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Securities {
    /// The depots that ever held a security, by name.
    pub depots: Vec<DepotSecurities>,
    /// The currency asked for.
    pub reporting_currency: ReportingCurrency,
    /// Every depot's total added up in the reporting currency at the latest
    /// rate, but those whose currency's rate is missing.
    pub total: SecurityTotals,
    /// The currencies of the depots left out of [`Securities::total`], as
    /// their rate is missing, in alphabetical order.
    pub missing: Vec<String>,
}

/// One depot's securities, each in the depot's currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DepotSecurities {
    pub id: i64,
    pub name: String,
    pub currency: String,
    /// Held and sold, by name.
    pub securities: Vec<SecurityRow>,
    /// Every security's figures added up, sold ones included.
    pub total: SecurityTotals,
}

impl DepotSecurities {
    /// Whether it holds any units: one that holds none is shown with the
    /// sold securities only.
    pub fn holds(&self) -> bool {
        self.securities.iter().any(|row| !row.sold())
    }
}

/// What a depot holds of one security and what it brought, in the depot's
/// currency, first in, first out (US-57).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecurityRow {
    pub id: i64,
    pub name: String,
    /// Millionths of a unit: those held.
    pub units: i64,
    /// What the units held cost.
    pub cost: i64,
    /// The latest price kept, if any; only for a security held.
    pub price: Option<SecurityPrice>,
    /// The units held at the latest price; `None` without a price, or
    /// without the rate of its currency on its day.
    pub value: Option<i64>,
    /// The value less the cost; `None` without a value.
    pub unrealized: Option<i64>,
    /// The gains realized by its sales, less the losses.
    pub realized: i64,
    /// Its distributions' money.
    pub distributions: i64,
}

impl SecurityRow {
    /// Sold: no units held.
    pub fn sold(&self) -> bool {
        self.units == 0
    }

    /// The gains unrealized and realized and the distributions together.
    pub fn total_gain(&self) -> i64 {
        self.unrealized.unwrap_or(0) + self.realized + self.distributions
    }
}

/// A price of one unit, as the table shows it with a value (US-58, US-59).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecurityPrice {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub currency: String,
    /// The price as an exact fraction: numerator and denominator.
    pub numerator: i64,
    pub denominator: i64,
    pub source: PriceSource,
}

/// Where a price came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PriceSource {
    /// The history, KMyMoney's.
    History,
    /// Read from a bank document of the archive (US-58).
    Document { id: i64 },
    /// Fetched online (US-59).
    Fetched,
}

/// Figures of securities added up, in one currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecurityTotals {
    pub currency: String,
    pub cost: i64,
    /// Of the securities with a value.
    pub value: i64,
    pub unrealized: i64,
    pub realized: i64,
    pub distributions: i64,
}

impl SecurityTotals {
    /// Nothing, in `currency`.
    pub fn zero(currency: &str) -> SecurityTotals {
        SecurityTotals {
            currency: currency.to_string(),
            cost: 0,
            value: 0,
            unrealized: 0,
            realized: 0,
            distributions: 0,
        }
    }

    /// The gains unrealized and realized and the distributions together.
    pub fn total_gain(&self) -> i64 {
        self.unrealized + self.realized + self.distributions
    }

    /// Adds `other`'s figures, in the same currency.
    pub fn add(&mut self, other: &SecurityTotals) {
        self.cost += other.cost;
        self.value += other.value;
        self.unrealized += other.unrealized;
        self.realized += other.realized;
        self.distributions += other.distributions;
    }

    /// Adds `row`'s figures; one without a value adds none to the value and
    /// the unrealized gain.
    pub fn add_row(&mut self, row: &SecurityRow) {
        self.cost += row.cost;
        self.value += row.value.unwrap_or(0);
        self.unrealized += row.unrealized.unwrap_or(0);
        self.realized += row.realized;
        self.distributions += row.distributions;
    }
}
