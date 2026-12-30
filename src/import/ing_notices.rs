//! What ING DiBa's documents of a Direkt-Depot say of it (US-93): a trade
//! notice ("Wertpapierabrechnung") its buy or sale, with its order, the
//! security, the units, the day of execution and the "Endbetrag", the
//! commission in it, with the IBAN it was settled on; a notice of income
//! ("Ertragsabrechnung", "Ertragsgutschrift", "Vorabpauschale") its money
//! and day of payment; a cancellation ("Storno der Ordernummer …") the
//! order it cancels; and a depot statement ("Depotauszug per …",
//! "Jahresdepotauszug") the units of each security held on its day. A
//! trade notice and a depot statement give each security's price too, a
//! sale's notice the bank's own gain of it (US-57).

use std::sync::LazyLock;

use regex::Regex;

use super::depot_documents::{is_isin, units};
use super::printed_price::{Price, decimal};
use crate::recognition::{amount, date};

/// The reader and its version, as recorded with each document read.
pub const READER: &str = "ing-depot-3";

/// What a document of the depot says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// A buy or a sale.
    Trade {
        sale: bool,
        /// Its "Ordernummer".
        order: String,
        security: Security,
        /// Millionths of a unit.
        units: i64,
        /// Its day of execution, `YYYY-MM-DD`.
        day: String,
        /// Its "Endbetrag" in cents, the commission in it: what it cost or
        /// brought.
        amount: i64,
        /// The IBAN its money was settled on.
        iban: String,
        /// The price it was executed at ("Kurs"), if printed.
        price: Option<Price>,
        /// A sale's gain in euro cents as the bank works it out for the
        /// tax, negative for a loss: its "Veräußerungsgewinn" or
        /// "Veräußerungsverlust nach Differenzmethode", if printed.
        gain: Option<i64>,
    },
    /// Income paid out, or nothing, as for a "Vorabpauschale" without tax.
    Income {
        security: Security,
        /// The day of payment ("Zahltag").
        day: String,
        /// In cents: paid out if positive, charged if negative.
        amount: i64,
        /// The IBAN its money was settled on; empty if none is printed.
        iban: String,
    },
    /// The order a cancellation takes back.
    Cancelled { order: String },
    /// The units of a security held on a day, and its price then.
    Held {
        security: Security,
        day: String,
        units: i64,
        price: Price,
    },
}

/// A security as a document names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Security {
    pub isin: String,
    /// Its name, the first line of its "Wertpapierbezeichnung".
    pub name: String,
    /// The currency its price is printed in, if the document prints one.
    pub currency: Option<String>,
}

/// What the document of `lines` says of the depot: `Some` empty for a
/// document of another kind, `None` for one of these that cannot be read in
/// full.
pub fn read(lines: &[&str]) -> Option<Vec<Fact>> {
    if let Some(order) = lines
        .first()
        .and_then(|first| first.strip_prefix("Storno der Ordernummer "))
    {
        return Some(vec![Fact::Cancelled {
            order: order.trim().to_string(),
        }]);
    }
    if let Some(at) = lines
        .iter()
        .position(|line| line.starts_with("Wertpapierabrechnung "))
    {
        return trade(&lines[at..]).map(|fact| vec![fact]);
    }
    if lines.iter().any(|line| line.starts_with("Zahltag ")) {
        return income(lines).map(|fact| vec![fact]);
    }
    if let Some(day) = statement_day(lines) {
        return held(lines, &day);
    }
    Some(Vec::new())
}

/// The text after `label` on the first line starting with it.
fn after<'a>(lines: &[&'a str], label: &str) -> Option<&'a str> {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(label))
        .map(str::trim)
}

