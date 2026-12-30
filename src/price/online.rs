//! Prices fetched online (US-59): the daily prices of the securities,
//! from Yahoo Finance when a view needs them, kept for good. Nothing is
//! scheduled (ADR-0007). Which price counts is the price module's.
//!
//! A security is found by its ISIN, or KMyMoney's symbol where that is one,
//! and the symbol found is kept with it.
//! Its days are fetched from its first unit bought through its sale, or
//! through today while it is still held; the days settled are not fetched
//! again. A security that could not be fetched is listed among the things
//! to do, with why.

use std::sync::Arc;

use my_money_types::{NoPrice, NoPriceReason};
use time::{Date, OffsetDateTime, macros::format_description};

use super::Need;
use crate::ledger::Ledger;

const DAY_FORMAT: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day]");

/// The price of one unit at the close of a trading day, as the source
/// gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Close {
    pub day: Date,
    pub currency: String,
    /// As an exact fraction: numerator and denominator.
    pub price: (i64, i64),
}

/// Where the prices come from. Blocking, run off the async threads; fails
/// when the source cannot be asked or its answer not read.
pub trait Source: Send + Sync + 'static {
    /// The symbol of the security of `isin`; `None` if the source knows
    /// none.
    fn find(&self, isin: &str) -> anyhow::Result<Option<String>>;
    /// The prices of `symbol` on its trading days from `from` through
    /// `through`; `None` if the source has no prices of it at all.
    fn fetch(&self, symbol: &str, from: Date, through: Date) -> anyhow::Result<Option<Vec<Close>>>;
}

/// Where the prices the ledger does not keep come from. Clones share the
/// source.
#[derive(Clone)]
pub struct OnlinePrices {
    source: Arc<dyn Source>,
}

impl OnlinePrices {
    pub fn new(source: impl Source) -> OnlinePrices {
        OnlinePrices {
            source: Arc::new(source),
        }
    }

    /// Prices without a source to fetch them from: only those kept are had.
    pub fn without_source() -> OnlinePrices {
        OnlinePrices::new(NoSource)
    }
}

/// The securities whose prices the last look could not fetch, by name,
/// with why: the line of the things to do.
pub async fn not_fetched(ledger: &Ledger) -> sqlx::Result<Vec<NoPrice>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT security.name, price_fetch.problem FROM price_fetch \
         JOIN security ON security.id = price_fetch.security_id \
         WHERE price_fetch.problem IS NOT NULL ORDER BY security.name",
    )
    .fetch_all(ledger.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|(security, problem)| NoPrice {
            security,
            reason: REASONS
                .iter()
                .find(|(_, code)| *code == problem)
                .map_or(NoPriceReason::Failed, |(reason, _)| *reason),
        })
        .collect())
}

/// Each reason a security's prices could not be fetched, as the ledger
/// keeps it.
const REASONS: [(NoPriceReason, &str); 3] = [
    (NoPriceReason::NoIsin, "no-isin"),
    (NoPriceReason::NotFound, "not-found"),
    (NoPriceReason::Failed, "failed"),
];

/// How long before today a day's price may still come: fund prices come a
/// day or more late, and a day may be over here before its exchange
/// closes. The days since are fetched again at each look.
const SETTLING: time::Duration = time::Duration::days(7);

/// An ISIN, as SQLite's GLOB matches it: KMyMoney's symbol of a security
/// is its ISIN where the owner gave it one, as "FR0010135103".
const ISIN_PATTERN: &str =
    "[A-Z][A-Z][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][0-9]";

/// A security's days and what was fetched of it.
#[derive(sqlx::FromRow)]
struct Needed {
    security_id: i64,
    /// Its ISIN, or KMyMoney's symbol where that is one.
    isin: Option<String>,
    yahoo_symbol: Option<String>,
    /// The day its first unit was bought.
    first: Option<String>,
    /// The day of its last trade.
    last: String,
    /// The units held in all depots together.
    held: i64,
    fetched_from: Option<String>,
    fetched_through: Option<String>,
}

