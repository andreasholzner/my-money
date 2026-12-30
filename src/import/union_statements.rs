//! What Union Investment's yearly statement of a UnionDepot says of it
//! (US-56): the "Jahresdepotauszug" with its "Abrechnung" of the year's
//! bookings and its "Depotauszug" of the units held at the year end.
//!
//! The Abrechnung carries over each fund's units from the one before
//! ("Vortrag … vom 24.12.2024"), lists each booking under the fund it is
//! of, with its booking day and the day of its price, and ends with the
//! units held then ("Bestand … am 24.12.2025"). A booking is a depot fee
//! paid by selling units ("Verkauf" with its "Depotgebühr"), the state
//! allowance invested ("Kauf aus Zulage"), or a payment in ("Kauf"), each
//! invested with its load ("Anlage", "Ausgabeaufschlag %"). The Depotauszug
//! gives each fund's units and price on its day.
//!
//! Read from the lines of the PDF, in whatever order its pages put them.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use super::depot_documents::units;
use super::printed_price::decimal;
use crate::recognition::{amount, date};

/// The reader and its version, as recorded with each document read.
pub const READER: &str = "union-depot-2";

/// A booking of the Abrechnung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Booking {
    /// Units sold to pay the depot fee.
    Fee,
    /// The state allowance invested.
    Allowance,
    /// A payment in, invested.
    Payment,
}

impl Booking {
    /// As kept.
    pub fn code(self) -> &'static str {
        match self {
            Booking::Fee => "fee",
            Booking::Allowance => "allowance",
            Booking::Payment => "payment",
        }
    }

    /// As kept by [`Booking::code`].
    pub fn of_code(code: &str) -> Option<Booking> {
        match code {
            "fee" => Some(Booking::Fee),
            "allowance" => Some(Booking::Allowance),
            "payment" => Some(Booking::Payment),
            _ => None,
        }
    }
}

/// A fund as the statement names it, with the ISIN it prints for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fund {
    pub name: String,
    pub isin: Option<String>,
}

/// What the statement says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// A booking of the Abrechnung.
    Booked {
        booking: Booking,
        fund: Fund,
        /// The day of its price, `YYYY-MM-DD`: when the units were sold or
        /// bought.
        day: String,
        /// Millionths of a unit, sold or bought.
        units: i64,
        /// In cents: what the units sold brought, or what was invested,
        /// the load in it.
        amount: i64,
        /// The depot fee paid, in cents; 0 for a buy.
        fee: i64,
    },
    /// The units of a fund held on a day: carried over, at the end of the
    /// Abrechnung, or in the Depotauszug.
    Held { fund: Fund, day: String, units: i64 },
    /// A fund's price on the Depotauszug's day, as a fraction.
    Price {
        fund: Fund,
        day: String,
        numerator: i64,
        denominator: i64,
    },
    /// The day the Abrechnung ends, its units held then: the cash account
    /// is back at 0,00 by then.
    Settled { day: String },
}

/// What the statement of `lines` says: `Some` empty for a document of
/// another kind, `None` for one whose Abrechnung or Depotauszug cannot be
/// read in full.
pub fn read(lines: &[&str]) -> Option<Vec<Fact>> {
    let abrechnung = lines.iter().any(|line| line.starts_with("Abrechnung Nr."));
    let depotauszug = lines.iter().any(|line| DEPOTAUSZUG.is_match(line));
    if !abrechnung && !depotauszug {
        return Some(Vec::new());
    }
    let isins = isins(lines);
    let fund = |name: &str| Fund {
        name: name.to_string(),
        isin: isins.get(name).cloned(),
    };
    let mut facts = Vec::new();
    let mut carried_day: Option<String> = None;
    let mut settled: Option<String> = None;
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        if let Some(found) = CARRIED.captures(line) {
            let day = match found.get(2) {
                Some(day) => date(day.as_str())?,
                None => carried_day.clone()?,
            };
            carried_day = Some(day.clone());
            facts.push(Fact::Held {
                fund: fund(&found[1]),
                day,
                units: units(&found[3])?,
            });
        } else if let Some(found) = HELD.captures(line) {
            let day = date(&found[2])?;
            settled = settled.max(Some(day.clone()));
            facts.push(Fact::Held {
                fund: fund(&found[1]),
                day,
                units: units(&found[3])?,
            });
        } else if isins.contains_key(line)
            && lines.get(at + 1).is_some_and(|next| date(next).is_some())
        {
            // A booking: its fund, its booking day, then its price's day
            // with what it is, and for a buy the line of its investment;
            // and the fund's price that day.
            let (booked, read) = booked(fund(line), &lines[at + 2..])?;
            facts.extend(booked);
            at += 2 + read;
            continue;
        } else if let Some(found) = DEPOTAUSZUG.captures(line) {
            let day = date(&found[1])?;
            let (held, read) = depot(&lines[at + 1..], &day, &fund)?;
            facts.extend(held);
            at += 1 + read;
            continue;
        } else if UNREAD_BOOKING.is_match(line) {
            return None;
        }
        at += 1;
    }
    if abrechnung {
        facts.push(Fact::Settled { day: settled? });
    }
    Some(facts)
}