/// The security "ISIN (WKN) LU0000000001 (A00001)" and "Wertpapierbezeichnung
/// Beispiel Fonds" name, its price in the currency "Kurs EUR 612,85" names.
fn security(lines: &[&str]) -> Option<Security> {
    let isin = after(lines, "ISIN (WKN) ")?.split_whitespace().next()?;
    if !is_isin(isin) {
        return None;
    }
    let name = after(lines, "Wertpapierbezeichnung ")?;
    let currency = after(lines, "Kurs ")
        .and_then(|price| price.split_whitespace().next())
        .filter(|currency| currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase()))
        .map(str::to_string);
    Some(Security {
        isin: isin.to_string(),
        name: name.to_string(),
        currency,
    })
}

/// The amount after "Endbetrag zu Ihren Lasten EUR" or "Gesamtbetrag zu
/// Ihren Gunsten EUR": positive in the owner's favour.
fn total(lines: &[&str], label: &str) -> Option<i64> {
    let rest = after(lines, label)?;
    let (favour, rest) = if let Some(rest) = rest.strip_prefix("zu Ihren Gunsten ") {
        (1, rest)
    } else if let Some(rest) = rest.strip_prefix("zu Ihren Lasten ") {
        (-1, rest)
    } else {
        // "Gesamtbetrag EUR 0,00", "Gesamtbetrag 0,00": nothing either way.
        let nothing = amount(rest.strip_prefix("EUR ").unwrap_or(rest))? == 0;
        return nothing.then_some(0);
    };
    let amount = amount(rest.strip_prefix("EUR ")?)?;
    Some(favour * amount)
}

/// A buy or sale: "Wertpapierabrechnung Kauf aus Sparplan", "Verkauf".
fn trade(lines: &[&str]) -> Option<Fact> {
    let sale = match lines[0]
        .strip_prefix("Wertpapierabrechnung ")?
        .split_whitespace()
        .next()?
    {
        "Kauf" => false,
        "Verkauf" => true,
        _ => return None,
    };
    let units = units(after(lines, "Nominale Stück ")?)?;
    // "Ausführungstag 21.03.2025", "Ausführungstag / -zeit 15.01.2025 um 09:04:28 Uhr".
    let executed = after(lines, "Ausführungstag ")?;
    let day = date(
        executed
            .strip_prefix("/ -zeit ")
            .unwrap_or(executed)
            .split_whitespace()
            .next()?,
    )?;
    let amount = total(lines, "Endbetrag ")?;
    if (amount > 0) != sale {
        return None;
    }
    Some(Fact::Trade {
        sale,
        order: after(lines, "Ordernummer ")?.to_string(),
        security: security(lines)?,
        units,
        day,
        amount: amount.abs(),
        iban: after(lines, "Abrechnungs-IBAN ")?.to_string(),
        price: after(lines, "Kurs ").and_then(Price::read),
        gain: gain(lines),
    })
}

/// "Veräußerungsgewinn nach Differenzmethode 3.437,60 EUR" or
/// "Veräußerungsverlust nach Differenzmethode -63,53 EUR": the bank's own
/// gain of a sale, negative for a loss.
fn gain(lines: &[&str]) -> Option<i64> {
    [
        "Veräußerungsgewinn nach Differenzmethode ",
        "Veräußerungsverlust nach Differenzmethode ",
    ]
    .iter()
    .find_map(|label| after(lines, label))
    .and_then(|gain| gain.strip_suffix(" EUR"))
    .and_then(amount)
}

/// Income: its security, "Zahltag 05.01.2022" and "Gesamtbetrag zu Ihren
/// Gunsten EUR 25,00"; one headed "*** Storno ***" takes it back. Older
/// notices of nothing print no IBAN.
fn income(lines: &[&str]) -> Option<Fact> {
    let amount = total(lines, "Gesamtbetrag ")?;
    let cancelled = lines.first() == Some(&"*** Storno ***");
    Some(Fact::Income {
        security: security(lines)?,
        day: date(after(lines, "Zahltag ")?)?,
        amount: if cancelled { -amount } else { amount },
        iban: after(lines, "Abrechnungs-IBAN ")
            .unwrap_or_default()
            .to_string(),
    })
}