/// Fetches the days of `securities` not kept yet that `need` asks for:
/// for [`Need::Today`] only those of a security still held. Once the
/// source fails, it is not asked again in this look.
pub(super) async fn fetch_missing(
    ledger: &Ledger,
    securities: &[i64],
    need: Need,
) -> anyhow::Result<()> {
    let needed: Vec<Needed> = sqlx::query_as(
        "SELECT security.id AS security_id, \
                coalesce(security.isin, CASE WHEN security.symbol GLOB ? \
                                             THEN security.symbol END) AS isin, \
                security.yahoo_symbol, \
                min(CASE WHEN trade.units > 0 THEN txn.date END) AS first, \
                max(txn.date) AS last, sum(trade.units) AS held, \
                price_fetch.fetched_from, price_fetch.fetched_through \
         FROM trade JOIN txn ON txn.id = trade.txn_id \
         JOIN security ON security.id = trade.security_id \
         LEFT JOIN price_fetch ON price_fetch.security_id = security.id \
         WHERE trade.kind <> 'dividend' \
           AND security.id IN (SELECT value FROM json_each(?)) \
         GROUP BY security.id ORDER BY security.id",
    )
    .bind(ISIN_PATTERN)
    .bind(serde_json::to_string(securities)?)
    .fetch_all(ledger.pool())
    .await?;
    let today = ledger.today();
    let mut reachable = true;
    for needed in needed {
        let Some(first) = &needed.first else {
            continue;
        };
        if need == Need::Today && needed.held <= 0 {
            continue;
        }
        let from = Date::parse(first, DAY_FORMAT)?;
        let through = if needed.held > 0 {
            today
        } else {
            Date::parse(&needed.last, DAY_FORMAT)?
        };
        let fetched = match (&needed.fetched_from, &needed.fetched_through) {
            (Some(from), Some(through)) => Some((
                Date::parse(from, DAY_FORMAT)?,
                Date::parse(through, DAY_FORMAT)?,
            )),
            _ => None,
        };
        // The days to ask for: those before and after the days fetched,
        // so that the days fetched stay one stretch.
        let wanted: Vec<(Date, Date)> = match fetched {
            None => vec![(from, through)],
            Some((fetched_from, fetched_through)) => [
                (from, fetched_from.previous_day().unwrap_or(fetched_from)),
                (
                    fetched_through.next_day().unwrap_or(fetched_through),
                    through,
                ),
            ]
            .into_iter()
            .filter(|(from, through)| from <= through)
            .collect(),
        };
        if wanted.is_empty() {
            continue;
        }
        let outcome = if needed.isin.is_none() && needed.yahoo_symbol.is_none() {
            Err(NoPriceReason::NoIsin)
        } else if !reachable {
            Err(NoPriceReason::Failed)
        } else {
            fetch_one(ledger, &needed, &wanted).await
        };
        if outcome == Err(NoPriceReason::Failed) {
            reachable = false;
        }
        let problem = outcome.err().map(|reason| {
            REASONS
                .iter()
                .find(|(of, _)| *of == reason)
                .map_or("failed", |(_, code)| *code)
        });
        // The days asked for and answered, each settled: a later look asks
        // again for those that may still change or come.
        let span = match (outcome, fetched) {
            (Ok(()), Some((fetched_from, fetched_through))) => {
                Some((from.min(fetched_from), through.max(fetched_through)))
            }
            (Ok(()), None) => Some((from, through)),
            (Err(_), fetched) => fetched,
        }
        .map(|(from, through)| {
            (
                from,
                through.min(today - SETTLING - time::Duration::days(1)),
            )
        })
        .filter(|(from, through)| from <= through);
        sqlx::query(
            "INSERT INTO price_fetch (security_id, fetched_from, fetched_through, problem) \
             VALUES (?, ?, ?, ?) \
             ON CONFLICT (security_id) DO UPDATE SET fetched_from = excluded.fetched_from, \
                 fetched_through = excluded.fetched_through, problem = excluded.problem",
        )
        .bind(needed.security_id)
        .bind(span.map(|(from, _)| from.format(DAY_FORMAT)).transpose()?)
        .bind(
            span.map(|(_, through)| through.format(DAY_FORMAT))
                .transpose()?,
        )
        .bind(problem)
        .execute(ledger.pool())
        .await?;
    }
    Ok(())
}

