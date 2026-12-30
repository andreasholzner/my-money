//! Exchange rates on demand (US-45): Norges Bank's daily reference rates
//! against NOK, fetched when a match or a view needs one and kept for good.
//! Nothing is scheduled (ADR-0007).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use time::{Date, Duration, macros::format_description};

use crate::ledger::Ledger;
use my_money_types::Money;

/// How far before a day a rate is looked for: the last banking day before
/// it lies within, over Easter or Christmas too.
const LOOK_BACK: Duration = Duration::days(14);

const DAY_FORMAT: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day]");

/// Norges Bank's rates of a currency against NOK, from one day through
/// another: the banking days in it, each with its rate. Blocking, run off the
/// async threads; fails when Norges Bank cannot be reached.
pub trait Source: Send + Sync + 'static {
    fn fetch(&self, currency: &str, from: Date, through: Date)
    -> anyhow::Result<Vec<(Date, Rate)>>;
}

/// NOK for one unit of a currency: a decimal, as Norges Bank publishes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    /// The digits, without the decimal point.
    digits: i64,
    /// How many of them follow the decimal point.
    scale: u32,
}

impl Rate {
    /// NOK for one NOK.
    pub const ONE: Rate = Rate {
        digits: 1,
        scale: 0,
    };

    /// The rate written `text` (`12.0205`), published for 10^`unit_mult`
    /// units of the currency (Norges Bank's `UNIT_MULT`: 2 for SEK, whose
    /// rate is per 100).
    pub fn parse(text: &str, unit_mult: u32) -> anyhow::Result<Rate> {
        let text = text.trim();
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || !fraction.bytes().all(|b| b.is_ascii_digit())
        {
            anyhow::bail!("{text:?} is not a rate");
        }
        let digits: i64 = format!("{whole}{fraction}").parse()?;
        if digits == 0 {
            anyhow::bail!("{text:?} is not a rate");
        }
        let mut rate = Rate {
            digits,
            scale: u32::try_from(fraction.len())? + unit_mult,
        };
        while rate.scale > 0 && rate.digits % 10 == 0 {
            rate.digits /= 10;
            rate.scale -= 1;
        }
        Ok(rate)
    }

    /// `amount` of the currency in NOK, times 10^`scale` beyond the
    /// amount's own minor units, so two can be compared exactly: `scale`
    /// is at least [`Rate::scale`] of each.
    pub fn nok_of(self, amount: i64, scale: u32) -> i128 {
        i128::from(amount) * i128::from(self.digits) * 10i128.pow(scale.saturating_sub(self.scale))
    }

    /// `amount` of a currency worth `from` NOK a unit, in minor units of one
    /// worth `to` (US-53): through NOK, to the nearest minor unit, a half
    /// away from zero. Both have two decimals, as every currency the app
    /// shows.
    pub fn convert(amount: i64, from: Rate, to: Rate) -> i64 {
        let (numerator, denominator) = Rate::ratio(from, to);
        let numerator = i128::from(amount) * numerator;
        let rounded = (2 * numerator.abs() + denominator) / (2 * denominator);
        let rounded = if numerator < 0 { -rounded } else { rounded };
        i64::try_from(rounded).unwrap_or(if rounded < 0 { i64::MIN } else { i64::MAX })
    }

    /// Units of a currency worth `to` NOK for one unit of a currency worth
    /// `from`, as a fraction with a positive denominator.
    fn ratio(from: Rate, to: Rate) -> (i128, i128) {
        (
            i128::from(from.digits) * 10i128.pow(to.scale),
            i128::from(to.digits) * 10i128.pow(from.scale),
        )
    }

    /// How many digits of the rate follow the decimal point.
    pub fn scale(self) -> u32 {
        self.scale
    }
}

impl std::fmt::Display for Rate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let digits = format!("{:0>width$}", self.digits, width = self.scale as usize + 1);
        let (whole, fraction) = digits.split_at(digits.len() - self.scale as usize);
        if fraction.is_empty() {
            write!(f, "{whole}")
        } else {
            write!(f, "{whole}.{fraction}")
        }
    }
}

