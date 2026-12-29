//! What VPS's documents of the ASK's VPS account say of its shares (US-55),
//! as DNB's securities service sends them: a notice of change
//! ("Endringsmelding") with each lot of the employee share program moved
//! in ("Overført") or shares bought ("Kjøpt"), its amount, shares and
//! price, and the shares held after it ("Ny beholdning"); a notice of
//! payment ("Melding om utbetaling") with a dividend, its money and the
//! shares it is paid on; and the year-end statement ("Årsoppgave",
//! "Beholdningsoppgave") with the shares held and their market price at
//! the year's end.
//!
//! Read from the rows of the PDF's pages; each security's lines follow the
//! line naming it with its ISIN.

use std::sync::LazyLock;

use regex::Regex;

use super::dnb_funds::{Fact, Shares, amount, decimal, units};

/// What the VPS document of `rows` says: `None` for a document of another
/// kind, `Some(None)` for one of these that cannot be read in full.
pub fn read(rows: &[&str]) -> Option<Option<Vec<Fact>>> {
    if rows
        .iter()
        .any(|row| row.starts_with("ENDRINGSMELDING NR."))
    {
        return Some(change(rows));
    }
    if rows
        .iter()
        .any(|row| row.starts_with("MELDING OM UTBETALING NR."))
    {
        return Some(payment(rows));
    }
    static YEAR_END: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:ÅRSOPPGAVE|BEHOLDNINGSOPPGAVE) (\d{4})$").expect("a valid pattern")
    });
    let year = rows.iter().find_map(|row| YEAR_END.captures(row))?;
    if !rows.iter().any(|row| row.starts_with("VPS-konto ")) {
        return None;
    }
    Some(year_end(rows, &year[1]))
}

/// The line naming a security, with its ISIN.
fn security(row: &str) -> Option<(String, String)> {
    static SECURITY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(.+?) ISIN: ([A-Z]{2}[A-Z0-9]{9}\d)$").expect("a valid pattern")
    });
    let found = SECURITY.captures(row)?;
    Some((found[1].to_string(), found[2].to_string()))
}

/// A number of shares as VPS prints it, "1.260" with dots between the
/// thousands, in millionths.
fn shares(text: &str) -> Option<i64> {
    units(&text.replace('.', ""))
}

/// A notice of change: each lot moved in and each buy, and the shares held
/// after them on the notice's day. A change of another kind cannot be read.
fn change(rows: &[&str]) -> Option<Vec<Fact>> {
    static CHANGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(\S+) (\d\d\.\d\d\.\d{4}) NOK (-?[\d.]+,\d\d) ([\d.,]+) Kurs NOK ([\d.]+,\d+)$",
        )
        .expect("a valid pattern")
    });
    let day = rows
        .iter()
        .find_map(|row| row.strip_prefix("Dato: "))
        .and_then(|day| crate::recognition::date(day.trim()))?;
    let mut facts = Vec::new();
    let mut named: Option<(String, String)> = None;
    for row in rows {
        if let Some(found) = security(row) {
            named = Some(found);
        } else if let Some(found) = CHANGE.captures(row) {
            let kind = match &found[1] {
                "Overført" => Shares::Lot,
                "Kjøpt" => Shares::Buy,
                _ => return None,
            };
            let (name, isin) = named.clone()?;
            facts.push(Fact::Shares {
                kind,
                name,
                isin,
                day: crate::recognition::date(&found[2])?,
                units: shares(&found[4])?,
                price: Some(decimal(&found[5])?),
                amount: amount(&found[3])?,
            });
        } else if let Some(held) = row.strip_prefix("Ny beholdning ") {
            let (name, isin) = named.clone()?;
            facts.push(Fact::Held {
                fund: name,
                isin: Some(isin),
                day: day.clone(),
                units: shares(held.trim())?,
            });
        }
    }
    Some(facts)
}

/// A notice of payment: each dividend, on its day ("Disposisjonsdato").
/// A payment of another kind cannot be read.
fn payment(rows: &[&str]) -> Option<Vec<Fact>> {
    static PAID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^Utbetalt til bankkonto: .* NOK ([\d.]+,\d\d)$").expect("a valid pattern")
    });
    static FOR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^Utbytte for ([\d.]+) à ").expect("a valid pattern"));
    if !rows.contains(&"Utbytte aksjer/egenkapitalbevis") {
        return None;
    }
    let mut facts = Vec::new();
    let mut named: Option<(String, String)> = None;
    let mut paid: Option<i64> = None;
    let mut on: Option<i64> = None;
    for row in rows {
        if let Some(found) = security(row) {
            named = Some(found);
            paid = None;
            on = None;
        } else if let Some(found) = PAID.captures(row) {
            paid = Some(amount(&found[1])?);
        } else if let Some(found) = FOR.captures(row) {
            on = Some(shares(&found[1])?);
        } else if let Some(day) = row.strip_prefix("Disposisjonsdato ") {
            let (name, isin) = named.clone()?;
            facts.push(Fact::Shares {
                kind: Shares::Dividend,
                name,
                isin,
                day: crate::recognition::date(day.trim())?,
                units: on?,
                price: None,
                amount: paid?,
            });
        }
    }
    (!facts.is_empty()).then_some(facts)
}

/// The year-end statement of `year`: each security's shares held and its
/// market price on the year's last day.
fn year_end(rows: &[&str], year: &str) -> Option<Vec<Fact>> {
    static HELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(.+) Beholdning NOK Antall ([\d.,]+)$").expect("a valid pattern")
    });
    static PRICED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^ISIN ([A-Z]{2}[A-Z0-9]{9}\d) Markedskurs ([\d.]+,\d+) ")
            .expect("a valid pattern")
    });
    let day = format!("{year}-12-31");
    let mut facts = Vec::new();
    for pair in rows.windows(2) {
        let Some(held) = HELD.captures(pair[0]) else {
            continue;
        };
        let priced = PRICED.captures(pair[1])?;
        let fund = held[1].to_string();
        let isin = priced[1].to_string();
        facts.push(Fact::Held {
            fund: fund.clone(),
            isin: Some(isin.clone()),
            day: day.clone(),
            units: shares(&held[2])?,
        });
        facts.push(Fact::Price {
            fund,
            isin: Some(isin),
            day: day.clone(),
            price: decimal(&priced[2])?,
        });
    }
    Some(facts)
}
