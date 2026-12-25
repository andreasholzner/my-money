//! Exchange rates on demand (US-45): Norges Bank's daily reference rates
//! against NOK, fetched when a match or a view needs one and kept for good.
//! Nothing is scheduled (ADR-0007).

use std::sync::Arc;

use time::{Date, Duration, OffsetDateTime, macros::format_description};

use crate::ledger::Ledger;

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
        let numerator = i128::from(amount) * i128::from(from.digits) * 10i128.pow(to.scale);
        let denominator = i128::from(to.digits) * 10i128.pow(from.scale);
        let rounded = (2 * numerator.abs() + denominator) / (2 * denominator);
        let rounded = if numerator < 0 { -rounded } else { rounded };
        i64::try_from(rounded).unwrap_or(if rounded < 0 { i64::MIN } else { i64::MAX })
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

/// Why there is no rate for a day.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum NoRate {
    /// Norges Bank could not be reached: the rate comes once it can.
    #[error("Norges Bank could not be reached for the rate of {currency} on {day}")]
    Unreachable { currency: String, day: Date },
    /// Norges Bank publishes none for the currency on or shortly before the day.
    #[error("Norges Bank has no rate of {currency} on {day}")]
    NotPublished { currency: String, day: Date },
}

/// The exchange rates: kept in the ledger, fetched from `source` when one
/// is missing. Clones share the source.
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

    /// NOK for one unit of `currency` on `day` as kept in the ledger, without
    /// asking Norges Bank.
    pub async fn kept_nok_per(&self, ledger: &Ledger, currency: &str, day: Date) -> Option<Rate> {
        if currency == "NOK" {
            return Some(Rate::ONE);
        }
        kept(ledger, currency, day).await.unwrap_or_else(|error| {
            tracing::error!("Reading the rate of {currency} failed: {error:#}");
            None
        })
    }

    /// NOK for one unit of `currency` on `day`: Norges Bank's rate of that
    /// day, or on a day without one that of the last banking day before it.
    /// Taken from the ledger, or fetched and kept there.
    pub async fn nok_per(
        &self,
        ledger: &Ledger,
        currency: &str,
        day: Date,
    ) -> Result<Rate, NoRate> {
        let unreachable = || NoRate::Unreachable {
            currency: currency.to_string(),
            day,
        };
        if currency == "NOK" {
            return Ok(Rate {
                digits: 1,
                scale: 0,
            });
        }
        match kept(ledger, currency, day).await {
            Ok(Some(rate)) => return Ok(rate),
            Ok(None) => {}
            Err(error) => tracing::error!("Reading the rate of {currency} failed: {error:#}"),
        }
        let from = day - LOOK_BACK;
        let source = Arc::clone(&self.source);
        let asked = currency.to_string();
        let fetched = tokio::task::spawn_blocking(move || source.fetch(&asked, from, day)).await;
        let mut published = match fetched {
            Ok(Ok(published)) => published,
            Ok(Err(error)) => {
                tracing::warn!("Fetching the rates of {currency} failed: {error:#}");
                return Err(unreachable());
            }
            Err(error) => {
                tracing::error!("Fetching the rates of {currency} failed: {error}");
                return Err(unreachable());
            }
        };
        published.retain(|(banking_day, _)| (from..=day).contains(banking_day));
        published.sort_by_key(|(banking_day, _)| *banking_day);
        if let Err(error) = keep(ledger, currency, from, day, &published).await {
            tracing::error!("Keeping the rates of {currency} failed: {error:#}");
        }
        published
            .last()
            .map(|(_, rate)| *rate)
            .ok_or_else(|| NoRate::NotPublished {
                currency: currency.to_string(),
                day,
            })
    }

    /// Fetches the rates of `currency` for every day from `from` through
    /// `through` in one request, unless the ledger keeps all of those over:
    /// for a report over many days (US-50), which then finds each kept.
    /// Fails only when Norges Bank cannot be reached.
    pub async fn prefetch(
        &self,
        ledger: &Ledger,
        currency: &str,
        from: Date,
        through: Date,
    ) -> Result<(), NoRate> {
        let yesterday = OffsetDateTime::now_utc().date().previous_day();
        let last_over = match yesterday {
            Some(yesterday) if yesterday < through => yesterday,
            _ => through,
        };
        if currency == "NOK" || last_over < from {
            return Ok(());
        }
        let days = (last_over - from).whole_days() + 1;
        let kept: Result<i64, anyhow::Error> = async {
            Ok(sqlx::query_scalar(
                "SELECT count(*) FROM exchange_rate WHERE currency = ? AND day BETWEEN ? AND ?",
            )
            .bind(currency)
            .bind(from.format(DAY_FORMAT)?)
            .bind(last_over.format(DAY_FORMAT)?)
            .fetch_one(ledger.pool())
            .await?)
        }
        .await;
        match kept {
            Ok(kept) if kept >= days => return Ok(()),
            Ok(_) => {}
            Err(error) => tracing::error!("Reading the rates of {currency} failed: {error:#}"),
        }
        let start = from - LOOK_BACK;
        let source = Arc::clone(&self.source);
        let asked = currency.to_string();
        let fetched =
            tokio::task::spawn_blocking(move || source.fetch(&asked, start, through)).await;
        let mut published = match fetched {
            Ok(Ok(published)) => published,
            failed => {
                tracing::warn!("Fetching the rates of {currency} failed: {failed:?}");
                return Err(NoRate::Unreachable {
                    currency: currency.to_string(),
                    day: from,
                });
            }
        };
        published.retain(|(banking_day, _)| (start..=through).contains(banking_day));
        published.sort_by_key(|(banking_day, _)| *banking_day);
        if let Err(error) = keep(ledger, currency, start, through, &published).await {
            tracing::error!("Keeping the rates of {currency} failed: {error:#}");
        }
        Ok(())
    }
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