/// Where the exchange rates the ledger does not keep come from; they are
/// had through a [`Session`]. Clones share the source.
#[derive(Clone)]
pub struct ExchangeRates {
    source: Arc<dyn Source>,
}

impl ExchangeRates {
    pub fn new(source: impl Source) -> ExchangeRates {
        ExchangeRates {
            source: Arc::new(source),
        }
    }

    /// Rates without a source to fetch them from: as if Norges Bank could
    /// never be reached. Only those kept already are had.
    pub fn without_source() -> ExchangeRates {
        ExchangeRates::new(NoSource)
    }
}

/// The exchange rates for one look at a screen or one change to the ledger
/// ([`Ledger::rates`]): each currency asked of Norges Bank at most once a
/// batch, unless the ledger keeps every day the batch needs, and then from
/// the first of them through yesterday at least, so later looks find theirs
/// kept.
/// Once Norges Bank cannot be reached, it is not asked again: only the rates
/// kept are had, until the next look takes a new session.
pub struct Session<'a> {
    ledger: &'a Ledger,
    reachable: bool,
}

/// The rates of currencies on days a [`Session::look_up`] was asked for.
#[derive(Debug, Default)]
pub struct LookedUp {
    pub known: HashMap<(String, Date), Rate>,
    /// Those Norges Bank could not be reached for: they come once it can.
    pub unreachable: BTreeSet<(String, Date)>,
}

/// The rates a conversion of one amount needs.
enum Rates {
    /// Its amount is zero, or already in the currency converted to.
    NoneNeeded,
    /// NOK for one unit of its currency, and of the one converted to.
    Had { from: Rate, to: Rate },
    /// Norges Bank publishes none, or could not be reached.
    Missing,
}

/// What a session found for a currency on a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Rate(Rate),
    /// Norges Bank could not be reached: the rate comes once it can.
    Unreachable,
    /// Norges Bank publishes none on or shortly before the day.
    NotPublished,
}

