//! Recognizing the statements of the small senders (US-89): BHW's,
//! Bank of Scotland's, ATB's, Postbank's and Wüstenrot's. Union Investment
//! and Storebrand send none, only bank documents.

use my_money_types::{Money, Period};

use std::sync::LazyLock;

use regex::Regex;

use super::{
    Bank, ISO, Statement, after, amount, date, first_word, german_date, german_month,
    german_number, iban, month_days,
};

/// The statement `lines` are, if they are one of the small senders'.
pub(super) fn statement(lines: &[&str]) -> Option<Statement> {
    bhw(lines)
        .or_else(|| bank_of_scotland(lines))
        .or_else(|| atb(lines))
        .or_else(|| postbank(lines))
        .or_else(|| wuestenrot(lines))
}

/// BHW's yearly statement of a Bausparvertrag: "Vertragsnummer 1 234 567 8
/// 01", its IBAN after "IBAN:" with BHW's BIC, from the day of "Umsatzverlauf
/// seit dem 01.01.2021." to that of "Kontostand per 31.12.2021", starting
/// from "31.12.20 Saldovortrag 1.234,56"; issued on the date on a line of
/// its own, "31. Dezember 2021".
fn bhw(lines: &[&str]) -> Option<Statement> {
    if !lines.iter().any(|l| l.contains("BHWBDE2HXXX")) {
        return None;
    }
    let number: String = after(lines, "Vertragsnummer")?.split_whitespace().collect();
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let iban = iban(after(lines, "IBAN:")?.split("BIC").next()?)?;
    let start = date(after(lines, "Umsatzverlauf seit dem")?.trim_end_matches('.'))?;
    let end = date(first_word(after(lines, "Kontostand per")?)?)?;
    let opening = lines
        .iter()
        .find_map(|l| l.split_once(" Saldovortrag "))
        .and_then(|(_, balance)| amount(first_word(balance)?));
    let issued = lines
        .iter()
        .find_map(|l| german_date(l))
        .unwrap_or_else(|| end.clone());
    Some(euro_statement(
        Bank::Bhw,
        number,
        iban,
        Period {
            start: Some(start),
            end,
        },
        opening,
        issued,
    ))
}

/// Bank of Scotland's yearly statement of its Tagesgeld account:
/// "Auszugsnummer: 2013-1" for the year, up to and issued on its "Datum:
/// 31.12.2013", starting from "Alter Saldo: 1.000,00", "EUR" after it from
/// 2015; the IBAN after "IBAN:", in groups from its country on ("DE 1250
/// 2205 …"). The account's number is the one its IBAN holds, as from 2015 it
/// prints no other.
fn bank_of_scotland(lines: &[&str]) -> Option<Statement> {
    if !lines.iter().any(|l| l.contains("BOFSDEF1XXX")) {
        return None;
    }
    let (year, _) = after(lines, "Auszugsnummer:")?.split_once('-')?;
    let year: i32 = year.parse().ok()?;
    let (first, _) = month_days(year, 1)?;
    let end = date(after(lines, "Datum:")?)?;
    let iban = iban(lines.iter().find_map(|l| l.split_once("IBAN:"))?.1)?;
    let opening = after(lines, "Alter Saldo:")
        .map(|balance| balance.trim_end_matches("EUR"))
        .and_then(amount);
    Some(euro_statement(
        Bank::BankOfScotland,
        german_number(&iban)?,
        iban,
        Period {
            start: Some(first.format(ISO).ok()?),
            end: end.clone(),
        },
        opening,
        end,
    ))
}

/// ATB's list of an account's transactions, "Kontobewegungen", the only
/// statements it gave: "Kontonummer: 9001-123456-100", from its
/// "Startdatum:" to its "Enddatum:", starting from "Anfangssaldo 2.000,00
/// EUR", issued on its "Datum:". It prints no IBAN.
fn atb(lines: &[&str]) -> Option<Statement> {
    if !lines.contains(&"Kontobewegungen") || !lines.iter().any(|l| l.contains("ATBANL2A")) {
        return None;
    }
    let number = after(lines, "Kontonummer:")?.replace('-', "");
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let opening = after(lines, "Anfangssaldo")
        .and_then(|balance| balance.strip_suffix("EUR"))
        .and_then(amount);
    Some(euro_statement(
        Bank::Atb,
        number,
        String::new(),
        Period {
            start: Some(date(after(lines, "Startdatum:")?)?),
            end: date(after(lines, "Enddatum:")?)?,
        },
        opening,
        date(after(lines, "Datum:")?)?,
    ))
}