static CARRIED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Vortrag (.+?)(?: vom (\d\d\.\d\d\.\d{4}))? (\d[\d.]*,\d+)$")
        .expect("a valid pattern")
});

static HELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Bestand (.+) am (\d\d\.\d\d\.\d{4}) (\d[\d.]*,\d+)$").expect("a valid pattern")
});

static DEPOTAUSZUG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Depotauszug zum (\d\d\.\d\d\.\d{4})$").expect("a valid pattern")
});

/// A line of a booking that no fund's line comes before: one the reader
/// does not know how to read.
static UNREAD_BOOKING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d\d\.\d\d\.\d{4} -?\d").expect("a valid pattern"));

/// The ISIN of each fund, as the head of the Abrechnung lists them:
/// "Fonds: UniGlobal Vorsorge ISIN: DE000A1C81G1", then one fund a line.
fn isins(lines: &[&str]) -> HashMap<String, String> {
    static FUND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:Fonds: )?(.+?) ISIN: ([A-Z]{2}[A-Z0-9]{9}\d)\b").expect("a valid pattern")
    });
    lines
        .iter()
        .filter_map(|line| FUND.captures(line))
        .map(|found| (found[1].to_string(), found[2].to_string()))
        .collect()
}

/// The booking of `fund` whose lines start at `lines`, after its booking
/// day, and the fund's price it was booked at that day; and how many lines
/// it takes.
fn booked(fund: Fund, lines: &[&str]) -> Option<(Vec<Fact>, usize)> {
    let priced = |fact: Fact, (numerator, denominator): (i64, i64)| {
        let Fact::Booked { fund, day, .. } = &fact else {
            unreachable!("a booking")
        };
        let price = Fact::Price {
            fund: fund.clone(),
            day: day.clone(),
            numerator,
            denominator,
        };
        vec![fact, price]
    };
    static SOLD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(\d\d\.\d\d\.\d{4}) (\d[\d.]*,\d\d) (\d[\d.]*,\d+) -(\d[\d.]*,\d+)Verkauf -(\d[\d.]*,\d\d)Depotgebühr$",
        )
        .expect("a valid pattern")
    });
    static BOUGHT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\d\d\.\d\d\.\d{4}) (\d[\d.]*,\d\d)Kauf( aus Zulage)?(?:\*\d+)?$")
            .expect("a valid pattern")
    });
    static INVESTED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^Anlage (\d[\d.]*,\d\d) \d[\d.]*,\d\d (\d[\d.]*,\d+) (\d[\d.]*,\d+)$")
            .expect("a valid pattern")
    });
    let line = lines.first()?;
    if let Some(found) = SOLD.captures(line) {
        let fact = Fact::Booked {
            booking: Booking::Fee,
            fund,
            day: date(&found[1])?,
            units: units(&found[4])?,
            amount: amount(&found[2])?,
            fee: amount(&found[5])?,
        };
        return Some((priced(fact, decimal(&found[3])?), 1));
    }
    let found = BOUGHT.captures(line)?;
    let invested = INVESTED.captures(lines.get(1)?)?;
    let paid = amount(&found[2])?;
    if amount(&invested[1])? != paid {
        return None;
    }
    let fact = Fact::Booked {
        booking: if found.get(3).is_some() {
            Booking::Allowance
        } else {
            Booking::Payment
        },
        fund,
        day: date(&found[1])?,
        units: units(&invested[3])?,
        amount: paid,
        fee: 0,
    };
    Some((priced(fact, decimal(&invested[2])?), 2))
}