/// Finds the security of `needed`, if its symbol is not kept yet, and
/// fetches and keeps its prices on the days `wanted`.
async fn fetch_one(
    ledger: &Ledger,
    needed: &Needed,
    wanted: &[(Date, Date)],
) -> Result<(), NoPriceReason> {
    let source = Arc::clone(&ledger.online_prices().source);
    let symbol = match (&needed.yahoo_symbol, &needed.isin) {
        (Some(symbol), _) => symbol.clone(),
        (None, None) => return Err(NoPriceReason::NoIsin),
        (None, Some(isin)) => {
            let isin = isin.clone();
            let found = blocking(Arc::clone(&source), move |source| source.find(&isin)).await?;
            let Some(symbol) = found else {
                return Err(NoPriceReason::NotFound);
            };
            sqlx::query("UPDATE security SET yahoo_symbol = ? WHERE id = ?")
                .bind(&symbol)
                .bind(needed.security_id)
                .execute(ledger.pool())
                .await
                .map_err(|error| {
                    tracing::error!("Keeping the symbol {symbol} failed: {error}");
                    NoPriceReason::Failed
                })?;
            symbol
        }
    };
    for &(from, through) in wanted {
        let asked = symbol.clone();
        let closes = blocking(Arc::clone(&source), move |source| {
            source.fetch(&asked, from, through)
        })
        .await?
        .ok_or(NoPriceReason::NotFound)?;
        keep(ledger, needed.security_id, &closes)
            .await
            .map_err(|error| {
                tracing::error!("Keeping the prices of {symbol} failed: {error:#}");
                NoPriceReason::Failed
            })?;
    }
    Ok(())
}

/// What `ask` gives of the source, off the async threads; a failure is
/// logged.
async fn blocking<T: Send + 'static>(
    source: Arc<dyn Source>,
    ask: impl FnOnce(&dyn Source) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, NoPriceReason> {
    match tokio::task::spawn_blocking(move || ask(source.as_ref())).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(error)) => {
            tracing::warn!("Fetching prices failed: {error:#}");
            Err(NoPriceReason::Failed)
        }
        Err(error) => {
            tracing::error!("Fetching prices failed: {error}");
            Err(NoPriceReason::Failed)
        }
    }
}

