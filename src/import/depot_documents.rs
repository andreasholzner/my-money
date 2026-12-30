//! What the bank documents of Minveo's depot say of its trades (US-82): a
//! trade notice ("Wertpapierabrechnung") its buy or sale, with the units,
//! the trade and value days, the amount and the price; DAB's "Abgeschlossene
//! Geschäfte" the lots sold in a year, each with its units and the day it
//! was sold. They give a trade read from a statement its units.

use std::sync::LazyLock;

use regex::Regex;

use super::printed_price::Price;
use crate::recognition::{amount, date};

/// The reader and its version, as recorded with each document read.
pub const READER: &str = "dab-2";

/// Millionths of a unit, as the ledger counts a security's units.
const MILLIONTHS: i64 = 1_000_000;

/// What a document says of a trade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// A trade notice's buy or sale.
    Notice {
        sale: bool,
        isin: String,
        /// Millionths of a unit.
        units: i64,
        trade_date: String,
        value_date: String,
        /// What it cost or brought, in cents, charges included.
        amount: i64,
        /// One unit's price ("Kurs"), if printed.
        price: Option<Price>,
    },
    /// A lot sold, as "Abgeschlossene Geschäfte" lists it.
    Lot {
        isin: String,
        /// Its WKN, as printed beside the ISIN.
        wkn: String,
        units: i64,
        sold: String,
    },
}

/// Units printed with a decimal comma, "61,000" or "2,0000", in millionths;
/// `None` for more than six decimals.
pub(crate) fn units(text: &str) -> Option<i64> {
    let (whole, fraction) = text.trim().split_once(',')?;
    let whole: String = whole.chars().filter(|c| *c != '.').collect();
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.is_empty()
        || fraction.len() > 6
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let scale = 10_i64.pow(6 - fraction.len() as u32);
    Some(whole.parse::<i64>().ok()? * MILLIONTHS + fraction.parse::<i64>().ok()? * scale)
}

/// Whether `text` is shaped like an ISIN.
pub(crate) fn is_isin(text: &str) -> bool {
    static ISIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Z]{2}[A-Z0-9]{9}\d$").expect("a valid pattern"));
    ISIN.is_match(text)
}

/// What the document of `lines` says of trades: nothing for one that is
/// neither a trade notice nor "Abgeschlossene Geschäfte", or one that
/// cannot be read in full.
pub fn read(lines: &[&str]) -> Vec<Fact> {
    if lines
        .iter()
        .any(|l| l.starts_with("Abgeschlossene Geschäfte"))
    {
        return lots(lines);
    }
    notice(lines).into_iter().collect()
}

/// A trade notice's buy or sale: "Wertpapierabrechnung", then "Kauf" or
/// "Verkauf" ("Kauf - Zeichnung", "Verkauf - Rückgabe" for a fund's own),
/// the security's ISIN, "Nominal" with "STK 14,000" after it, the
/// "Handelstag", the value day after "Wert", the amount after "Betrag
/// zu Ihren Lasten" or "Gunsten", and the price after "Kurs", "EUR
/// 31,2400", if there is one.
fn notice(lines: &[&str]) -> Option<Fact> {
    let at = lines.iter().position(|l| *l == "Wertpapierabrechnung")?;
    let rest = &lines[at + 1..];
    let sale = match rest.first()?.split_whitespace().next()? {
        "Kauf" => false,
        "Verkauf" => true,
        _ => return None,
    };
    let next = |label: &str| {
        rest.iter()
            .position(|l| *l == label)
            .and_then(|at| rest.get(at + 1))
            .copied()
    };
    let isin = rest.iter().find(|l| is_isin(l))?.to_string();
    let units = match next("Nominal")?.split_whitespace().collect::<Vec<_>>()[..] {
        ["STK", units] => self::units(units)?,
        _ => return None,
    };
    let trade_date = rest
        .iter()
        .find_map(|l| l.strip_prefix("Handelstag "))
        .and_then(|day| date(day.split_whitespace().next()?))?;
    let value_date = date(next("Wert")?)?;
    let paid = rest
        .iter()
        .position(|l| l.starts_with("Betrag zu Ihren"))
        .and_then(|at| rest.get(at + 1))?;
    let amount = match paid.split_whitespace().collect::<Vec<_>>()[..] {
        ["EUR", paid] => amount(paid)?,
        _ => return None,
    };
    Some(Fact::Notice {
        sale,
        isin,
        units,
        trade_date,
        value_date,
        amount,
        price: next("Kurs").and_then(Price::read),
    })
}