/// The Depotauszug of the day `day`, whose lines start at `lines`: each
/// fund's units and price, "UniGlobal Vorsorge 383,34 EUR219,939" with its
/// ISIN on the line after; and how many lines it takes, up to its total.
fn depot(lines: &[&str], day: &str, fund: &dyn Fn(&str) -> Fund) -> Option<(Vec<Fact>, usize)> {
    static POSITION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(.+?) (\d[\d.]*,\d+) EUR(\d[\d.]*,\d+)$").expect("a valid pattern")
    });
    static ISIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([A-Z]{2}[A-Z0-9]{9}\d)/").expect("a valid pattern"));
    let mut facts = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if line.starts_with("Gesamt-Depotwert") {
            return Some((facts, at + 1));
        }
        let Some(found) = POSITION.captures(line) else {
            continue;
        };
        let isin = lines
            .get(at + 1)
            .and_then(|next| ISIN.captures(next))
            .map(|isin| isin[1].to_string());
        let fund = Fund {
            isin: isin.or(fund(&found[1]).isin),
            ..fund(&found[1])
        };
        let (numerator, denominator) = decimal(&found[2])?;
        facts.push(Fact::Held {
            fund: fund.clone(),
            day: day.to_string(),
            units: units(&found[3])?,
        });
        facts.push(Fact::Price {
            fund,
            day: day.to_string(),
            numerator,
            denominator,
        });
    }
    None
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    fn sample(name: &str) -> String {
        std::fs::read_to_string(format!("testdata/documents/{name}.txt")).unwrap()
    }

    fn read_text(text: &str) -> Option<Vec<Fact>> {
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        read(&lines)
    }

    fn global() -> Fund {
        Fund {
            name: "Beispiel Global Vorsorge".into(),
            isin: Some("DE0000000011".into()),
        }
    }

    fn renta() -> Fund {
        Fund {
            name: "Beispiel Renta".into(),
            isin: Some("DE0000000029".into()),
        }
    }

    fn held(fund: Fund, day: &str, units: i64) -> Fact {
        Fact::Held {
            fund,
            day: day.into(),
            units,
        }
    }

    #[test]
    fn a_fee_is_read_with_the_units_sold_on_the_day_of_their_price() {
        assert_eq!(
            read_text(&sample("union-year-end-fee")).unwrap(),
            [
                held(global(), "2024-12-24", 100_000_000),
                held(renta(), "2024-12-24", 0),
                Fact::Booked {
                    booking: Booking::Fee,
                    fund: global(),
                    day: "2025-12-22".into(),
                    units: 30_000,
                    amount: 9_00,
                    fee: 9_00,
                },
                Fact::Price {
                    fund: global(),
                    day: "2025-12-22".into(),
                    numerator: 300_00,
                    denominator: 100,
                },
                held(global(), "2025-12-24", 99_970_000),
                held(renta(), "2025-12-24", 0),
                held(global(), "2025-12-31", 99_970_000),
                Fact::Price {
                    fund: global(),
                    day: "2025-12-31".into(),
                    numerator: 301_00,
                    denominator: 100,
                },
                held(renta(), "2025-12-31", 0),
                Fact::Price {
                    fund: renta(),
                    day: "2025-12-31".into(),
                    numerator: 60_00,
                    denominator: 100,
                },
                Fact::Settled {
                    day: "2025-12-24".into()
                },
            ]
        );
    }

    #[test]
    fn an_allowance_is_read_with_the_units_bought_its_load_in_the_amount() {
        let facts = read_text(&sample("union-year-end-allowance")).unwrap();
        let booked: Vec<&Fact> = facts
            .iter()
            .filter(|fact| matches!(fact, Fact::Booked { .. }))
            .collect();
        assert_eq!(
            booked,
            [
                &Fact::Booked {
                    booking: Booking::Allowance,
                    fund: global(),
                    day: "2026-05-15".into(),
                    units: 484_000,
                    amount: 150_00,
                    fee: 0,
                },
                &Fact::Booked {
                    booking: Booking::Fee,
                    fund: global(),
                    day: "2026-12-21".into(),
                    units: 28_000,
                    amount: 9_00,
                    fee: 9_00,
                },
            ]
        );
        assert!(facts.contains(&Fact::Price {
            fund: global(),
            day: "2026-05-15".into(),
            numerator: 310_00,
            denominator: 100,
        }));
        assert!(facts.contains(&held(global(), "2026-12-24", 100_426_000)));
        assert!(facts.contains(&Fact::Settled {
            day: "2026-12-24".into()
        }));
    }

    #[test]
    fn a_payment_in_is_read_as_one() {
        let text =
            sample("union-year-end-allowance").replace("150,00Kauf aus Zulage*1", "150,00Kauf");
        let facts = read_text(&text).unwrap();
        assert!(facts.iter().any(|fact| matches!(
            fact,
            Fact::Booked {
                booking: Booking::Payment,
                units: 484_000,
                amount: 150_00,
                ..
            }
        )));
    }

    #[test]
    fn a_booking_of_another_kind_is_not_read_in_full() {
        let text = sample("union-year-end-fee").replace(
            "22.12.2025 9,00 300,00 -0,030Verkauf -9,00Depotgebühr",
            "22.12.2025 9,00 300,00 -0,030Verkauf",
        );
        assert_eq!(read_text(&text), None);
        let text =
            sample("union-year-end-fee").replace("Beispiel Global Vorsorge\n24.12.2025\n", "");
        assert_eq!(read_text(&text), None);
    }

    #[test]
    fn other_documents_say_nothing() {
        assert_eq!(read_text(&sample("union-tax-summary")), Some(vec![]));
        assert_eq!(read_text(&sample("union-letter")), Some(vec![]));
    }
}