/// Keeps `closes` as the fetched prices of `security`, replacing those of
/// their days.
async fn keep(ledger: &Ledger, security: i64, closes: &[Close]) -> anyhow::Result<()> {
    let mut tx = ledger.pool().begin().await?;
    for close in closes {
        let (numerator, denominator) = close.price;
        if numerator <= 0 || denominator <= 0 {
            continue;
        }
        sqlx::query(
            "INSERT INTO fetched_price (security_id, date, currency, numerator, denominator) \
             VALUES (?, ?, ?, ?, ?) \
             ON CONFLICT (security_id, date) DO UPDATE SET currency = excluded.currency, \
                 numerator = excluded.numerator, denominator = excluded.denominator",
        )
        .bind(security)
        .bind(close.day.format(DAY_FORMAT)?)
        .bind(&close.currency)
        .bind(numerator)
        .bind(denominator)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// No source of prices: what [`OnlinePrices::without_source`] asks.
struct NoSource;

impl Source for NoSource {
    fn find(&self, isin: &str) -> anyhow::Result<Option<String>> {
        anyhow::bail!("no source of prices to find {isin} in")
    }
    fn fetch(&self, symbol: &str, _: Date, _: Date) -> anyhow::Result<Option<Vec<Close>>> {
        anyhow::bail!("no source of prices to fetch {symbol} from")
    }
}

/// Yahoo Finance's API, as Ghostfolio and Portfolio Performance ask it:
/// unofficial, without an account.
pub const YAHOO_FINANCE_API: &str = "https://query2.finance.yahoo.com";

/// How long one request to Yahoo Finance may take: the view waits for it.
const YAHOO_FINANCE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The kinds of security Yahoo Finance's search finds that have prices to
/// fetch.
const PRICED: [&str; 3] = ["EQUITY", "ETF", "MUTUALFUND"];

/// Yahoo Finance's API at `api` (`https://query2.finance.yahoo.com`): its
/// search, and its chart of daily prices.
pub struct YahooFinance {
    api: String,
    agent: ureq::Agent,
}

impl YahooFinance {
    pub fn new(api: &str) -> YahooFinance {
        YahooFinance {
            api: api.trim_end_matches('/').to_string(),
            agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(YAHOO_FINANCE_TIMEOUT))
                .build()
                .into(),
        }
    }

    /// The symbol of the first security with prices in the search's answer
    /// `json`, if any.
    fn read_search(json: &str) -> anyhow::Result<Option<String>> {
        let answer: serde_json::Value = serde_json::from_str(json)?;
        let found = answer["quotes"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("Yahoo Finance's search has no list of securities"))?;
        Ok(found
            .iter()
            .find(|security| {
                security["quoteType"]
                    .as_str()
                    .is_some_and(|kind| PRICED.contains(&kind))
            })
            .and_then(|security| security["symbol"].as_str())
            .map(str::to_string))
    }

    /// The closing prices in the chart's answer `json`, each on the day of
    /// its exchange. Yahoo Finance keeps them as 32-bit floats: each is read
    /// as the shortest decimal that is that float, as it was published. A
    /// price in pence is one in pounds. Days before its history have none;
    /// `None` if Yahoo Finance has no prices of the symbol at all, as of one
    /// delisted.
    fn read_chart(json: &str) -> anyhow::Result<Option<Vec<Close>>> {
        let answer: serde_json::Value = serde_json::from_str(json)?;
        let chart = &answer["chart"];
        let Some(result) = chart["result"].as_array().and_then(|result| result.first()) else {
            let description = chart["error"]["description"].as_str().unwrap_or_default();
            if description.starts_with("Data doesn't exist") {
                return Ok(Some(Vec::new()));
            }
            if chart["error"]["code"].as_str() == Some("Not Found") {
                return Ok(None);
            }
            anyhow::bail!("Yahoo Finance's chart has no prices: {description}");
        };
        let meta = &result["meta"];
        let quoted = meta["currency"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Yahoo Finance's chart has no currency"))?;
        let (currency, minor) = match quoted {
            "GBp" => ("GBP".to_string(), 100),
            "ZAc" => ("ZAR".to_string(), 100),
            currency => (currency.to_string(), 1),
        };
        let offset = meta["gmtoffset"].as_i64().unwrap_or(0);
        let timestamps = result["timestamp"].as_array().cloned().unwrap_or_default();
        let closes = result["indicators"]["quote"][0]["close"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut prices = Vec::new();
        for (timestamp, close) in timestamps.iter().zip(&closes) {
            let (Some(timestamp), Some(close)) = (timestamp.as_i64(), close.as_f64()) else {
                continue;
            };
            let day = OffsetDateTime::from_unix_timestamp(timestamp + offset)?.date();
            let Some((numerator, denominator)) = decimal(&(close as f32).to_string()) else {
                anyhow::bail!("Yahoo Finance's close {close} is not a price");
            };
            prices.push(Close {
                day,
                currency: currency.clone(),
                price: (numerator, denominator * minor),
            });
        }
        Ok(Some(prices))
    }

    /// The answer to a GET of `url`, as text, whatever its status.
    fn get(&self, url: &str) -> anyhow::Result<(u16, String)> {
        let mut response = self.agent.get(url).call()?;
        let status = response.status().as_u16();
        Ok((status, response.body_mut().read_to_string()?))
    }
}

impl Source for YahooFinance {
    fn find(&self, isin: &str) -> anyhow::Result<Option<String>> {
        if !isin.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Ok(None);
        }
        let url = format!(
            "{}/v1/finance/search?q={isin}&quotesCount=6&newsCount=0&listsCount=0",
            self.api
        );
        let (status, body) = self.get(&url)?;
        if !(200..300).contains(&status) {
            anyhow::bail!("Yahoo Finance answered {url} with {status}");
        }
        YahooFinance::read_search(&body)
    }

    /// Asks for a day more on each side, as Yahoo Finance's days are in
    /// its exchange's time, and keeps those asked for.
    fn fetch(&self, symbol: &str, from: Date, through: Date) -> anyhow::Result<Option<Vec<Close>>> {
        let moment = |day: Date| day.midnight().assume_utc().unix_timestamp();
        let url = format!(
            "{}/v8/finance/chart/{}?interval=1d&period1={}&period2={}",
            self.api,
            symbol.replace(
                |c: char| !(c.is_ascii_alphanumeric() || ".-^=".contains(c)),
                ""
            ),
            moment(from - time::Duration::days(1)),
            moment(through + time::Duration::days(2)),
        );
        let (status, body) = self.get(&url)?;
        if !(200..300).contains(&status) && status != 400 && status != 404 {
            anyhow::bail!("Yahoo Finance answered {url} with {status}");
        }
        let mut prices = YahooFinance::read_chart(&body)?;
        if let Some(prices) = &mut prices {
            prices.retain(|close| (from..=through).contains(&close.day));
        }
        Ok(prices)
    }
}

/// A number written with a decimal point, "76.2", as an exact fraction.
fn decimal(text: &str) -> Option<(i64, i64)> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let denominator = 10_i64.checked_pow(u32::try_from(fraction.len()).ok()?)?;
    let numerator = format!("{whole}{fraction}").parse().ok()?;
    Some((numerator, denominator))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    const SEARCH_BOUVET: &str =
        include_str!("../../testdata/online-prices/yahoo-search-bouvet.json");
    const SEARCH_UNIGLOBAL: &str =
        include_str!("../../testdata/online-prices/yahoo-search-uniglobal.json");
    const SEARCH_NOTHING: &str =
        include_str!("../../testdata/online-prices/yahoo-search-nothing.json");
    /// Bouvet's prices from 31.12.2024 through 07.01.2025, as recorded.
    const CHART_BOUVET: &str =
        include_str!("../../testdata/online-prices/yahoo-chart-bouvet-new-year-2025.json");
    const CHART_BEFORE_ITS_HISTORY: &str =
        include_str!("../../testdata/online-prices/yahoo-chart-before-its-history.json");

    #[test]
    fn yahoos_search_by_isin_gives_the_first_securitys_symbol() {
        assert_eq!(
            YahooFinance::read_search(SEARCH_BOUVET).unwrap().as_deref(),
            Some("BOUV.OL")
        );
        assert_eq!(
            YahooFinance::read_search(SEARCH_UNIGLOBAL)
                .unwrap()
                .as_deref(),
            Some("0P00016L65.F")
        );
        assert_eq!(YahooFinance::read_search(SEARCH_NOTHING).unwrap(), None);
    }

    #[test]
    fn yahoos_chart_gives_each_trading_days_close_exactly_on_the_exchanges_day() {
        let closes = YahooFinance::read_chart(CHART_BOUVET).unwrap().unwrap();
        let read: Vec<(String, &str, (i64, i64))> = closes
            .iter()
            .map(|close| (close.day.to_string(), close.currency.as_str(), close.price))
            .collect();
        assert_eq!(
            read,
            [
                ("2025-01-02".to_string(), "NOK", (76, 1)),
                ("2025-01-03".to_string(), "NOK", (762, 10)),
                ("2025-01-06".to_string(), "NOK", (773, 10)),
                ("2025-01-07".to_string(), "NOK", (777, 10)),
            ]
        );
    }

    #[test]
    fn days_before_yahoos_history_have_no_prices() {
        assert_eq!(
            YahooFinance::read_chart(CHART_BEFORE_ITS_HISTORY).unwrap(),
            Some(vec![])
        );
    }

    #[test]
    fn a_symbol_yahoo_has_no_data_for_has_no_prices() {
        let answer = r#"{"chart":{"result":null,"error":{"code":"Not Found",
            "description":"No data found, symbol may be delisted"}}}"#;
        assert_eq!(YahooFinance::read_chart(answer).unwrap(), None);
        let other = r#"{"chart":{"result":null,"error":{"code":"Internal Server Error",
            "description":"Something went wrong"}}}"#;
        assert!(YahooFinance::read_chart(other).is_err());
    }

    #[test]
    fn a_day_without_a_close_is_left_out_and_pence_are_pounds() {
        let answer = r#"{"chart":{"result":[{"meta":{"currency":"GBp","gmtoffset":0},
            "timestamp":[1735804800,1735891200],
            "indicators":{"quote":[{"close":[null,1234.5]}]}}],"error":null}}"#;
        assert_eq!(
            YahooFinance::read_chart(answer).unwrap(),
            Some(vec![Close {
                day: date!(2025 - 01 - 03),
                currency: "GBP".into(),
                price: (12345, 1000),
            }])
        );
    }

    /// Asks Yahoo Finance itself: `cargo test -- --ignored`, with a
    /// connection.
    #[test]
    #[ignore = "asks Yahoo Finance over the internet"]
    fn yahoo_finance_answers_with_its_prices() {
        let yahoo = YahooFinance::new(YAHOO_FINANCE_API);
        let symbol = yahoo.find("NO0010360266").unwrap();
        assert_eq!(symbol.as_deref(), Some("BOUV.OL"));
        let closes = yahoo
            .fetch("BOUV.OL", date!(2025 - 01 - 02), date!(2025 - 01 - 03))
            .unwrap()
            .unwrap();
        let days: Vec<Date> = closes.iter().map(|close| close.day).collect();
        assert_eq!(days, [date!(2025 - 01 - 02), date!(2025 - 01 - 03)]);
        assert_eq!(closes[1].currency, "NOK");
        assert_eq!(closes[1].price, (762, 10));
    }
}