/// Postbank's statement of a Girokonto, headed "Kontoauszug": the labels
/// "IBAN", "BIC" and "Kontonummer", then their values, the IBAN in groups;
/// its "Datum 07.02.2007", and "Alter Kontostand Euro 1.234,56 +", its sign
/// after it. It prints no period, only the day it ends on and is issued on,
/// so it has no start, as an account's first statement has none.
fn postbank(lines: &[&str]) -> Option<Statement> {
    if !lines.contains(&"PBNKDEFF") || !lines.contains(&"Kontoauszug") {
        return None;
    }
    let iban = lines.iter().find_map(|l| printed_iban(l))?;
    let end = date(after(lines, "Datum")?)?;
    let opening = after(lines, "Alter Kontostand Euro").and_then(|balance| {
        let mut words = balance.split_whitespace();
        let amount = amount(words.next()?)?;
        match words.next()? {
            "+" => Some(amount),
            "-" => Some(-amount),
            _ => None,
        }
    });
    Some(euro_statement(
        Bank::Postbank,
        german_number(&iban)?,
        iban,
        Period {
            start: None,
            end: end.clone(),
        },
        opening,
        end,
    ))
}

/// Wüstenrot's yearly statement of a Bausparvertrag, among the pages of its
/// yearly letter: the values of "Vertragsnummer:", "Bauspar-IBAN:" and the
/// other labels follow them, the IBAN the one with Wüstenrot's bank code;
/// from the day of "Guthaben 01.01.2019 1.000,00" to that of "Ihr Guthaben
/// 31.12.2019 …". It is dated only by the month, "Im Januar 2020", and so
/// issued on its first day.
fn wuestenrot(lines: &[&str]) -> Option<Statement> {
    /// Wüstenrot's bank code, as its IBANs hold it.
    const CODE: &str = "60420000";
    if !lines.contains(&"Bauspar-IBAN:")
        || !lines
            .iter()
            .any(|l| l.contains("Wüstenrot Bausparkasse AG"))
    {
        return None;
    }
    let iban = lines
        .iter()
        .filter_map(|l| printed_iban(l))
        .find(|iban| iban.get(4..12) == Some(CODE))?;
    let (start, opening) = {
        let mut words = after(lines, "Guthaben ")?.split_whitespace();
        (date(words.next()?)?, words.next().and_then(amount))
    };
    let end = date(first_word(after(lines, "Ihr Guthaben")?)?)?;
    static DATED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bIm (\p{L}+) (\d{4})$").expect("a valid pattern"));
    let issued = lines
        .iter()
        .find_map(|l| {
            let captures = DATED.captures(l)?;
            let (first, _) = month_days(captures[2].parse().ok()?, german_month(&captures[1])?)?;
            first.format(ISO).ok()
        })
        .unwrap_or_else(|| end.clone());
    Some(euro_statement(
        Bank::Wuestenrot,
        german_number(&iban)?,
        iban,
        Period {
            start: Some(start),
            end,
        },
        opening,
        issued,
    ))
}

/// A statement of an account in euros.
fn euro_statement(
    bank: Bank,
    number: String,
    iban: String,
    period: Period,
    opening: Option<i64>,
    issued: String,
) -> Statement {
    Statement {
        bank,
        number,
        iban,
        period,
        opening: opening.map(|amount| Money {
            currency: "EUR".into(),
            amount,
        }),
        issued,
        account_name: None,
        depot: None,
    }
}

/// A German IBAN on a line of its own, in groups: "DE12 6042 0000 0123 4567
/// 89", without spaces.
fn printed_iban(line: &str) -> Option<String> {
    let rest = line.strip_prefix("DE")?;
    if !rest.bytes().all(|b| b.is_ascii_digit() || b == b' ') {
        return None;
    }
    iban(line).filter(|iban| iban.len() == 22)
}