/// The day a depot statement holds the units of: "Depotauszug per
/// 31.03.2025", or the year end "wir übersenden Ihnen hiermit die zum
/// 31.12.2024 abgeschlossene Aufstellung" names.
fn statement_day(lines: &[&str]) -> Option<String> {
    static YEAR_END: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"zum (\d\d\.\d\d\.\d{4}) abgeschlossene Aufstellung").expect("a valid pattern")
    });
    if let Some(day) = after(lines, "Depotauszug per ") {
        return date(day);
    }
    if !lines.contains(&"Jahresdepotauszug") {
        return None;
    }
    lines
        .iter()
        .find_map(|line| YEAR_END.captures(line))
        .and_then(|found| date(&found[1]))
}

/// The units and price of each security a depot statement lists:
/// "10,09695 Stück Carmignac Patrimoine FCP 710,01 EUR 7.168,94 EUR", and
/// its "ISIN (WKN): FR0010135103 (A0DPW0)" below it.
fn held(lines: &[&str], day: &str) -> Option<Vec<Fact>> {
    static HELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([\d.]+,\d+) Stück (.+?) ([\d.]+,\d+) ([A-Z]{3}) [\d.]+,\d\d EUR$")
            .expect("a valid pattern")
    });
    let mut facts = Vec::new();
    let mut listed: Option<(i64, String, Price)> = None;
    for line in lines {
        if let Some(found) = HELD.captures(line) {
            if listed.is_some() {
                return None;
            }
            listed = Some((
                units(&found[1])?,
                found[2].to_string(),
                Price {
                    currency: found[4].to_string(),
                    fraction: decimal(&found[3])?,
                },
            ));
        } else if let Some(isin) = line.strip_prefix("ISIN (WKN): ") {
            let (units, name, price) = listed.take()?;
            let isin = isin.split_whitespace().next()?;
            if !is_isin(isin) {
                return None;
            }
            facts.push(Fact::Held {
                security: Security {
                    isin: isin.to_string(),
                    name,
                    currency: Some(price.currency.clone()),
                },
                day: day.to_string(),
                units,
                price,
            });
        }
    }
    if listed.is_some() {
        return None;
    }
    // "Anzahl Posten: 3": as many as listed.
    let count: usize = after(lines, "Anzahl Posten: ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    (count == facts.len()).then_some(facts)
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    fn read_sample(name: &str) -> Option<Vec<Fact>> {
        let pdf = crate::test_app::document_sample(name);
        let lines = crate::recognition::lines_of(&pdf).unwrap();
        read(&lines.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn security(isin: &str, name: &str, currency: &str) -> Security {
        Security {
            isin: isin.into(),
            name: name.into(),
            currency: Some(currency.into()),
        }
    }

    const IBAN: &str = "DE34 5001 0517 0987 6543 21";

    fn price(currency: &str, fraction: (i64, i64)) -> Price {
        Price {
            currency: currency.into(),
            fraction,
        }
    }

    #[test]
    fn a_buy_is_its_units_day_of_execution_and_endbetrag() {
        assert_eq!(
            read_sample("ing-buy-2025"),
            Some(vec![Fact::Trade {
                sale: false,
                order: "100000101.001".into(),
                security: security("IE0000000002", "Beispiel World ETF", "EUR"),
                units: 1_500_000,
                day: "2025-01-15".into(),
                amount: 100_00,
                iban: IBAN.into(),
                price: Some(price("EUR", (66_67, 100))),
                gain: None,
            }])
        );
    }

    #[test]
    fn a_sale_brings_its_endbetrag_the_commission_taken_off_and_the_banks_gain() {
        assert_eq!(
            read_sample("ing-sale-2025"),
            Some(vec![Fact::Trade {
                sale: true,
                order: "100000102.001".into(),
                security: security("LU0000000001", "Beispiel Fonds", "USD"),
                units: 10_500_000,
                day: "2025-05-21".into(),
                amount: 1_855_00,
                iban: IBAN.into(),
                price: Some(price("USD", (200_00, 100))),
                gain: Some(-60_00),
            }])
        );
    }

    #[test]
    fn an_older_notice_is_read_alike() {
        assert_eq!(
            read_sample("ing-trade-settlement"),
            Some(vec![Fact::Trade {
                sale: false,
                order: "100000001.001".into(),
                security: security("LU0000000001", "Beispiel Fonds", "EUR"),
                units: 489_520,
                day: "2016-02-15".into(),
                amount: 300_00,
                iban: IBAN.into(),
                price: Some(price("EUR", (612_8452, 10_000))),
                gain: None,
            }])
        );
    }

    #[test]
    fn a_cancellation_names_the_order_it_takes_back() {
        assert_eq!(
            read_sample("ing-cancellation"),
            Some(vec![Fact::Cancelled {
                order: "100000001.001".into()
            }])
        );
    }

    #[test]
    fn income_is_its_money_on_its_day_of_payment() {
        assert_eq!(
            read_sample("ing-distribution-2025"),
            Some(vec![Fact::Income {
                security: Security {
                    currency: None,
                    ..security("IE0000000002", "Beispiel World ETF", "")
                },
                day: "2025-03-05".into(),
                amount: 12_34,
                iban: IBAN.into(),
            }])
        );
        assert_eq!(
            read_sample("ing-advance-lump-sum"),
            Some(vec![Fact::Income {
                security: Security {
                    currency: None,
                    ..security("LU0000000001", "Beispiel Fonds", "")
                },
                day: "2025-01-02".into(),
                amount: 0,
                iban: IBAN.into(),
            }])
        );
    }

    #[test]
    fn income_of_nothing_may_print_no_direction_and_a_cancelled_one_takes_it_back() {
        let lines = |first: &'static str| {
            vec![
                first,
                "ISIN (WKN) FR0000000003 (A00003)",
                "Wertpapierbezeichnung Beispiel Patrimoine",
                "Zahltag 31.12.2017",
                "Gesamtbetrag 0,00",
            ]
        };
        let nothing = Fact::Income {
            security: Security {
                isin: "FR0000000003".into(),
                name: "Beispiel Patrimoine".into(),
                currency: None,
            },
            day: "2017-12-31".into(),
            amount: 0,
            iban: String::new(),
        };
        assert_eq!(
            read(&lines("Ertragsthesaurierung")),
            Some(vec![nothing.clone()])
        );
        assert_eq!(read(&lines("*** Storno ***")), Some(vec![nothing]));
    }

    #[test]
    fn a_depot_statement_holds_each_securitys_units_on_the_day_it_is_per() {
        let held = |isin, name, units, at| Fact::Held {
            security: security(isin, name, "EUR"),
            day: "2025-03-31".into(),
            units,
            price: price("EUR", at),
        };
        assert_eq!(
            read_sample("ing-depot-statement-2025"),
            Some(vec![
                held("LU0000000001", "Beispiel Fonds", 10_500_000, (180_00, 100)),
                held(
                    "IE0000000002",
                    "Beispiel World ETF",
                    101_500_000,
                    (60_00, 100)
                ),
            ])
        );
        let at_year_end = read_sample("ing-year-end-depot-statement").unwrap();
        assert_eq!(
            at_year_end[0],
            Fact::Held {
                security: security("LU0000000001", "Beispiel Fonds", "USD"),
                day: "2024-12-31".into(),
                units: 10_500_000,
                price: price("USD", (195_00, 100)),
            }
        );
        assert_eq!(at_year_end.len(), 2);
    }

    #[test]
    fn a_depot_statement_missing_a_security_cannot_be_read() {
        let lines = [
            "Depotauszug per 31.03.2025",
            "10,50000 Stück Beispiel Fonds 180,00 EUR 1.890,00 EUR",
            "ISIN (WKN): LU0000000001 (A00001)",
            "Anzahl Posten: 2 Gesamtkurswert 7.980,00 EUR",
        ];
        assert_eq!(read(&lines), None);
    }

    #[test]
    fn other_documents_say_nothing() {
        assert_eq!(read_sample("ing-cost-statement"), Some(vec![]));
        assert_eq!(read_sample("ing-letter"), Some(vec![]));
    }
}
