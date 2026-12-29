//! Prices on demand (US-59): the daily prices of the securities, fetched
//! from Yahoo Finance when a view needs them and kept for good. Nothing is
//! scheduled (ADR-0007).
//!
//! A security is found by its ISIN, or KMyMoney's symbol where that is one,
//! and the symbol found is kept with it.
//! Its days are fetched from its first unit bought through its sale, or
//! through today while it is still held; the days settled are not fetched
//! again. A price of the history or a document, kept apart, wins over one
//! fetched for the same day, and one fetched over one entered by hand
//! (US-60). A security that could not be fetched is listed among the
//! things to do, with why.

use std::collections::BTreeMap;
use std::sync::Arc;

use my_money_types::{NoPrice, NoPriceReason};
use time::{Date, OffsetDateTime, macros::format_description};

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

/// Where a price kept comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The history, KMyMoney's.
    History,
    /// The bank document that prints it (US-58).
    Document(i64),
    /// Fetched online.
    Fetched,
    /// Entered by hand (US-60).
    Entered,
}

/// A price of a security kept for a day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Price {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub currency: String,
    /// One unit's price, as an exact fraction: numerator and denominator.
    pub price: (i64, i64),
    pub origin: Origin,
}

/// The prices of each of `securities` a view needs, by day: those missing
/// since its first unit was bought are fetched first and kept. What could
/// not be fetched is recorded for the things to do; the prices had are
/// given all the same.
pub async fn prices(
    ledger: &Ledger,
    securities: &[i64],
) -> anyhow::Result<BTreeMap<i64, Vec<Price>>> {
    fetch_missing(ledger, securities).await?;
    let mut prices = BTreeMap::new();
    for &security in securities {
        prices.insert(security, kept(ledger, security).await?);
    }
    Ok(prices)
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

/// Fetches the days of `securities` not kept yet. Once the source fails,
/// it is not asked again in this look.
async fn fetch_missing(ledger: &Ledger, securities: &[i64]) -> anyhow::Result<()> {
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
    let today = OffsetDateTime::now_utc().date();
    let mut reachable = true;
    for needed in needed {
        let Some(first) = &needed.first else {
            continue;
        };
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

/// The prices kept of `security`, by day: those of the history and the
/// documents; on the other days those fetched; on the days still without,
/// those entered by hand (US-60), in the security's currency.
pub async fn kept(ledger: &Ledger, security: i64) -> sqlx::Result<Vec<Price>> {
    let rows: Vec<(String, String, i64, i64, Option<i64>, String)> = sqlx::query_as(
        "SELECT date, currency, numerator, denominator, document_id, 'kept' FROM price \
         WHERE security_id = ?1 \
         UNION ALL \
         SELECT date, currency, numerator, denominator, NULL, 'fetched' FROM fetched_price \
         WHERE security_id = ?1 AND NOT EXISTS ( \
             SELECT 1 FROM price \
             WHERE price.security_id = ?1 AND price.date = fetched_price.date) \
         UNION ALL \
         SELECT date, security.currency, numerator, denominator, NULL, 'entered' \
         FROM entered_price \
         JOIN security ON security.id = entered_price.security_id \
         WHERE security_id = ?1 \
           AND NOT EXISTS (SELECT 1 FROM price \
                           WHERE price.security_id = ?1 AND price.date = entered_price.date) \
           AND NOT EXISTS (SELECT 1 FROM fetched_price \
                           WHERE fetched_price.security_id = ?1 \
                             AND fetched_price.date = entered_price.date) \
         ORDER BY 1, 2",
    )
    .bind(security)
    .fetch_all(ledger.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(day, currency, numerator, denominator, document, table)| Price {
                day,
                currency,
                price: (numerator, denominator),
                origin: match (table.as_str(), document) {
                    ("fetched", _) => Origin::Fetched,
                    ("entered", _) => Origin::Entered,
                    (_, Some(document)) => Origin::Document(document),
                    (_, None) => Origin::History,
                },
            },
        )
        .collect())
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
#[allow(clippy::inconsistent_digit_grouping)] // amounts as units and hundredths, units in millionths
pub(crate) mod tests {
    use super::*;
    use crate::history::{Account, History, Leg, Security, Trade, TradeKind, Transaction};
    use crate::test_app::{self, App};
    use std::sync::Mutex;
    use time::macros::date;

    const UNIT: i64 = 1_000_000;

    /// Yahoo Finance as the tests need it: the securities it knows, the
    /// prices it gives, what it was asked, and whether it can be reached.
    #[derive(Default)]
    pub(crate) struct Yahoo {
        symbols: Mutex<Vec<(&'static str, &'static str)>>,
        prices: Mutex<Vec<(&'static str, Date, i64)>>,
        asked: Mutex<Vec<String>>,
        offline: Mutex<bool>,
    }

    impl Yahoo {
        pub(crate) fn list(&self, isin: &'static str, symbol: &'static str) {
            self.symbols.lock().unwrap().push((isin, symbol));
        }
        /// A price of `symbol` on `day` in hundredths of a euro.
        pub(crate) fn price(&self, symbol: &'static str, day: Date, cents: i64) {
            self.prices.lock().unwrap().push((symbol, day, cents));
        }
        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
        fn reachable(&self, reachable: bool) {
            *self.offline.lock().unwrap() = !reachable;
        }
    }

    impl Source for Arc<Yahoo> {
        fn find(&self, isin: &str) -> anyhow::Result<Option<String>> {
            self.asked.lock().unwrap().push(format!("find {isin}"));
            if *self.offline.lock().unwrap() {
                anyhow::bail!("no connection");
            }
            let symbols = self.symbols.lock().unwrap();
            Ok(symbols
                .iter()
                .find(|(listed, _)| *listed == isin)
                .map(|(_, symbol)| symbol.to_string()))
        }
        fn fetch(
            &self,
            symbol: &str,
            from: Date,
            through: Date,
        ) -> anyhow::Result<Option<Vec<Close>>> {
            self.asked
                .lock()
                .unwrap()
                .push(format!("fetch {symbol} {from} {through}"));
            if *self.offline.lock().unwrap() {
                anyhow::bail!("no connection");
            }
            if !self
                .symbols
                .lock()
                .unwrap()
                .iter()
                .any(|(_, s)| *s == symbol)
                || symbol == "DELISTED.F"
            {
                return Ok(None);
            }
            Ok(Some(
                self.prices
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(priced, day, _)| *priced == symbol && (from..=through).contains(day))
                    .map(|(_, day, cents)| Close {
                        day: *day,
                        currency: "EUR".into(),
                        price: (*cents, 100),
                    })
                    .collect(),
            ))
        }
    }

    fn trade(date: &str, security: usize, kind: TradeKind, units: i64) -> Transaction {
        Transaction {
            date: date.into(),
            payee: None,
            legs: vec![Leg {
                account: 0,
                amount: -units / 10_000,
                statement_text: None,
            }],
            splits: vec![],
            trades: vec![Trade {
                depot: 1,
                security,
                kind,
                units,
                amount: units / 10_000,
                currency: "EUR".into(),
            }],
            opening: false,
        }
    }

    fn account(name: &str, depot: bool) -> Account {
        Account {
            name: name.into(),
            currency: "EUR".into(),
            bank: Some("ING".into()),
            closed: false,
            depot,
            loan: false,
            number: None,
            iban: None,
        }
    }

    // The positions in the history's list of securities.
    const SOLD: usize = 0;
    const HELD: usize = 1;

    /// A history of a fund bought and sold, and one bought and held.
    fn history() -> History {
        let security = |name: &str| Security {
            name: name.into(),
            symbol: None,
            currency: "EUR".into(),
        };
        History {
            accounts: vec![account("Diba Giro", false), account("DiBa Depot", true)],
            categories: vec![],
            securities: vec![security("Fonds A"), security("Fonds B")],
            prices: vec![],
            transactions: vec![
                trade("2025-01-06", SOLD, TradeKind::Buy, 10 * UNIT),
                trade("2025-01-08", SOLD, TradeKind::Sell, -10 * UNIT),
                trade("2025-02-03", HELD, TradeKind::Buy, 5 * UNIT),
            ],
        }
    }

    /// The app over a ledger holding `history()`, fetching its prices from
    /// a fake Yahoo Finance, and the ids of its two securities, each with
    /// an ISIN.
    async fn app() -> (App, Arc<Yahoo>, [i64; 2]) {
        let yahoo = Arc::new(Yahoo::default());
        let app = test_app::app_with_prices(&history(), OnlinePrices::new(yahoo.clone())).await;
        let mut ids = [0; 2];
        for (id, (name, isin)) in ids
            .iter_mut()
            .zip([("Fonds A", "DE0000000011"), ("Fonds B", "DE0000000029")])
        {
            *id = sqlx::query_scalar("UPDATE security SET isin = ? WHERE name = ? RETURNING id")
                .bind(isin)
                .bind(name)
                .fetch_one(app.ledger.pool())
                .await
                .unwrap();
        }
        (app, yahoo, ids)
    }

    /// Each price as (day, cents, origin).
    fn days(prices: &[Price]) -> Vec<(&str, i64, Origin)> {
        prices
            .iter()
            .map(|price| {
                assert_eq!(price.currency, "EUR");
                assert_eq!(price.price.1, 100);
                (price.day.as_str(), price.price.0, price.origin)
            })
            .collect()
    }

    #[tokio::test]
    async fn a_sold_securitys_days_from_its_first_buy_through_its_sale_are_fetched_once() {
        let (app, yahoo, [sold, _]) = app().await;
        let ledger = &app.ledger;
        yahoo.list("DE0000000011", "0P0000A.F");
        yahoo.price("0P0000A.F", date!(2025 - 01 - 03), 99_00);
        yahoo.price("0P0000A.F", date!(2025 - 01 - 06), 100_00);
        yahoo.price("0P0000A.F", date!(2025 - 01 - 07), 101_00);
        yahoo.price("0P0000A.F", date!(2025 - 01 - 08), 102_00);
        yahoo.price("0P0000A.F", date!(2025 - 01 - 09), 103_00);

        let prices = super::prices(ledger, &[sold]).await.unwrap();

        assert_eq!(
            days(&prices[&sold]),
            [
                ("2025-01-06", 100_00, Origin::Fetched),
                ("2025-01-07", 101_00, Origin::Fetched),
                ("2025-01-08", 102_00, Origin::Fetched),
            ]
        );
        assert_eq!(
            yahoo.asked(),
            ["find DE0000000011", "fetch 0P0000A.F 2025-01-06 2025-01-08"]
        );
        let again = super::prices(ledger, &[sold]).await.unwrap();
        assert_eq!(again, prices);
        assert_eq!(
            yahoo.asked().len(),
            2,
            "the days kept are not fetched again"
        );
        let symbol: Option<String> =
            sqlx::query_scalar("SELECT yahoo_symbol FROM security WHERE id = ?")
                .bind(sold)
                .fetch_one(ledger.pool())
                .await
                .unwrap();
        assert_eq!(symbol.as_deref(), Some("0P0000A.F"));
        assert_eq!(not_fetched(ledger).await.unwrap(), []);
    }

    #[tokio::test]
    async fn a_held_securitys_days_are_fetched_through_today_and_its_last_week_again_as_prices_come_late()
     {
        let (app, yahoo, [_, held]) = app().await;
        let today = OffsetDateTime::now_utc().date();
        let yesterday = today.previous_day().unwrap();
        yahoo.list("DE0000000029", "0P0000B.F");
        yahoo.price("0P0000B.F", date!(2025 - 02 - 03), 50_00);
        yahoo.price("0P0000B.F", yesterday, 60_00);

        let prices = super::prices(&app.ledger, &[held]).await.unwrap();
        assert_eq!(
            days(&prices[&held]),
            [
                ("2025-02-03", 50_00, Origin::Fetched),
                (
                    yesterday.format(DAY_FORMAT).unwrap().as_str(),
                    60_00,
                    Origin::Fetched
                ),
            ]
        );
        yahoo.price("0P0000B.F", today, 61_00);
        let week_ago = today - time::Duration::days(7);
        yahoo.price("0P0000B.F", week_ago, 55_00);
        let prices = super::prices(&app.ledger, &[held]).await.unwrap();

        assert_eq!(prices[&held].last().unwrap().price, (61_00, 100));
        assert!(
            prices[&held]
                .iter()
                .any(|price| price.price == (55_00, 100))
        );
        assert_eq!(
            yahoo.asked()[1..],
            [
                format!("fetch 0P0000B.F 2025-02-03 {today}"),
                format!("fetch 0P0000B.F {week_ago} {today}"),
            ]
        );
    }

    #[tokio::test]
    async fn a_price_of_the_history_or_a_document_wins_over_one_fetched_for_the_same_day() {
        let (app, yahoo, [sold, _]) = app().await;
        yahoo.list("DE0000000011", "0P0000A.F");
        for (day, cents) in [
            (date!(2025 - 01 - 06), 100_00),
            (date!(2025 - 01 - 07), 101_00),
            (date!(2025 - 01 - 08), 102_00),
        ] {
            yahoo.price("0P0000A.F", day, cents);
        }
        let document = test_app::another_bank_document(1);
        test_app::upload(&app, &[("document.pdf", &document)]).await;
        let document = test_app::id_of(&app, &document).await;
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator, document_id) \
             VALUES (?1, '2025-01-06', 'EUR', 9_950, 100, NULL), \
                    (?1, '2025-01-08', 'EUR', 10_150, 100, ?2)",
        )
        .bind(sold)
        .bind(document)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        let prices = super::prices(&app.ledger, &[sold]).await.unwrap();

        assert_eq!(
            days(&prices[&sold]),
            [
                ("2025-01-06", 99_50, Origin::History),
                ("2025-01-07", 101_00, Origin::Fetched),
                ("2025-01-08", 101_50, Origin::Document(document)),
            ]
        );
    }

    #[tokio::test]
    async fn a_price_entered_by_hand_counts_only_on_a_day_no_other_source_has_one() {
        let (app, yahoo, [sold, _]) = app().await;
        yahoo.list("DE0000000011", "0P0000A.F");
        yahoo.price("0P0000A.F", date!(2025 - 01 - 07), 101_00);
        let document = test_app::another_bank_document(1);
        test_app::upload(&app, &[("document.pdf", &document)]).await;
        let document = test_app::id_of(&app, &document).await;
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator, document_id) \
             VALUES (?1, '2025-01-06', 'USD', 9_950, 100, NULL), \
                    (?1, '2025-01-08', 'EUR', 10_150, 100, ?2)",
        )
        .bind(sold)
        .bind(document)
        .execute(app.ledger.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO entered_price (security_id, date, numerator, denominator) \
             VALUES (?1, '2025-01-06', 1, 1), (?1, '2025-01-07', 2, 1), \
                    (?1, '2025-01-08', 3, 1), (?1, '2025-01-09', 10_250, 100)",
        )
        .bind(sold)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        let prices = super::prices(&app.ledger, &[sold]).await.unwrap();

        let days: Vec<(&str, &str, (i64, i64), Origin)> = prices[&sold]
            .iter()
            .map(|price| {
                (
                    price.day.as_str(),
                    price.currency.as_str(),
                    price.price,
                    price.origin,
                )
            })
            .collect();
        assert_eq!(
            days,
            [
                // The history's, in another currency, still wins.
                ("2025-01-06", "USD", (99_50, 100), Origin::History),
                ("2025-01-07", "EUR", (101_00, 100), Origin::Fetched),
                (
                    "2025-01-08",
                    "EUR",
                    (101_50, 100),
                    Origin::Document(document)
                ),
                // In the security's currency.
                ("2025-01-09", "EUR", (102_50, 100), Origin::Entered),
            ]
        );
    }

    #[tokio::test]
    async fn a_security_not_found_or_without_an_isin_is_listed_with_why() {
        let (app, yahoo, [sold, held]) = app().await;
        sqlx::query("UPDATE security SET isin = NULL WHERE id = ?")
            .bind(held)
            .execute(app.ledger.pool())
            .await
            .unwrap();

        let prices = super::prices(&app.ledger, &[sold, held]).await.unwrap();

        assert_eq!(prices[&sold], []);
        assert_eq!(prices[&held], []);
        assert_eq!(yahoo.asked(), ["find DE0000000011"]);
        assert_eq!(
            not_fetched(&app.ledger).await.unwrap(),
            [
                NoPrice {
                    security: "Fonds A".into(),
                    reason: NoPriceReason::NotFound,
                },
                NoPrice {
                    security: "Fonds B".into(),
                    reason: NoPriceReason::NoIsin,
                },
            ]
        );
    }

    #[tokio::test]
    async fn a_symbol_without_prices_is_not_found_and_the_next_security_is_still_fetched() {
        let (app, yahoo, [sold, held]) = app().await;
        yahoo.list("DE0000000011", "DELISTED.F");
        yahoo.list("DE0000000029", "0P0000B.F");
        yahoo.price("0P0000B.F", date!(2025 - 02 - 03), 50_00);

        let prices = super::prices(&app.ledger, &[sold, held]).await.unwrap();

        assert_eq!(
            days(&prices[&held]),
            [("2025-02-03", 50_00, Origin::Fetched)]
        );
        assert_eq!(
            not_fetched(&app.ledger).await.unwrap(),
            [NoPrice {
                security: "Fonds A".into(),
                reason: NoPriceReason::NotFound,
            }]
        );
    }

    #[tokio::test]
    async fn a_failing_fetch_is_listed_the_view_gets_the_prices_kept_and_the_next_look_tries_again()
    {
        let (app, yahoo, [sold, held]) = app().await;
        yahoo.list("DE0000000011", "0P0000A.F");
        yahoo.list("DE0000000029", "0P0000B.F");
        yahoo.price("0P0000A.F", date!(2025 - 01 - 07), 101_00);
        yahoo.price("0P0000B.F", date!(2025 - 02 - 03), 50_00);
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator) \
             VALUES (?, '2025-01-06', 'EUR', 9_950, 100)",
        )
        .bind(sold)
        .execute(app.ledger.pool())
        .await
        .unwrap();
        yahoo.reachable(false);

        let offline = super::prices(&app.ledger, &[sold, held]).await.unwrap();

        assert_eq!(
            days(&offline[&sold]),
            [("2025-01-06", 99_50, Origin::History)]
        );
        assert_eq!(
            yahoo.asked(),
            ["find DE0000000011"],
            "asked once, then no more"
        );
        let failed = |security: &str| NoPrice {
            security: security.into(),
            reason: NoPriceReason::Failed,
        };
        assert_eq!(
            not_fetched(&app.ledger).await.unwrap(),
            [failed("Fonds A"), failed("Fonds B")]
        );

        yahoo.reachable(true);
        let online = super::prices(&app.ledger, &[sold, held]).await.unwrap();

        assert_eq!(
            days(&online[&sold]),
            [
                ("2025-01-06", 99_50, Origin::History),
                ("2025-01-07", 101_00, Origin::Fetched),
            ]
        );
        assert_eq!(
            days(&online[&held]),
            [("2025-02-03", 50_00, Origin::Fetched)]
        );
        assert_eq!(not_fetched(&app.ledger).await.unwrap(), []);
    }

    #[tokio::test]
    async fn a_security_without_an_isin_is_found_by_kmymoneys_symbol_when_that_is_one() {
        let (app, yahoo, [sold, held]) = app().await;
        sqlx::query(
            "UPDATE security SET isin = NULL, \
                 symbol = CASE id WHEN ?1 THEN 'FR0010135103' ELSE 'FONDIROPA' END",
        )
        .bind(sold)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        super::prices(&app.ledger, &[sold, held]).await.unwrap();

        assert_eq!(yahoo.asked(), ["find FR0010135103"]);
        assert_eq!(
            not_fetched(&app.ledger).await.unwrap()[1],
            NoPrice {
                security: "Fonds B".into(),
                reason: NoPriceReason::NoIsin,
            }
        );
    }

    #[tokio::test]
    async fn a_trade_before_the_days_fetched_has_only_the_days_before_them_fetched() {
        let (app, yahoo, [sold, _]) = app().await;
        yahoo.list("DE0000000011", "0P0000A.F");
        super::prices(&app.ledger, &[sold]).await.unwrap();
        // The buy turns out to have been a month earlier.
        sqlx::query("UPDATE txn SET date = '2024-12-02' WHERE date = '2025-01-06'")
            .execute(app.ledger.pool())
            .await
            .unwrap();

        super::prices(&app.ledger, &[sold]).await.unwrap();

        assert_eq!(
            yahoo.asked(),
            [
                "find DE0000000011",
                "fetch 0P0000A.F 2025-01-06 2025-01-08",
                "fetch 0P0000A.F 2024-12-02 2025-01-05",
            ]
        );
    }

    const SEARCH_BOUVET: &str = include_str!("../testdata/online-prices/yahoo-search-bouvet.json");
    const SEARCH_UNIGLOBAL: &str =
        include_str!("../testdata/online-prices/yahoo-search-uniglobal.json");
    const SEARCH_NOTHING: &str =
        include_str!("../testdata/online-prices/yahoo-search-nothing.json");
    /// Bouvet's prices from 31.12.2024 through 07.01.2025, as recorded.
    const CHART_BOUVET: &str =
        include_str!("../testdata/online-prices/yahoo-chart-bouvet-new-year-2025.json");
    const CHART_BEFORE_ITS_HISTORY: &str =
        include_str!("../testdata/online-prices/yahoo-chart-before-its-history.json");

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