/// The lots of "Abgeschlossene Geschäfte": "BEISPIEL ASIA ETF 11,0000
/// 21.11.2023 32,9627 31,9764 -10,85", the name, units, the day bought and
/// the prices, then "IE0000000003 / A0CCCC USD 14.06.2024 …", the day sold
/// among them.
fn lots(lines: &[&str]) -> Vec<Fact> {
    static LOT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^.+ ([\d.]+,\d{4}) \d\d\.\d\d\.\d{4} [\d.]+,\d+ [\d.]+,\d+ -?[\d.]+,\d\d$")
            .expect("a valid pattern")
    });
    static SOLD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([A-Z]{2}[A-Z0-9]{9}\d) / ([A-Z0-9]{6}) [A-Z]{3} (\d\d\.\d\d\.\d{4})(?: |$)")
            .expect("a valid pattern")
    });
    lines
        .windows(2)
        .filter_map(|pair| {
            let lot = LOT.captures(pair[0])?;
            let sold = SOLD.captures(pair[1])?;
            Some(Fact::Lot {
                isin: sold[1].to_string(),
                wkn: sold[2].to_string(),
                units: units(&lot[1])?,
                sold: date(&sold[3])?,
            })
        })
        .collect()
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    fn lines_of(text: &str) -> Vec<&str> {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect()
    }

    #[test]
    fn a_notice_of_a_buy_gives_its_security_units_days_and_amount() {
        let text = std::fs::read_to_string("testdata/documents/minveo-trade.txt").unwrap();
        assert_eq!(
            read(&lines_of(&text)),
            [Fact::Notice {
                sale: false,
                isin: "IE0000000001".into(),
                units: 14_000_000,
                trade_date: "2020-12-01".into(),
                value_date: "2020-12-03".into(),
                amount: 44_308,
                price: Some(Price {
                    currency: "EUR".into(),
                    fraction: (316_400, 10_000),
                }),
            }]
        );
    }

    #[test]
    fn a_notice_of_a_sale_says_so_and_its_isin_may_follow_another_label() {
        let lines = [
            "Wertpapierabrechnung",
            "Verkauf  - Rückgabe",
            "Gattungsbezeichnung",
            "BEISPIEL ANLEIHE",
            "näch. Zinstermin ISIN",
            "DE0000000005",
            "Nominal",
            "STK 3,500",
            "Handelstag 26.02.2021",
            "Wert",
            "02.03.2021",
            "Betrag zu Ihren Gunsten",
            "EUR 1.400,00",
        ];
        assert_eq!(
            read(&lines),
            [Fact::Notice {
                sale: true,
                isin: "DE0000000005".into(),
                units: 3_500_000,
                trade_date: "2021-02-26".into(),
                value_date: "2021-03-02".into(),
                amount: 1_400_00,
                price: None,
            }]
        );
    }

    #[test]
    fn a_notice_of_something_else_or_in_nominal_amounts_says_nothing() {
        assert_eq!(read(&["Erträgnisgutschrift", "ISIN", "IE0000000001"]), []);
        let lines = [
            "Wertpapierabrechnung",
            "Kauf",
            "ISIN",
            "DE0000000005",
            "Nominal",
            "EUR 1.000,00",
            "Handelstag 26.02.2021",
            "Wert",
            "02.03.2021",
            "Betrag zu Ihren Lasten",
            "EUR 1.000,00",
        ];
        assert_eq!(read(&lines), []);
    }

    #[test]
    fn closed_trades_give_each_lot_sold_with_its_units_and_the_day_sold() {
        let lines = [
            "Abgeschlossene Geschäfte",
            "Bezeichnung Stück / Nominal Kaufdatum Kaufkurs Verkaufskurs Gewinn in EUR",
            "ISIN / WKN Währung Verkaufsdatum Devisenkurs Devisenkurs",
            "BEISPIEL CHINA FONDS 2,0000 21.02.2024 146,2900 154,1800 15,76",
            "LU0000000004 / A0DDDD USD 14.06.2024 1,0776 1,0734",
            "BEISPIEL ASIA ETF 11,5000 21.11.2023 32,9627 31,9764 -10,85",
            "IE0000000003 / A0CCCC EUR 26.02.2024",
        ];
        assert_eq!(
            read(&lines),
            [
                Fact::Lot {
                    isin: "LU0000000004".into(),
                    wkn: "A0DDDD".into(),
                    units: 2_000_000,
                    sold: "2024-06-14".into(),
                },
                Fact::Lot {
                    isin: "IE0000000003".into(),
                    wkn: "A0CCCC".into(),
                    units: 11_500_000,
                    sold: "2024-02-26".into(),
                },
            ]
        );
    }
}