impl<'a> Session<'a> {
    pub(crate) fn new(ledger: &'a Ledger) -> Session<'a> {
        Session {
            ledger,
            reachable: true,
        }
    }

    /// Each of `amounts` in the currency `to` at the rates of its own day,
    /// through NOK; `None` where a rate is missing. An amount of zero, or one
    /// already in `to`, needs none.
    pub async fn convert(&mut self, amounts: &[(Money, Date)], to: &str) -> Vec<Option<i64>> {
        let wanted = amounts
            .iter()
            .map(|(money, day)| (money.amount != 0).then_some((money.currency.as_str(), *day)));
        let rates = self.rates(wanted, to).await;
        amounts
            .iter()
            .zip(rates)
            .map(|((money, _), rates)| match rates {
                Rates::NoneNeeded => Some(money.amount),
                Rates::Had { from, to } => Some(Rate::convert(money.amount, from, to)),
                Rates::Missing => None,
            })
            .collect()
    }

    /// Each of `prices`, a fraction of its currency on its day, in the
    /// currency `to` at that day's rates, through NOK, exactly and in lowest
    /// terms; `None` where a rate is missing. A price of zero, or one already
    /// in `to`, needs none.
    pub async fn convert_exact(
        &mut self,
        prices: &[((i128, i128), String, Date)],
        to: &str,
    ) -> Vec<Option<(i128, i128)>> {
        let wanted = prices.iter().map(|((numerator, _), currency, day)| {
            (*numerator != 0).then_some((currency.as_str(), *day))
        });
        let rates = self.rates(wanted, to).await;
        prices
            .iter()
            .zip(rates)
            .map(|(&(price, _, _), rates)| match rates {
                Rates::NoneNeeded => Some(lowest_terms(price)),
                Rates::Had { from, to } => {
                    let (numerator, denominator) = Rate::ratio(from, to);
                    Some(lowest_terms((price.0 * numerator, price.1 * denominator)))
                }
                Rates::Missing => None,
            })
            .collect()
    }

    /// For each of `wanted`, a currency on a day, its rate and that of `to`
    /// on the day; none are needed where nothing is wanted or the currency is
    /// `to`.
    async fn rates<'w>(
        &mut self,
        wanted: impl Iterator<Item = Option<(&'w str, Date)>>,
        to: &str,
    ) -> Vec<Rates> {
        let wanted: Vec<Option<(&str, Date)>> = wanted
            .map(|wanted| wanted.filter(|(currency, _)| *currency != to))
            .collect();
        let needed = wanted
            .iter()
            .flatten()
            .flat_map(|(currency, day)| [(currency.to_string(), *day), (to.to_string(), *day)]);
        let found = self.find(needed).await;
        let rate = |code: &str, day: Date| match found.get(&(code.to_string(), day)) {
            Some(Found::Rate(rate)) => Some(*rate),
            _ => None,
        };
        wanted
            .into_iter()
            .map(|wanted| match wanted {
                None => Rates::NoneNeeded,
                Some((currency, day)) => match (rate(currency, day), rate(to, day)) {
                    (Some(from), Some(to)) => Rates::Had { from, to },
                    _ => Rates::Missing,
                },
            })
            .collect()
    }

    /// The rates of the currencies on the days `needed`, for matching
    /// transfers between currencies (US-46): those had, and those Norges Bank
    /// could not be reached for. A currency it publishes no rate for is in
    /// neither.
    pub async fn look_up(&mut self, needed: impl IntoIterator<Item = (String, Date)>) -> LookedUp {
        let mut looked_up = LookedUp::default();
        for (needed, found) in self.find(needed).await {
            match found {
                Found::Rate(rate) => {
                    looked_up.known.insert(needed, rate);
                }
                Found::Unreachable => {
                    looked_up.unreachable.insert(needed);
                }
                Found::NotPublished => {}
            }
        }
        looked_up
    }

    /// The rate of each currency on each of its days in `needed`.
    async fn find(
        &mut self,
        needed: impl IntoIterator<Item = (String, Date)>,
    ) -> HashMap<(String, Date), Found> {
        let mut by_currency: BTreeMap<String, BTreeSet<Date>> = BTreeMap::new();
        for (currency, day) in needed {
            by_currency.entry(currency).or_default().insert(day);
        }
        let mut found = HashMap::new();
        for (currency, days) in by_currency {
            let (Some(&first), Some(&last)) = (days.first(), days.last()) else {
                continue;
            };
            if currency == "NOK" {
                found.extend(
                    days.iter()
                        .map(|day| ((currency.clone(), *day), Found::Rate(Rate::ONE))),
                );
                continue;
            }
            let kept = kept_over(self.ledger, &currency, first, last)
                .await
                .unwrap_or_else(|error| {
                    tracing::error!("Reading the rates of {currency} failed: {error:#}");
                    BTreeMap::new()
                });
            let published = if days.iter().all(|day| kept.contains_key(day)) || !self.reachable {
                None
            } else {
                // Through yesterday at least: a later look needing a day
                // since then finds it kept.
                let yesterday = self.ledger.today() - Duration::days(1);
                let through = last.max(yesterday);
                let published = fetch(self.ledger, &currency, first - LOOK_BACK, through).await;
                if published.is_none() {
                    self.reachable = false;
                }
                published
            };
            for day in days {
                let rate = match (kept.get(&day), &published) {
                    (Some(rate), _) => Found::Rate(*rate),
                    (None, Some(published)) => published
                        .iter()
                        .rev()
                        .find(|(banking_day, _)| (day - LOOK_BACK..=day).contains(banking_day))
                        .map_or(Found::NotPublished, |(_, rate)| Found::Rate(*rate)),
                    (None, None) => Found::Unreachable,
                };
                found.insert((currency.clone(), day), rate);
            }
        }
        found
    }
}

/// `numerator` / `denominator` in lowest terms, its denominator positive.
fn lowest_terms((numerator, denominator): (i128, i128)) -> (i128, i128) {
    let (mut a, mut b) = (numerator.unsigned_abs(), denominator.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let divisor = i128::try_from(a.max(1)).unwrap_or(1) * denominator.signum();
    (numerator / divisor, denominator / divisor)
}

/// The rates of `currency` Norges Bank publishes from `from` through
/// `through`, in order, kept in `ledger` for each day that is over; `None`
/// when Norges Bank cannot be reached.
async fn fetch(
    ledger: &Ledger,
    currency: &str,
    from: Date,
    through: Date,
) -> Option<Vec<(Date, Rate)>> {
    let source = Arc::clone(&ledger.exchange_rates().source);
    let asked = currency.to_string();
    let fetched = tokio::task::spawn_blocking(move || source.fetch(&asked, from, through)).await;
    let mut published = match fetched {
        Ok(Ok(published)) => published,
        Ok(Err(error)) => {
            tracing::warn!("Fetching the rates of {currency} failed: {error:#}");
            return None;
        }
        Err(error) => {
            tracing::error!("Fetching the rates of {currency} failed: {error}");
            return None;
        }
    };
    published.retain(|(banking_day, _)| (from..=through).contains(banking_day));
    published.sort_by_key(|(banking_day, _)| *banking_day);
    if let Err(error) = keep(ledger, currency, from, through, &published).await {
        tracing::error!("Keeping the rates of {currency} failed: {error:#}");
    }
    Some(published)
}

/// No source of rates: what [`ExchangeRates::without_source`] asks.
struct NoSource;

impl Source for NoSource {
    fn fetch(&self, currency: &str, _: Date, _: Date) -> anyhow::Result<Vec<(Date, Rate)>> {
        anyhow::bail!("no source of exchange rates to fetch {currency} from")
    }
}

/// Norges Bank's open data API.
pub const NORGES_BANK_API: &str = "https://data.norges-bank.no/api";

/// How long one request to Norges Bank may take: what needs the rate waits
/// for it.
const NORGES_BANK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Norges Bank's open data API at `api` (`https://data.norges-bank.no/api`):
/// its daily exchange rates (`EXR`), in CSV.
pub struct NorgesBank {
    api: String,
    agent: ureq::Agent,
}

impl NorgesBank {
    pub fn new(api: &str) -> NorgesBank {
        NorgesBank {
            api: api.trim_end_matches('/').to_string(),
            agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(NORGES_BANK_TIMEOUT))
                .build()
                .into(),
        }
    }

    /// The rates of `currency` in Norges Bank's CSV answer `csv`: its rows
    /// separated by `;`, the columns named in the first, a rate per
    /// 10^`UNIT_MULT` units.
    fn read(csv: &str, currency: &str) -> anyhow::Result<Vec<(Date, Rate)>> {
        let mut lines = csv.lines().filter(|line| !line.trim().is_empty());
        let header: Vec<&str> = lines.next().unwrap_or_default().split(';').collect();
        let column = |name: &str| {
            header
                .iter()
                .position(|column| column.trim() == name)
                .ok_or_else(|| anyhow::anyhow!("Norges Bank's answer has no column {name}"))
        };
        let (base, unit_mult, period, value) = (
            column("BASE_CUR")?,
            column("UNIT_MULT")?,
            column("TIME_PERIOD")?,
            column("OBS_VALUE")?,
        );
        let mut rates = Vec::new();
        for line in lines {
            let row: Vec<&str> = line.split(';').map(str::trim).collect();
            let field = |i: usize| {
                row.get(i)
                    .copied()
                    .ok_or_else(|| anyhow::anyhow!("Norges Bank's row {line:?} is short"))
            };
            if field(base)? != currency {
                continue;
            }
            let day = Date::parse(field(period)?, DAY_FORMAT)?;
            let rate = Rate::parse(field(value)?, field(unit_mult)?.parse()?)?;
            rates.push((day, rate));
        }
        Ok(rates)
    }
}

impl Source for NorgesBank {
    /// Asks for the business days' spot rates of `currency` in NOK; Norges
    /// Bank answers 404 when it has none in the period.
    fn fetch(
        &self,
        currency: &str,
        from: Date,
        through: Date,
    ) -> anyhow::Result<Vec<(Date, Rate)>> {
        if !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Ok(Vec::new());
        }
        let url = format!(
            "{}/data/EXR/B.{currency}.NOK.SP?format=csv&locale=en&startPeriod={}&endPeriod={}",
            self.api,
            from.format(DAY_FORMAT)?,
            through.format(DAY_FORMAT)?,
        );
        let mut response = self.agent.get(&url).call()?;
        let status = response.status();
        if status == 404 {
            return Ok(Vec::new());
        }
        if !status.is_success() {
            anyhow::bail!("Norges Bank answered {url} with {status}");
        }
        NorgesBank::read(&response.body_mut().read_to_string()?, currency)
    }
}

