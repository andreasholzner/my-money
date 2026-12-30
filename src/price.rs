//! The prices of the securities (US-58–US-60): where each comes from, and
//! which one counts on a day, in one place.
//!
//! A price of the history or of a bank document is kept in `price`: the
//! history's over a document's for the same day, of two documents the one
//! filed first. One fetched online ([`online`]) counts only on a day
//! without one of those, in whatever currency; one entered by hand, in the
//! security's currency, only on a day none of the others has one for. Of
//! a day with prices in two currencies, the reader names the one it
//! would rather have.
//!
//! A view says what it [needs](Need): the days missing for it are fetched
//! first, and a security that could not be fetched is listed among the
//! things to do ([`not_fetched`]); the view gets the prices had all the
//! same.

mod online;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::BTreeMap;

use my_money_types::{EnteredPrice, Money, PriceSource, SecurityPrice};

use crate::ledger::Ledger;

pub use online::{Close, OnlinePrices, Source, YAHOO_FINANCE_API, YahooFinance, not_fetched};

/// What a view needs of the prices of its securities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Their value today (the overview, the table, a security's page): the
    /// days missing are fetched for a security still held in a depot; a
    /// sold one's are not, so it puts nothing among the things to do.
    Today,
    /// Their whole history (the graph, US-62): the days missing are fetched
    /// for every security, a sold one's through its sale (US-59).
    History,
    /// The prices kept, fetching none (the beancount file).
    Kept,
}

/// A price of a security for a day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Price {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub currency: String,
    /// One unit's price, as an exact fraction: numerator and denominator.
    pub price: (i64, i64),
    pub source: PriceSource,
}

impl Price {
    /// What `units` millionths of a unit are worth at this price, in its
    /// currency, in minor units rounded half away from zero.
    pub fn value(&self, units: i64) -> Money {
        let (numerator, denominator) = self.price;
        let scaled = i128::from(units) * i128::from(numerator) * 100;
        let divisor = i128::from(denominator) * 1_000_000;
        let rounded = (scaled.abs() + divisor / 2) / divisor;
        Money {
            currency: self.currency.clone(),
            amount: i64::try_from(rounded * scaled.signum()).unwrap_or(i64::MAX),
        }
    }
}

impl From<&Price> for SecurityPrice {
    fn from(price: &Price) -> SecurityPrice {
        let (numerator, denominator) = price.price;
        SecurityPrice {
            day: price.day.clone(),
            currency: price.currency.clone(),
            numerator,
            denominator,
            source: price.source,
        }
    }
}

/// The prices of one security that count, by day, and of a day by
/// currency.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prices {
    prices: Vec<Price>,
}

impl Prices {
    /// Every price, by day, and of a day by currency.
    pub fn all(&self) -> &[Price] {
        &self.prices
    }

    /// The price that counts on `day` (`YYYY-MM-DD`): of the last day on
    /// or before it with a price, the one in `currency` if there is one.
    pub fn on(&self, day: &str, currency: &str) -> Option<&Price> {
        let through = &self.prices[..self
            .prices
            .partition_point(|price| price.day.as_str() <= day)];
        let last = through.last()?;
        through
            .iter()
            .rev()
            .take_while(|price| price.day == last.day)
            .find(|price| price.currency == currency)
            .or(Some(last))
    }

    /// Whether `day` has a price in `currency`.
    pub fn has(&self, day: &str, currency: &str) -> bool {
        self.prices
            .iter()
            .any(|price| price.day == day && price.currency == currency)
    }
}

/// The prices of each of `securities` that count, once the days `need`
/// asks for are fetched.
pub async fn of(
    ledger: &Ledger,
    securities: &[i64],
    need: Need,
) -> anyhow::Result<BTreeMap<i64, Prices>> {
    if need != Need::Kept {
        online::fetch_missing(ledger, securities, need).await?;
    }
    let mut prices = BTreeMap::new();
    for &security in securities {
        prices.insert(security, kept(ledger, security).await?);
    }
    Ok(prices)
}

/// The prices the owner entered by hand for `security` (US-60), newest
/// first, each saying whether it counts.
pub async fn entered(ledger: &Ledger, security: i64) -> sqlx::Result<Vec<EnteredPrice>> {
    let prices = kept(ledger, security).await?;
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT date, numerator, denominator FROM entered_price \
         WHERE security_id = ? ORDER BY date DESC",
    )
    .bind(security)
    .fetch_all(ledger.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|(day, numerator, denominator)| EnteredPrice {
            counts: prices
                .all()
                .iter()
                .any(|price| price.day == day && price.source == PriceSource::Entered),
            day,
            numerator,
            denominator,
        })
        .collect())
}

/// The prices of `security` that count, by day: those of the history and
/// the documents; on the other days those fetched; on the days still
/// without, those entered by hand, in the security's currency.
async fn kept(ledger: &Ledger, security: i64) -> sqlx::Result<Prices> {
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
    Ok(Prices {
        prices: rows
            .into_iter()
            .map(
                |(day, currency, numerator, denominator, document, table)| Price {
                    day,
                    currency,
                    price: (numerator, denominator),
                    source: match (table.as_str(), document) {
                        ("fetched", _) => PriceSource::Fetched,
                        ("entered", _) => PriceSource::Entered,
                        (_, Some(id)) => PriceSource::Document { id },
                        (_, None) => PriceSource::History,
                    },
                },
            )
            .collect(),
    })
}