/// The rate kept for `currency` on `day`.
async fn kept(ledger: &Ledger, currency: &str, day: Date) -> anyhow::Result<Option<Rate>> {
    let kept: Option<String> =
        sqlx::query_scalar("SELECT nok_per_unit FROM exchange_rate WHERE currency = ? AND day = ?")
            .bind(currency)
            .bind(day.format(DAY_FORMAT)?)
            .fetch_optional(ledger.pool())
            .await?;
    kept.map(|rate| Rate::parse(&rate, 0)).transpose()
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
    let today = OffsetDateTime::now_utc().date();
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

    async fn rates() -> (ExchangeRates, Arc<Bank>, Ledger, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        let bank = Arc::new(Bank::default());
        (ExchangeRates::new(bank.clone()), bank, ledger, data)
    }

    #[tokio::test]
    async fn a_rate_is_fetched_once_and_kept() {
        let (rates, bank, ledger, _data) = rates().await;
        bank.publish("EUR", date!(2025 - 04 - 14), "12.0205");

        let rate = rates
            .nok_per(&ledger, "EUR", date!(2025 - 04 - 14))
            .await
            .unwrap();
        assert_eq!(rate.to_string(), "12.0205");
        let after_a_restart = ExchangeRates::new(bank.clone());
        let again = after_a_restart
            .nok_per(&ledger, "EUR", date!(2025 - 04 - 14))
            .await
            .unwrap();
        assert_eq!(again.to_string(), "12.0205");
        assert_eq!(bank.requests(), 1);
    }

    #[tokio::test]
    async fn a_day_without_a_rate_has_that_of_the_last_banking_day_before_it() {
        let (rates, bank, ledger, _data) = rates().await;
        bank.publish("EUR", date!(2025 - 04 - 15), "11.9726");
        bank.publish("EUR", date!(2025 - 04 - 16), "12.0725");
        bank.publish("EUR", date!(2025 - 04 - 22), "11.8885");

        let easter_monday = rates.nok_per(&ledger, "EUR", date!(2025 - 04 - 21)).await;
        assert_eq!(easter_monday.unwrap().to_string(), "12.0725");
        let good_friday = rates.nok_per(&ledger, "EUR", date!(2025 - 04 - 18)).await;
        assert_eq!(good_friday.unwrap().to_string(), "12.0725");
        let before = rates.nok_per(&ledger, "EUR", date!(2025 - 04 - 15)).await;
        assert_eq!(before.unwrap().to_string(), "11.9726");
        assert_eq!(
            bank.requests(),
            1,
            "the days before were fetched with Easter Monday"
        );
    }

    #[tokio::test]
    async fn a_rate_for_today_is_fetched_again_until_the_day_is_over() {
        let (rates, bank, ledger, _data) = rates().await;
        let today = OffsetDateTime::now_utc().date();
        let yesterday = today.previous_day().unwrap();
        bank.publish("EUR", yesterday, "11.70");

        let before_publication = rates.nok_per(&ledger, "EUR", today).await;
        assert_eq!(before_publication.unwrap().to_string(), "11.7");
        bank.publish("EUR", today, "11.80");
        let published = rates.nok_per(&ledger, "EUR", today).await;
        assert_eq!(published.unwrap().to_string(), "11.8");
        let kept = rates.nok_per(&ledger, "EUR", yesterday).await;
        assert_eq!(kept.unwrap().to_string(), "11.7");
        assert_eq!(bank.requests(), 2);
    }

    #[tokio::test]
    async fn without_a_connection_a_missing_rate_says_so_and_comes_once_it_can_be_fetched() {
        let (rates, bank, ledger, _data) = rates().await;
        bank.publish("EUR", date!(2025 - 04 - 14), "12.0205");
        bank.reachable(false);

        let offline = rates.nok_per(&ledger, "EUR", date!(2025 - 04 - 14)).await;
        assert_eq!(
            offline,
            Err(NoRate::Unreachable {
                currency: "EUR".into(),
                day: date!(2025 - 04 - 14)
            })
        );
        bank.reachable(true);
        let online = rates.nok_per(&ledger, "EUR", date!(2025 - 04 - 14)).await;
        assert_eq!(online.unwrap().to_string(), "12.0205");
    }

    #[tokio::test]
    async fn a_rate_norges_bank_does_not_publish_is_not_published() {
        let (rates, _bank, ledger, _data) = rates().await;

        let none = rates.nok_per(&ledger, "XYZ", date!(2025 - 04 - 14)).await;
        assert_eq!(
            none,
            Err(NoRate::NotPublished {
                currency: "XYZ".into(),
                day: date!(2025 - 04 - 14)
            })
        );
    }

    #[tokio::test]
    async fn nok_is_one_nok_without_asking() {
        let (rates, bank, ledger, _data) = rates().await;

        let nok = rates.nok_per(&ledger, "NOK", date!(2025 - 04 - 14)).await;
        assert_eq!(nok.unwrap().to_string(), "1");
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