/// The rates kept for `currency` from `from` through `through`, by day.
async fn kept_over(
    ledger: &Ledger,
    currency: &str,
    from: Date,
    through: Date,
) -> anyhow::Result<BTreeMap<Date, Rate>> {
    let kept: Vec<(String, String)> = sqlx::query_as(
        "SELECT day, nok_per_unit FROM exchange_rate WHERE currency = ? AND day BETWEEN ? AND ?",
    )
    .bind(currency)
    .bind(from.format(DAY_FORMAT)?)
    .bind(through.format(DAY_FORMAT)?)
    .fetch_all(ledger.pool())
    .await?;
    kept.into_iter()
        .map(|(day, rate)| Ok((Date::parse(&day, DAY_FORMAT)?, Rate::parse(&rate, 0)?)))
        .collect()
}

/// Keeps the rate of every day from `from` through `through` that follows
/// from `published`, the banking days among them in order: each day from the
/// first banking day on, if the day is over, so its rate is final.
async fn keep(
    ledger: &Ledger,
    currency: &str,
    from: Date,
    through: Date,
    published: &[(Date, Rate)],
) -> anyhow::Result<()> {
    let today = ledger.today();
    let mut tx = ledger.pool().begin().await?;
    let mut last = None;
    let mut banking = published.iter().peekable();
    let mut day = from;
    while day <= through && day < today {
        while let Some((banking_day, rate)) =
            banking.next_if(|(banking_day, _)| *banking_day <= day)
        {
            last = Some((*banking_day, *rate));
        }
        if let Some((banking_day, rate)) = last {
            sqlx::query(
                "INSERT OR IGNORE INTO exchange_rate (currency, day, nok_per_unit, banking_day) \
                 VALUES (?, ?, ?, ?)",
            )
            .bind(currency)
            .bind(day.format(DAY_FORMAT)?)
            .bind(rate.to_string())
            .bind(banking_day.format(DAY_FORMAT)?)
            .execute(&mut *tx)
            .await?;
        }
        day = day.next_day().expect("a day before today has a next");
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
pub(crate) mod tests {
    use super::*;
    use crate::ledger::Ledger;
    use std::sync::Mutex;
    use time::macros::date;

    /// Norges Bank as the tests need it: the rates it publishes, each request
    /// it is asked, and whether it can be reached.
    #[derive(Default)]
    pub(crate) struct Bank {
        published: Mutex<Vec<(&'static str, Date, &'static str)>>,
        asked: Mutex<Vec<(String, Date, Date)>>,
        offline: Mutex<bool>,
    }

    impl Bank {
        pub(crate) fn publish(
            &self,
            currency: &'static str,
            day: Date,
            nok_per_unit: &'static str,
        ) {
            self.published
                .lock()
                .unwrap()
                .push((currency, day, nok_per_unit));
        }
        pub(crate) fn requests(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
        pub(crate) fn reachable(&self, reachable: bool) {
            *self.offline.lock().unwrap() = !reachable;
        }
    }

    impl Source for Arc<Bank> {
        fn fetch(
            &self,
            currency: &str,
            from: Date,
            through: Date,
        ) -> Result<Vec<(Date, Rate)>, anyhow::Error> {
            self.asked
                .lock()
                .unwrap()
                .push((currency.to_string(), from, through));
            if *self.offline.lock().unwrap() {
                anyhow::bail!("no connection");
            }
            Ok(self
                .published
                .lock()
                .unwrap()
                .iter()
                .filter(|(c, day, _)| *c == currency && (from..=through).contains(day))
                .map(|(_, day, rate)| (*day, Rate::parse(rate, 0).unwrap()))
                .collect())
        }
    }

    /// `amount` minor units of `currency` on `day`.
    fn on(amount: i64, currency: &str, day: Date) -> (Money, Date) {
        let currency = currency.to_string();
        (Money { currency, amount }, day)
    }

    /// A ledger fetching its rates from a fake Norges Bank.
    async fn ledger() -> (Ledger, Arc<Bank>, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let bank = Arc::new(Bank::default());
        let ledger = Ledger::open(data.path())
            .await
            .unwrap()
            .with_exchange_rates(ExchangeRates::new(bank.clone()));
        (ledger, bank, data)
    }

    #[tokio::test]
    async fn amounts_over_many_days_are_converted_at_each_days_rate_with_one_request() {
        let (ledger, bank, _data) = ledger().await;
        bank.publish("EUR", date!(2025 - 03 - 03), "11.70");
        bank.publish("EUR", date!(2025 - 03 - 31), "11.40");

        let converted = ledger
            .rates()
            .convert(
                &[
                    on(100_00, "EUR", date!(2025 - 03 - 03)),
                    on(-10_00, "EUR", date!(2025 - 03 - 17)),
                    on(100_00, "EUR", date!(2025 - 03 - 31)),
                ],
                "NOK",
            )
            .await;

        assert_eq!(converted, [Some(1_170_00), Some(-117_00), Some(1_140_00)]);
        assert_eq!(bank.requests(), 1);
        let again = ledger
            .rates()
            .convert(&[on(1_00, "EUR", date!(2025 - 03 - 20))], "NOK")
            .await;
        assert_eq!(again, [Some(11_70)]);
        assert_eq!(bank.requests(), 1, "a later look finds the rates kept");
    }

    #[tokio::test]
    async fn an_amount_is_converted_through_nok_and_a_later_look_finds_the_rates_kept() {
        let (ledger, bank, _data) = ledger().await;
        bank.publish("EUR", date!(2025 - 04 - 14), "12.0205");
        bank.publish("SEK", date!(2025 - 04 - 14), "1.0921");
        let amounts = [on(100_00, "SEK", date!(2025 - 04 - 14))];

        // 100 SEK are 109.21 NOK, which are 9.0853 EUR.
        assert_eq!(ledger.rates().convert(&amounts, "EUR").await, [Some(9_09)]);
        let asked = bank.requests();
        assert_eq!(ledger.rates().convert(&amounts, "EUR").await, [Some(9_09)]);
        assert_eq!(bank.requests(), asked, "the rates were kept");
    }

    #[tokio::test]
    async fn a_price_is_converted_exactly_through_nok_at_its_days_rates() {
        let (ledger, bank, _data) = ledger().await;
        bank.publish("USD", date!(2022 - 06 - 30), "10.00");
        bank.publish("EUR", date!(2022 - 06 - 30), "10.50");

        // 70/3 USD are 700/3 NOK, which are 200/9 EUR.
        let converted = ledger
            .rates()
            .convert_exact(&[((70, 3), "USD".into(), date!(2022 - 06 - 30))], "EUR")
            .await;

        assert_eq!(converted, [Some((200, 9))]);
    }

    #[tokio::test]
    async fn a_price_already_in_the_currency_asks_for_nothing_and_one_without_a_rate_is_none() {
        let (ledger, bank, _data) = ledger().await;
        let day = date!(2022 - 06 - 30);

        let converted = ledger
            .rates()
            .convert_exact(
                &[((31, 2), "EUR".into(), day), ((0, 1), "USD".into(), day)],
                "EUR",
            )
            .await;
        assert_eq!(converted, [Some((31, 2)), Some((0, 1))]);
        assert_eq!(bank.requests(), 0);

        // Norges Bank publishes no rate of USD.
        bank.publish("EUR", day, "10.50");
        let converted = ledger
            .rates()
            .convert_exact(&[((31, 2), "USD".into(), day)], "EUR")
            .await;
        assert_eq!(converted, [None]);
    }

    #[tokio::test]
    async fn an_amount_of_zero_or_already_in_the_currency_asks_for_no_rate() {
        let (ledger, bank, _data) = ledger().await;

        let converted = ledger
            .rates()
            .convert(
                &[
                    on(0, "EUR", date!(2025 - 04 - 14)),
                    on(5_00, "SEK", date!(2025 - 04 - 14)),
                    on(7_00, "NOK", date!(2025 - 04 - 14)),
                ],
                "SEK",
            )
            .await;

        assert_eq!(converted[..2], [Some(0), Some(5_00)]);
        assert_eq!(bank.requests(), 1, "only SEK, for the kroner");
        assert_eq!(converted[2], None, "Norges Bank publishes no SEK here");
    }

    #[tokio::test]
    async fn once_norges_bank_cannot_be_reached_only_kept_rates_are_had_until_the_next_look() {
        let (ledger, bank, _data) = ledger().await;
        bank.publish("EUR", date!(2025 - 04 - 14), "12.0205");
        bank.publish("SEK", date!(2025 - 04 - 14), "1.0921");
        bank.publish("USD", date!(2025 - 04 - 14), "10.50");
        let usd = [on(1_00, "USD", date!(2025 - 04 - 14))];
        ledger.rates().convert(&usd, "NOK").await;
        bank.reachable(false);
        let asked = bank.requests();

        let mut offline = ledger.rates();
        let amounts = [
            on(1_00, "EUR", date!(2025 - 04 - 14)),
            on(1_00, "SEK", date!(2025 - 04 - 14)),
        ];
        assert_eq!(offline.convert(&amounts, "NOK").await, [None, None]);
        assert_eq!(offline.convert(&usd, "NOK").await, [Some(10_50)], "kept");
        assert_eq!(bank.requests(), asked + 1, "asked once, then no more");

        bank.reachable(true);
        let online = ledger.rates().convert(&amounts, "NOK").await;
        assert_eq!(online, [Some(12_02), Some(1_09)]);
    }

    #[tokio::test]
    async fn a_look_up_misses_only_the_rates_norges_bank_could_not_be_reached_for() {
        let (ledger, bank, _data) = ledger().await;
        bank.publish("EUR", date!(2025 - 04 - 14), "12.0205");
        let needed = |code: &str, day| (code.to_string(), day);

        let online = ledger
            .rates()
            .look_up([
                needed("EUR", date!(2025 - 04 - 15)),
                needed("XYZ", date!(2025 - 04 - 15)),
            ])
            .await;
        assert_eq!(
            online.known,
            HashMap::from([(
                needed("EUR", date!(2025 - 04 - 15)),
                Rate::parse("12.0205", 0).unwrap()
            )])
        );
        assert_eq!(online.unreachable, BTreeSet::new(), "XYZ is not published");

        bank.reachable(false);
        let offline = ledger
            .rates()
            .look_up([
                needed("EUR", date!(2025 - 04 - 16)),
                needed("SEK", date!(2025 - 04 - 15)),
            ])
            .await;
        assert_eq!(
            offline.known.keys().collect::<Vec<_>>(),
            [&needed("EUR", date!(2025 - 04 - 16))],
            "kept: the first look fetched through yesterday"
        );
        assert_eq!(
            offline.unreachable,
            BTreeSet::from([needed("SEK", date!(2025 - 04 - 15))])
        );
    }

    /// The rate of `currency` on `day` a new session of `ledger` has.
    async fn rate_on(ledger: &Ledger, currency: &str, day: Date) -> Option<String> {
        let needed = (currency.to_string(), day);
        let looked_up = ledger.rates().look_up([needed.clone()]).await;
        looked_up.known.get(&needed).map(Rate::to_string)
    }

    #[tokio::test]
    async fn a_day_without_a_rate_has_that_of_the_last_banking_day_before_it() {
        let (ledger, bank, _data) = ledger().await;
        bank.publish("EUR", date!(2025 - 04 - 15), "11.9726");
        bank.publish("EUR", date!(2025 - 04 - 16), "12.0725");
        bank.publish("EUR", date!(2025 - 04 - 22), "11.8885");

        let easter_monday = rate_on(&ledger, "EUR", date!(2025 - 04 - 21)).await;
        assert_eq!(easter_monday.as_deref(), Some("12.0725"));
        let good_friday = rate_on(&ledger, "EUR", date!(2025 - 04 - 18)).await;
        assert_eq!(good_friday.as_deref(), Some("12.0725"));
        let before = rate_on(&ledger, "EUR", date!(2025 - 04 - 15)).await;
        assert_eq!(before.as_deref(), Some("11.9726"));
        assert_eq!(
            bank.requests(),
            1,
            "the days before were fetched with Easter Monday"
        );
    }

    #[tokio::test]
    async fn a_rate_for_today_is_fetched_again_until_the_day_is_over() {
        let (ledger, bank, _data) = ledger().await;
        let today = ledger.today();
        let yesterday = today.previous_day().unwrap();
        bank.publish("EUR", yesterday, "11.70");

        let before_publication = rate_on(&ledger, "EUR", today).await;
        assert_eq!(before_publication.as_deref(), Some("11.7"));
        bank.publish("EUR", today, "11.80");
        let published = rate_on(&ledger, "EUR", today).await;
        assert_eq!(published.as_deref(), Some("11.8"));
        let kept = rate_on(&ledger, "EUR", yesterday).await;
        assert_eq!(kept.as_deref(), Some("11.7"));
        assert_eq!(bank.requests(), 2);
    }

    #[tokio::test]
    async fn nok_is_one_nok_without_asking() {
        let (ledger, bank, _data) = ledger().await;

        let nok = rate_on(&ledger, "NOK", date!(2025 - 04 - 14)).await;
        assert_eq!(nok.as_deref(), Some("1"));
        assert_eq!(bank.requests(), 0);
    }

    /// Norges Bank's answer for EUR and SEK over Easter 2025, as recorded.
    const EASTER_2025: &str =
        include_str!("../testdata/exchange-rates/norges-bank-easter-2025.csv");

    #[test]
    fn norges_banks_answer_gives_the_banking_days_of_the_currency() {
        let eur = NorgesBank::read(EASTER_2025, "EUR").unwrap();
        let days: Vec<String> = eur
            .iter()
            .map(|(day, rate)| format!("{day} {rate}"))
            .collect();
        assert_eq!(
            days,
            [
                "2025-04-14 12.0205",
                "2025-04-15 11.9726",
                "2025-04-16 12.0725",
                "2025-04-22 11.8885",
                "2025-04-23 11.891",
            ]
        );
    }

    #[test]
    fn a_rate_norges_bank_gives_per_100_units_is_per_unit() {
        let sek = NorgesBank::read(EASTER_2025, "SEK").unwrap();
        assert_eq!(
            sek[0],
            (date!(2025 - 04 - 14), Rate::parse("1.0921", 0).unwrap())
        );
        assert_eq!(sek[0].1.to_string(), "1.0921");
    }

    #[test]
    fn an_amount_is_converted_through_nok_to_the_nearest_minor_unit() {
        let rate = |text| Rate::parse(text, 0).unwrap();
        assert_eq!(Rate::convert(100_00, rate("11.7"), Rate::ONE), 1_170_00);
        assert_eq!(Rate::convert(1_000_00, Rate::ONE, rate("11.7")), 85_47);
        // 100 SEK are 109.21 NOK, which are 9.0853 EUR.
        assert_eq!(Rate::convert(100_00, rate("1.0921"), rate("12.0205")), 9_09);
        assert_eq!(
            Rate::convert(-100_00, rate("1.0921"), rate("12.0205")),
            -9_09
        );
        // A half rounds away from zero.
        assert_eq!(Rate::convert(5, Rate::ONE, rate("10")), 1);
        assert_eq!(Rate::convert(-5, Rate::ONE, rate("10")), -1);
        assert_eq!(Rate::convert(4, Rate::ONE, rate("10")), 0);
    }

    /// Asks Norges Bank itself: `cargo test -- --ignored`, with a connection.
    #[test]
    #[ignore = "asks Norges Bank over the internet"]
    fn norges_bank_answers_with_its_rates() {
        let bank = NorgesBank::new(NORGES_BANK_API);
        let eur = bank
            .fetch("EUR", date!(2025 - 04 - 17), date!(2025 - 04 - 22))
            .unwrap();
        assert_eq!(
            eur,
            [(date!(2025 - 04 - 22), Rate::parse("11.8885", 0).unwrap())]
        );
        let easter = bank
            .fetch("EUR", date!(2025 - 04 - 18), date!(2025 - 04 - 21))
            .unwrap();
        assert_eq!(easter, []);
    }
}
