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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PriceSource {
    /// The history, KMyMoney's.
    History,
    /// Read from a bank document of the archive (US-58).
    Document { id: i64 },
    /// Fetched online (US-59).
    Fetched,
    /// Entered by hand on the security's page (US-60).
    Entered,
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

/// Where the graph of the securities comes from (US-62), with a
/// [`SecuritiesGraphQuery`], answered with a [`SecuritiesGraph`].
pub const SECURITIES_GRAPH_PATH: &str = "/api/securities-graph";

/// How far back the graph of the securities reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphRange {
    /// The last year, through today.
    Year,
    /// The last five years, through today.
    FiveYears,
    /// From the first unit bought.
    #[default]
    All,
}

impl GraphRange {
    /// How many years back it reaches; `None` for all of them.
    pub fn years(self) -> Option<i32> {
        match self {
            GraphRange::Year => Some(1),
            GraphRange::FiveYears => Some(5),
            GraphRange::All => None,
        }
    }
}

/// What the graph of the securities is asked for: its range, its reporting
/// currency, and a depot, or a security of a depot, it is narrowed to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SecuritiesGraphQuery {
    #[serde(default)]
    pub currency: ReportingCurrency,
    #[serde(default)]
    pub range: GraphRange,
    /// Only this depot's securities.
    #[serde(default)]
    pub depot: Option<i64>,
    /// Only this security, of [`SecuritiesGraphQuery::depot`] if one is
    /// given.
    #[serde(default)]
    pub security: Option<i64>,
}

/// The securities' value and cost basis on each day of the range, all
/// depots chosen together in the reporting currency, each day converted at
/// its own rate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecuritiesGraph {
    /// The currency asked for.
    pub reporting_currency: ReportingCurrency,
    /// Every day from the start of the range, or the first unit bought if
    /// later, through today; none if nothing was ever bought.
    pub days: Vec<GraphDay>,
    /// The currencies of the securities left out of a day, as the rate of
    /// that day is missing, in alphabetical order.
    pub missing: Vec<String>,
}

/// The securities held at the end of a day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphDay {
    /// `YYYY-MM-DD`.
    pub day: String,
    /// The units held at that day's price, or the last one before it; at
    /// their cost basis while a security has no price yet.
    pub value: i64,
    /// What the units held cost, first in, first out (US-57).
    pub cost: i64,
}

/// Where a security's page is read (US-60): a `GET` gives its
/// [`SecurityPage`]; `404` for no such security. The route, as the server
/// declares it.
pub const SECURITY_ROUTE: &str = "/api/securities/{security_id}";

/// Where the owner's price of a security on a day (`YYYY-MM-DD`) is kept
/// (US-60): a `PUT` of a [`PriceEntry`] enters or changes it, a `DELETE`
/// removes it, each answered `204`; `404` for no such security, `422` with
/// a [`PriceProblem`] for a price or day that cannot be one. The route, as
/// the server declares it.
pub const ENTERED_PRICE_ROUTE: &str = "/api/securities/{security_id}/prices/{day}";

/// [`SECURITY_ROUTE`] for one security.
pub fn security_path(security_id: i64) -> String {
    SECURITY_ROUTE.replace("{security_id}", &security_id.to_string())
}

/// [`ENTERED_PRICE_ROUTE`] for one security's day.
pub fn entered_price_path(security_id: i64, day: &str) -> String {
    ENTERED_PRICE_ROUTE
        .replace("{security_id}", &security_id.to_string())
        .replace("{day}", day)
}

/// A security's page (US-60): its latest price and the prices the owner
/// entered by hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SecurityPage {
    pub id: i64,
    pub name: String,
    /// The currency of its prices, and of those entered by hand.
    pub currency: String,
    pub isin: Option<String>,
    /// The latest price kept, of whatever source.
    pub price: Option<SecurityPrice>,
    /// The prices entered by hand, newest first.
    pub entered: Vec<EnteredPrice>,
}

/// A price the owner entered by hand for a day, in the security's currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnteredPrice {
    /// `YYYY-MM-DD`.
    pub day: String,
    /// The price as an exact fraction: numerator and denominator.
    pub numerator: i64,
    pub denominator: i64,
    /// Whether it is the day's price: no document, the history or the
    /// online source has one for that day.
    pub counts: bool,
}

/// A price of one unit as the owner enters it: an exact fraction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceEntry {
    pub numerator: i64,
    pub denominator: i64,
}

/// Why a price entered cannot be kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceProblem {
    /// The price is not above zero.
    NotPositive,
    /// The day is no day, or after today.
    NoDay,
}

/// A price the owner typed, as either language writes it or with a point
/// for the decimals: "126,211", "1.234,5", "1 234,5", "126.2110". An exact
/// fraction over a power of ten; `None` if it is no number above zero, has
/// more than six decimals, or could be read two ways ("1.234").
pub fn parse_price(text: &str) -> Option<PriceEntry> {
    let text = text.trim();
    // A comma is the decimals'; else a single point is, as prices often
    // have more than two decimals ("126.2110"). But a single point before
    // three digits, as German groups them ("1.234"), may be either: none.
    // Any other point or space groups the digits.
    let (whole, fraction) = match text.split_once(',') {
        Some(split) => split,
        None => match text.split('.').count() {
            2 => {
                let (whole, fraction) = text.split_once('.').expect("one point");
                if fraction.len() == 3 && !whole.is_empty() {
                    return None;
                }
                (whole, fraction)
            }
            _ => (text, ""),
        },
    };
    let whole: String = whole
        .chars()
        .filter(|c| !matches!(c, '.' | ' ' | '\u{a0}' | '\u{202f}'))
        .collect();
    let digits = |part: &str| part.chars().all(|c| c.is_ascii_digit());
    if fraction.len() > 6
        || !digits(&whole)
        || !digits(fraction)
        || (whole.is_empty() && fraction.is_empty())
    {
        return None;
    }
    let denominator = 10_i64.pow(u32::try_from(fraction.len()).ok()?);
    let units = if whole.is_empty() {
        0
    } else {
        whole.parse::<i64>().ok()?
    };
    let fraction = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<i64>().ok()?
    };
    let numerator = units.checked_mul(denominator)?.checked_add(fraction)?;
    (numerator > 0).then_some(PriceEntry {
        numerator,
        denominator,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Option<(i64, i64)> {
        parse_price(text).map(|entry| (entry.numerator, entry.denominator))
    }

    #[test]
    fn a_price_is_read_exactly_as_either_language_writes_it_or_with_a_point() {
        assert_eq!(parsed("126,211"), Some((126_211, 1_000)));
        assert_eq!(parsed(" 1.234,5 "), Some((12_345, 10)));
        assert_eq!(parsed("1\u{a0}234,50"), Some((123_450, 100)));
        assert_eq!(parsed("126.2110"), Some((1_262_110, 10_000)));
        assert_eq!(parsed("12.50"), Some((1_250, 100)));
        assert_eq!(parsed("1.234.567"), Some((1_234_567, 1)));
        assert_eq!(parsed("42"), Some((42, 1)));
        assert_eq!(parsed(",5"), Some((5, 10)));
        assert_eq!(parsed("0,123456"), Some((123_456, 1_000_000)));
    }

    #[test]
    fn no_price_is_read_from_what_is_none_above_zero() {
        for text in [
            "",
            "0",
            "0,00",
            "-5",
            "abc",
            "1,2,3",
            "0,1234567",
            "1e3",
            "1.234",
        ] {
            assert_eq!(parsed(text), None, "{text}");
        }
    }
}
