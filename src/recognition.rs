//! Recognizing an uploaded PDF (US-18): which bank's statement it is, of
//! which account and for which period, read from the text the PDF holds;
//! or which bank's other document, of which account, date and type (US-21).
//! Documents of DNB, N26, DKB (statements in both its layouts), ING Diba,
//! HypoVereinsbank and 1822direkt (US-79, US-84, US-87, US-88), and of the
//! small senders: BHW, Union Investment, Bank of Scotland, ATB, Storebrand,
//! Postbank and Wüstenrot (US-89), and Minveo's (US-85); anything else is
//! not recognized.

mod bank_document;
mod minveo;
mod small_senders;

pub use bank_document::{AccountNumber, BankDocument, file_date};

/// A bank whose statements the app recognizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bank {
    Dnb,
    N26,
    Dkb,
    IngDiba,
    Hvb,
    Direkt1822,
    Bhw,
    UnionInvestment,
    BankOfScotland,
    Atb,
    Storebrand,
    Postbank,
    Wuestenrot,
    Minveo,
}

/// A document, as recognized.
#[derive(Debug, Clone, PartialEq)]
pub enum Recognized {
    /// A statement of an account over a period (US-18).
    Statement(Statement),
    /// Any other document of the bank (US-21).
    BankDocument(BankDocument),
}

/// A statement, as recognized.
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub bank: Bank,
    /// The account's number as the statement prints it, or its IBAN where it
    /// prints no other (N26).
    pub number: String,
    /// The account's IBAN, without spaces; empty where the statement prints
    /// none (ATB), which is then filed by its number alone (US-79).
    pub iban: String,
    pub period: Period,
    /// The balance the period starts from, with the account's currency: what
    /// a new account made from the statement starts at (US-19). `None` where
    /// the statement could not be read that far.
    pub opening: Option<Money>,
    /// The day it was issued, `YYYY-MM-DD`: the date it prints, or its
    /// period's last day where it prints none (DKB until 2023). Of two
    /// statements of an account, the later issued is the newer (US-27).
    pub issued: String,
    /// The statement's own name for the account, "Pluss brukskonto",
    /// "Girokonto": what a new account proposed from it is named by
    /// (US-92). `None` where it prints none.
    pub account_name: Option<String>,
    /// The depot whose cash account the statement is of (ADR-0013), if it
    /// names one: a new depot is proposed beside a new account (US-92).
    pub depot: Option<StatementDepot>,
}

/// A depot a statement names, as it prints it.
#[derive(Debug, Clone, PartialEq)]
pub struct StatementDepot {
    pub number: String,
    /// Its name, as for an account; `None` where it prints none.
    pub name: Option<String>,
}

use my_money_types::{Money, Period};

impl Statement {
    /// What tells its account apart in the archive: its IBAN, or its
    /// number where it prints none (US-79).
    pub fn account_key(&self) -> &str {
        match self.iban.as_str() {
            "" => &self.number,
            iban => iban,
        }
    }
}

impl Bank {
    /// Its recognizer and the recognizer's version, recorded with every
    /// document it recognizes: raised whenever what it reads of the bank's
    /// documents changes, so those recognized before are read again (US-28).
    pub fn recognizer(self) -> &'static str {
        match self {
            Bank::Dnb => "dnb-1",
            Bank::N26 => "n26-1",
            Bank::Dkb => "dkb-1",
            Bank::IngDiba => "ing-diba-1",
            Bank::Hvb => "hvb-1",
            Bank::Direkt1822 => "1822direkt-1",
            Bank::Bhw => "bhw-1",
            Bank::UnionInvestment => "union-investment-1",
            Bank::BankOfScotland => "bank-of-scotland-1",
            Bank::Atb => "atb-1",
            Bank::Storebrand => "storebrand-1",
            Bank::Postbank => "postbank-1",
            Bank::Wuestenrot => "wuestenrot-1",
            Bank::Minveo => "minveo-1",
        }
    }

    /// The bank whose name, as the app shows it, is `name`.
    pub fn named(name: &str) -> Option<Bank> {
        [
            Bank::Dnb,
            Bank::N26,
            Bank::Dkb,
            Bank::IngDiba,
            Bank::Hvb,
            Bank::Direkt1822,
            Bank::Bhw,
            Bank::UnionInvestment,
            Bank::BankOfScotland,
            Bank::Atb,
            Bank::Storebrand,
            Bank::Postbank,
            Bank::Wuestenrot,
            Bank::Minveo,
        ]
        .into_iter()
        .find(|bank| bank.name() == name)
    }

    /// The bank's name, as the app shows it.
    pub fn name(self) -> &'static str {
        match self {
            Bank::Dnb => "DNB",
            Bank::N26 => "N26",
            Bank::Dkb => "DKB",
            // As KMyMoney names the bank, and so the ledger.
            Bank::IngDiba => "ING Diba",
            Bank::Hvb => "HypoVereinsbank",
            Bank::Direkt1822 => "1822direkt",
            Bank::Bhw => "BHW Bausparkasse",
            Bank::UnionInvestment => "Union Investment",
            Bank::BankOfScotland => "Bank of Scotland",
            Bank::Atb => "ATB",
            // KMyMoney names no bank for these.
            Bank::Storebrand => "Storebrand",
            Bank::Postbank => "Postbank",
            Bank::Wuestenrot => "Wüstenrot",
            // As KMyMoney names it, whether Minveo or DAB BNP Paribas, which
            // keeps its depot, sent the document (US-85).
            Bank::Minveo => "Minveo",
        }
    }
}

/// The statement or bank document `pdf` is, if the app recognizes it; `file`
/// is the name of its file, which dates a bank document that prints no date
/// of its own (US-79). Anything that is not a PDF, or one it cannot read, is
/// not recognized either.
pub fn recognize(pdf: &[u8], file: &str) -> Option<Recognized> {
    let text = text_of(pdf)?;
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let statement = dnb(&lines)
        .or_else(|| n26(&lines))
        .or_else(|| dkb(&lines))
        .or_else(|| ing_diba(&lines))
        .or_else(|| hvb(&lines))
        .or_else(|| direkt1822(&lines))
        .or_else(|| small_senders::statement(&lines))
        .or_else(|| minveo::statement(&lines));
    match statement {
        Some(statement) => Some(Recognized::Statement(statement)),
        None => bank_document::recognize(&lines, file).map(Recognized::BankDocument),
    }
}

/// The statement `pdf` is, if the app recognizes it as one.
pub fn recognize_statement(pdf: &[u8]) -> Option<Statement> {
    match recognize(pdf, "")? {
        Recognized::Statement(statement) => Some(statement),
        Recognized::BankDocument(_) => None,
    }
}

/// The lines of text `pdf` holds, trimmed, without empty ones, as the
/// documents are recognized by them; `None` if it cannot be read.
pub(crate) fn lines_of(pdf: &[u8]) -> Option<Vec<String>> {
    Some(
        text_of(pdf)?
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// Whether the PDF reader can read `pdf` at all: a broken PDF it cannot is
/// left to file, as one it does not recognize.
pub fn is_readable(pdf: &[u8]) -> bool {
    text_of(pdf).is_some()
}

/// The text `pdf` holds, if it can be read. Its pages may hold comments in
/// their content, as DAB's printing software writes them, where the PDF
/// reader stops reading the page: it is read without them (US-85).
fn text_of(pdf: &[u8]) -> Option<String> {
    let uncommented = crate::pdf_reader::guarded(|| without_comments(pdf));
    let read = uncommented.as_deref().unwrap_or(pdf);
    crate::pdf_reader::guarded(|| pdf_extract::extract_text_from_mem(read).ok())
}

/// `pdf` with the lines of its pages' content that are comments left out;
/// `None` if it has none, or cannot be read so.
fn without_comments(pdf: &[u8]) -> Option<Vec<u8>> {
    let mut document = lopdf::Document::load_mem(pdf).ok()?;
    let mut changed = false;
    let pages: Vec<_> = document.get_pages().into_values().collect();
    for page in pages {
        let content = document.get_page_content(page).ok()?;
        let lines = content.split(|byte| *byte == b'\n');
        if !lines.clone().any(|line| line.starts_with(b"%")) {
            continue;
        }
        let kept: Vec<u8> = lines
            .filter(|line| !line.starts_with(b"%"))
            .flat_map(|line| line.iter().copied().chain(*b"\n"))
            .collect();
        document.change_page_content(page, kept).ok()?;
        changed = true;
    }
    if !changed {
        return None;
    }
    let mut saved = Vec::new();
    document.save_to(&mut saved).ok()?;
    Some(saved)
}

/// DNB's statement: "Kontoutskrift for 1226.56.04461 Pluss brukskonto", the
/// IBAN on a line of its own, and its period from the day after the previous
/// statement's ("Saldo forrige utskrift 30.12.2022") up to the new balance's
/// ("Ny saldo per 31.01.2023"). A first statement has "Ny konto" instead of
/// a previous one.
fn dnb(lines: &[&str]) -> Option<Statement> {
    if !lines.iter().any(|l| l.contains("DNBANOKKXXX")) {
        return None;
    }
    // "Kontoutskrift for 1234.56.78903      Pluss brukskonto".
    let mut heading = after(lines, "Kontoutskrift for")?.split_whitespace();
    let number = heading.next()?.to_string();
    let account_name = Some(heading.collect::<Vec<_>>().join(" ")).filter(|n| !n.is_empty());
    let iban = iban(after(lines, "Internasjonalt kontonummer (IBAN)")?)?;
    let end = date(first_word(after(lines, "Ny saldo per")?)?)?;
    let (start, opening) = match after(lines, "Saldo forrige utskrift") {
        Some(previous) => {
            let mut words = previous.split_whitespace();
            let start = day_after(words.next()?)?;
            (Some(start), currency_and_amount(words))
        }
        None => (
            None,
            currency_and_amount(after(lines, "Ny konto")?.split_whitespace()),
        ),
    };
    // "Dato 31.01.2025", above the number; the table's head starts with
    // "Dato" too.
    let issued = lines
        .iter()
        .filter_map(|l| l.strip_prefix("Dato"))
        .find_map(date)
        .unwrap_or_else(|| end.clone());
    Some(Statement {
        bank: Bank::Dnb,
        number,
        iban,
        period: Period { start, end },
        opening,
        issued,
        account_name,
        depot: None,
    })
}

/// N26's statement: "Kontoauszug Nr. 01/2023" with its period on the next
/// line, "01.01.2023 bis 31.01.2023"; the account's IBAN is the first on the
/// page, under the owner's address, with N26's BIC.
fn n26(lines: &[&str]) -> Option<Statement> {
    let at = lines
        .iter()
        .position(|l| l.starts_with("Kontoauszug Nr."))?;
    let (start, end) = lines.get(at + 1)?.split_once(" bis ")?;
    let owner = lines.iter().find(|l| l.starts_with("IBAN:"))?;
    let (iban_text, bic) = owner.trim_start_matches("IBAN:").split_once('•')?;
    if !bic.contains("NTSBDEB1") {
        return None;
    }
    let iban = iban(iban_text)?;
    // "Dein alter Kontostand +1.000,00€", on the summary's page.
    let opening = after(lines, "Dein alter Kontostand")
        .and_then(|balance| balance.strip_suffix('€'))
        .and_then(amount)
        .map(|amount| Money {
            currency: "EUR".into(),
            amount,
        });
    let end = date(end)?;
    // "Erstellt am" at the end of a line, its date at the end of the next.
    let issued = lines
        .iter()
        .position(|l| l.ends_with("Erstellt am"))
        .and_then(|at| lines.get(at + 1))
        .and_then(|l| l.split_whitespace().last())
        .and_then(date)
        .unwrap_or_else(|| end.clone());
    Some(Statement {
        bank: Bank::N26,
        number: iban.clone(),
        iban,
        period: Period {
            start: Some(date(start)?),
            end,
        },
        opening,
        issued,
        account_name: None,
        depot: None,
    })
}

/// DKB's statement, in either layout. Until 2023: "Kontoauszug Nummer 005 /
/// 2009 vom 06.05.2009 bis 05.06.2009" and "Kontonummer 1003088091 / IBAN DE81
/// …". From October 2023: "Girokonto 1003088091, DE81 …, DKB-Cash", the
/// opening balance "Kontostand am 04.07.2023, Auszug Nr. 5" and the closing
/// one "Kontostand am 04.10.2023 um 18:05 Uhr"; the period starts the day
/// after the opening balance's, as it ends on the closing balance's.
fn dkb(lines: &[&str]) -> Option<Statement> {
    if !lines.iter().any(|l| l.starts_with("Deutsche Kreditbank")) {
        return None;
    }
    if let Some(heading) = after(lines, "Kontoauszug Nummer") {
        let (_, period) = heading.split_once(" vom ")?;
        let (start, end) = period.split_once(" bis ")?;
        let (number, iban_text) = after(lines, "Kontonummer")?.split_once("/ IBAN")?;
        let end = date(first_word(end)?)?;
        return Some(Statement {
            bank: Bank::Dkb,
            number: number.trim().to_string(),
            iban: iban(iban_text)?,
            period: Period {
                start: Some(date(start)?),
                end: end.clone(),
            },
            opening: dkb_old_opening(lines),
            // This layout prints no date of its own.
            issued: end,
            account_name: None,
            depot: None,
        });
    }
    let mut account = after(lines, "Girokonto")?.split(',');
    let number = account.next()?.trim().to_string();
    let iban = iban(account.next()?)?;
    let opening = lines.iter().find_map(|l| {
        l.strip_prefix("Kontostand am")
            .filter(|r| r.contains("Auszug Nr."))
    })?;
    let closing = lines.iter().find_map(|l| {
        l.strip_prefix("Kontostand am")
            .filter(|r| r.contains(" um "))
    })?;
    // "Kontostand am 04.07.2023, Auszug Nr.    5               1.000,00":
    // the balance is the last word, in the euros the table heads say.
    let opening_balance = opening
        .split_whitespace()
        .last()
        .and_then(amount)
        .map(|amount| Money {
            currency: "EUR".into(),
            amount,
        });
    let end = date(first_word(closing)?)?;
    // The letter's date, "5. Oktober 2023", on a line of its own.
    let issued = lines
        .iter()
        .find_map(|l| german_date(l))
        .unwrap_or_else(|| end.clone());
    Some(Statement {
        bank: Bank::Dkb,
        number,
        iban,
        period: Period {
            start: Some(day_after(first_word(opening)?.trim_end_matches(','))?),
            end,
        },
        opening: opening_balance,
        issued,
        account_name: Some("Girokonto".into()),
        depot: None,
    })
}

/// ING Diba's statement, of the Girokonto or the Extra-Konto: "Girokonto
/// Nummer 0123456789" with its heading on the next line, "Kontoauszug Oktober
/// 2018" for a month, "Kontoauszug 2014" for a year, or "Kontoauszug" alone
/// for the last one before the account was closed, which runs from its
/// month's first day up to its date. The date, "Datum 31.10.2018", the
/// opening balance, "Alter Saldo 0,00 Euro", and the IBAN, "IBAN DE12 5001
/// …", stand in the box beside the address.
fn ing_diba(lines: &[&str]) -> Option<Statement> {
    if !lines.iter().any(|l| l.contains("INGDDEFFXXX")) {
        return None;
    }
    let at = lines.iter().position(|l| {
        (l.starts_with("Girokonto Nummer") || l.starts_with("Extra-Konto Nummer"))
            && l.split_whitespace().count() == 3
    })?;
    // "Girokonto Nummer 0123456789": the name, then the number.
    let account_name = lines[at].split_whitespace().next().map(String::from);
    let number = lines[at].split_whitespace().last()?.to_string();
    let heading = lines.get(at + 1)?.strip_prefix("Kontoauszug")?.trim();
    let issued = date(after(lines, "Datum")?)?;
    let iban = iban(after(lines, "IBAN")?)?;
    let opening = after(lines, "Alter Saldo")
        .and_then(|balance| balance.strip_suffix("Euro"))
        .and_then(amount)
        .map(|amount| Money {
            currency: "EUR".into(),
            amount,
        });
    let issued_on = time::Date::parse(&issued, ISO).ok()?;
    let (start, end) = match heading.split_whitespace().collect::<Vec<_>>()[..] {
        [month, year] => month_days(year.parse().ok()?, german_month(month)?)?,
        [year] => {
            let year: i32 = year.parse().ok()?;
            (
                time::Date::from_calendar_date(year, time::Month::January, 1).ok()?,
                time::Date::from_calendar_date(year, time::Month::December, 31).ok()?,
            )
        }
        [] => (issued_on.replace_day(1).ok()?, issued_on),
        _ => return None,
    };
    Some(Statement {
        bank: Bank::IngDiba,
        number,
        iban,
        period: Period {
            start: Some(start.format(ISO).ok()?),
            end: end.format(ISO).ok()?,
        },
        opening,
        issued,
        account_name,
        depot: None,
    })
}

/// HypoVereinsbank's statement, in every layout from 2007 to 2019: under
/// the heading "Kontonummer Bankleitzahl Datum Umsatzzeitraum …" a line with
/// the number, the bank code ("700 202 70"), the date the statement was
/// issued and its period ("28.07.2007-20.08.2007"). The old balance is "Ihr
/// alter Kontostand EUR 1.507,72+", "Ihr alter Kontostand per 01.11.2018: EUR
/// 13.739,70+", or the amount on the next line, after "per 03.09.2010"; its
/// sign follows it. The IBAN stands in the box under the heading from late
/// 2007, at the end of the statement before; other accounts' IBANs, of
/// transfers, may stand on it too, so it is the one made of the bank code
/// and the number.
fn hvb(lines: &[&str]) -> Option<Statement> {
    if !lines.iter().any(|l| l.contains("HYVEDEMM")) {
        return None;
    }
    let at = lines.iter().position(|l| {
        l.split_whitespace()
            .take(4)
            .eq(["Kontonummer", "Bankleitzahl", "Datum", "Umsatzzeitraum"])
    })?;
    let fields: Vec<&str> = lines.get(at + 1)?.split_whitespace().collect();
    let [number, code @ .., issued, period, _statement, _sheet] = &fields[..] else {
        return None;
    };
    let code = code.concat();
    if !number.bytes().all(|b| b.is_ascii_digit()) || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (start, end) = period.split_once('-')?;
    // Printed in groups of any size or none: "DE13 7002 0270 0657 2224 37",
    // "DE13 70020270 0657222437", "DE13700202700657222437".
    let own = format!("{code}{number:0>10}");
    let iban = lines.iter().find_map(|line| {
        let joined: String = line.split_whitespace().collect();
        let at = joined.find(&own)?.checked_sub(4)?;
        let iban = joined.get(at..at + 4 + own.len())?;
        let check = iban.as_bytes();
        (iban.starts_with("DE") && check[2].is_ascii_digit() && check[3].is_ascii_digit())
            .then(|| iban.to_string())
    })?;
    let opening = lines
        .iter()
        .position(|l| l.starts_with("Ihr alter Kontostand"))
        .and_then(|at| {
            let balance = |line: &str| {
                let word = line.split_whitespace().last()?;
                match word.strip_suffix('+') {
                    Some(credit) => amount(credit),
                    None => amount(word.strip_suffix('-')?).map(|debit| -debit),
                }
            };
            balance(lines[at]).or_else(|| balance(lines.get(at + 1)?))
        })
        .map(|amount| Money {
            currency: "EUR".into(),
            amount,
        });
    Some(Statement {
        bank: Bank::Hvb,
        number: number.to_string(),
        iban,
        period: Period {
            start: Some(date(start)?),
            end: date(end)?,
        },
        opening,
        issued: date(issued)?,
        account_name: None,
        depot: None,
    })
}

/// 1822direkt's statement of its Tagesgeld account, in both its layouts.
/// Until August 2008 it is of the month it is headed with, "Auszug
/// 2008-01", and starts from "— Anfangssaldo — H 1.000,00 EUR", "H" for a
/// credit and "S" for a debit, the IBAN after "IBAN . . . . :". From
/// September 2008 it is of the days of "Umsätze vom 30.12.2014 bis
/// 31.01.2015" and starts from "Anfangssaldo vom 30.12.2014 + 2.345,67 €*",
/// the IBAN after "IBAN:", and from 2016 on the account's line, "A:
/// 1822direkt-CashSkyline, IBAN DE12 …". Neither prints the day it was
/// issued: it is its period's last. The account's number is the one its
/// IBAN holds.
fn direkt1822(lines: &[&str]) -> Option<Statement> {
    /// 1822direkt's bank code, as its IBANs hold it.
    const CODE: &str = "50050201";
    if !lines.iter().any(|l| l.starts_with("1822direkt")) {
        return None;
    }
    let iban = lines.iter().find_map(|l| {
        let printed = match l.strip_prefix("A: ") {
            Some(account) => account.split_once(", IBAN ")?.1,
            None => {
                let label = l.strip_prefix("IBAN")?.trim_start_matches([' ', '.']);
                label.strip_prefix(':')?.split("BIC").next()?
            }
        };
        iban(printed)
    })?;
    if iban.len() != 22 || !iban.starts_with("DE") || iban[4..12] != *CODE {
        return None;
    }
    let number = german_number(&iban)?;
    let (start, end, opening) = if let Some(period) = lines
        .iter()
        .find_map(|l| Some(l.split_once("Umsätze vom ")?.1))
    {
        let (start, end) = period.split_once(" bis ")?;
        let opening = after(lines, "Anfangssaldo vom").and_then(|rest| {
            let mut words = rest.split_whitespace().skip(1);
            signed(words.next()?, words.next()?)
        });
        (date(start)?, date(end)?, opening)
    } else {
        let heading = after(lines, "Auszug ")?;
        let (year, month) = heading.split_once('-')?;
        let (first, last) = month_days(year.parse().ok()?, month.parse().ok()?)?;
        let opening = lines.iter().find_map(|l| {
            let mut words = l.split_once("— Anfangssaldo —")?.1.split_whitespace();
            signed(words.next()?, words.next()?)
        });
        (first.format(ISO).ok()?, last.format(ISO).ok()?, opening)
    };
    Some(Statement {
        bank: Bank::Direkt1822,
        number,
        iban,
        period: Period {
            start: Some(start),
            end: end.clone(),
        },
        opening: opening.map(|amount| Money {
            currency: "EUR".into(),
            amount,
        }),
        issued: end,
        account_name: None,
        depot: None,
    })
}

/// The account's number a German IBAN holds: its last ten digits.
fn german_number(iban: &str) -> Option<String> {
    (iban.len() == 22 && iban.starts_with("DE")).then(|| iban[12..].to_string())
}

/// An amount 1822direkt prints after its sign: "+" or "H" for a credit, "-"
/// or "S" for a debit.
fn signed(sign: &str, printed: &str) -> Option<i64> {
    let amount = amount(printed)?;
    match sign {
        "+" | "H" => Some(amount),
        "-" | "S" => Some(-amount),
        _ => None,
    }
}

/// The first and the last day of the month numbered `month` of `year`.
pub(crate) fn month_days(year: i32, month: u8) -> Option<(time::Date, time::Date)> {
    let month = time::Month::try_from(month).ok()?;
    Some((
        time::Date::from_calendar_date(year, month, 1).ok()?,
        time::Date::from_calendar_date(year, month, month.length(year)).ok()?,
    ))
}

/// A month's number by its German name.
fn german_month(name: &str) -> Option<u8> {
    GERMAN_MONTHS
        .iter()
        .position(|m| *m == name)
        .map(|index| index as u8 + 1)
}

const GERMAN_MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

/// A date written out the German way, "5. Oktober 2023", as `YYYY-MM-DD`;
/// `None` if `text` is anything else.
fn german_date(text: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let day: u8 = words.next()?.strip_suffix('.')?.parse().ok()?;
    let month = german_month(words.next()?)?;
    let year: i32 = words.next()?.parse().ok()?;
    if words.next().is_some() {
        return None;
    }
    time::Date::from_calendar_date(year, time::Month::try_from(month).ok()?, day)
        .ok()?
        .format(ISO)
        .ok()
}

/// The opening balance of DKB's statement until 2023: under "ALTER
/// KONTOSTAND" and "NEUER KONTOSTAND" come both balances, the old first, each
/// marked H (credit) or S (debit), and then their currency.
fn dkb_old_opening(lines: &[&str]) -> Option<Money> {
    let at = lines.iter().position(|l| *l == "NEUER KONTOSTAND")?;
    let (balance, mark) = lines.get(at + 1)?.rsplit_once(' ')?;
    let amount = amount(balance)?;
    let amount = match mark {
        "H" => amount,
        "S" => -amount,
        _ => return None,
    };
    let currency = lines.get(at + 3)?;
    let shaped = currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase());
    shaped.then(|| Money {
        currency: currency.to_string(),
        amount,
    })
}

/// A currency's code followed by an amount, as DNB prints a balance: "NOK
/// 12.345,67".
fn currency_and_amount<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<Money> {
    let currency = words.next()?;
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some(Money {
        currency: currency.into(),
        amount: amount(words.next()?)?,
    })
}

/// An amount printed the German or Norwegian way, "-1.234,56" or
/// "+1.000,00", in cents (øre).
pub(crate) fn amount(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, digits) = match text
        .strip_prefix('-')
        .or_else(|| text.strip_prefix('\u{2212}'))
    {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, cents) = digits.split_once(',')?;
    if cents.len() != 2 || whole.is_empty() {
        return None;
    }
    let whole: String = whole.chars().filter(|c| *c != '.').collect();
    if !whole.bytes().all(|b| b.is_ascii_digit()) || !cents.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = whole.parse::<i64>().ok()?.checked_mul(100)? + cents.parse::<i64>().ok()?;
    Some(if negative { -value } else { value })
}

/// The rest of the first line that starts with `label`.
fn after<'a>(lines: &[&'a str], label: &str) -> Option<&'a str> {
    lines
        .iter()
        .find_map(|l| l.strip_prefix(label))
        .map(str::trim)
}

/// The first word of `text`, such as a date before what follows it.
fn first_word(text: &str) -> Option<&str> {
    text.split_whitespace().next()
}

/// An IBAN as printed, in groups or not, without its spaces; `None` if it
/// is not shaped like one.
fn iban(text: &str) -> Option<String> {
    let iban: String = text.split_whitespace().collect();
    let shaped = iban.len() >= 15
        && iban.len() <= 34
        && iban[..2].bytes().all(|b| b.is_ascii_uppercase())
        && iban[2..].bytes().all(|b| b.is_ascii_alphanumeric());
    shaped.then_some(iban)
}

const PRINTED: &[time::format_description::FormatItem<'static>] =
    time::macros::format_description!("[day].[month].[year]");
const ISO: &[time::format_description::FormatItem<'static>] =
    time::macros::format_description!("[year]-[month]-[day]");

/// A date printed as `DD.MM.YYYY`, as `YYYY-MM-DD`.
pub(crate) fn date(text: &str) -> Option<String> {
    time::Date::parse(text.trim(), PRINTED)
        .ok()?
        .format(ISO)
        .ok()
}

/// The day after a date printed as `DD.MM.YYYY`, as `YYYY-MM-DD`.
fn day_after(text: &str) -> Option<String> {
    time::Date::parse(text.trim(), PRINTED)
        .ok()?
        .next_day()?
        .format(ISO)
        .ok()
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;
    use crate::test_app::document_sample;
    use my_money_types::DocumentType;

    fn sample(name: &str) -> Vec<u8> {
        let path = format!(
            "{}/testdata/statements/{name}.pdf",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    fn money(currency: &str, amount: i64) -> Money {
        Money {
            currency: currency.into(),
            amount,
        }
    }

    fn period(start: &str, end: &str) -> Period {
        Period {
            start: Some(start.into()),
            end: end.into(),
        }
    }

    #[test]
    fn a_dnb_current_account_statement_is_recognized() {
        assert_eq!(
            recognize_statement(&sample("dnb-current")),
            Some(Statement {
                bank: Bank::Dnb,
                number: "1234.56.78903".into(),
                iban: "NO1212345678903".into(),
                period: period("2025-01-01", "2025-01-31"),
                opening: Some(money("NOK", 12_345_67)),
                issued: "2025-01-31".into(),
                account_name: Some("Pluss brukskonto".into()),
                depot: None,
            })
        );
    }

    #[test]
    fn a_dnb_savings_account_statement_is_recognized() {
        assert_eq!(
            recognize_statement(&sample("dnb-savings")),
            Some(Statement {
                bank: Bank::Dnb,
                number: "1234.60.11112".into(),
                iban: "NO3412346011112".into(),
                period: period("2025-01-01", "2025-12-31"),
                opening: Some(money("NOK", 100_000_00)),
                issued: "2025-12-31".into(),
                account_name: Some("Sparekonto Pluss".into()),
                depot: None,
            })
        );
    }

    #[test]
    fn a_dnb_statement_labelled_only_sparekonto_is_recognized() {
        assert_eq!(
            recognize_statement(&sample("dnb-sparekonto")),
            Some(Statement {
                bank: Bank::Dnb,
                number: "1234.60.33334".into(),
                iban: "NO7812346033334".into(),
                period: period("2025-01-01", "2025-12-31"),
                opening: Some(money("NOK", 100_000_00)),
                issued: "2025-12-31".into(),
                account_name: Some("Sparekonto".into()),
                depot: None,
            })
        );
    }

    #[test]
    fn a_first_statement_names_no_previous_balance_and_so_no_start() {
        assert_eq!(
            recognize_statement(&sample("dnb-first")),
            Some(Statement {
                bank: Bank::Dnb,
                number: "1234.70.22223".into(),
                iban: "NO5612347022223".into(),
                period: Period {
                    start: None,
                    end: "2025-12-01".into(),
                },
                opening: Some(money("NOK", 0)),
                issued: "2025-12-01".into(),
                account_name: Some("Fastrenteinnskudd 6 mnd".into()),
                depot: None,
            })
        );
    }

    #[test]
    fn an_n26_statement_is_of_the_owners_iban_not_of_another_n26_account_on_it() {
        assert_eq!(
            recognize_statement(&sample("n26")),
            Some(Statement {
                bank: Bank::N26,
                number: "DE11100110012600000001".into(),
                iban: "DE11100110012600000001".into(),
                period: period("2025-01-01", "2025-01-31"),
                opening: Some(money("EUR", 1_000_00)),
                issued: "2025-02-03".into(),
                account_name: None,
                depot: None,
            })
        );
    }

    #[test]
    fn a_dkb_statement_in_the_layout_until_2023_is_recognized() {
        assert_eq!(
            recognize_statement(&sample("dkb-old")),
            Some(Statement {
                bank: Bank::Dkb,
                number: "1012345678".into(),
                iban: "DE22120300001012345678".into(),
                period: period("2022-12-31", "2023-01-24"),
                opening: Some(money("EUR", 1_000_00)),
                issued: "2023-01-24".into(),
                account_name: None,
                depot: None,
            })
        );
    }

    #[test]
    fn a_dkb_statement_in_the_layout_from_october_2023_is_recognized() {
        assert_eq!(
            recognize_statement(&sample("dkb-new")),
            Some(Statement {
                bank: Bank::Dkb,
                number: "1012345678".into(),
                iban: "DE22120300001012345678".into(),
                period: period("2023-07-05", "2023-10-04"),
                opening: Some(money("EUR", 1_000_00)),
                issued: "2023-10-05".into(),
                account_name: Some("Girokonto".into()),
                depot: None,
            })
        );
    }

    #[test]
    fn an_ing_diba_girokonto_statement_is_of_the_month_it_is_headed_with() {
        assert_eq!(
            recognize_statement(&sample("ing-giro")),
            Some(Statement {
                bank: Bank::IngDiba,
                number: "0123456789".into(),
                iban: "DE12500105170123456789".into(),
                period: period("2021-02-01", "2021-02-28"),
                opening: Some(money("EUR", 1_500_00)),
                issued: "2021-02-26".into(),
                account_name: Some("Girokonto".into()),
                depot: None,
            })
        );
    }

    #[test]
    fn an_ing_diba_extra_konto_statement_is_of_the_year_it_is_headed_with() {
        assert_eq!(
            recognize_statement(&sample("ing-extra")),
            Some(Statement {
                bank: Bank::IngDiba,
                number: "0987654321".into(),
                iban: "DE34500105170987654321".into(),
                period: period("2023-01-01", "2023-12-31"),
                opening: Some(money("EUR", 1_000_00)),
                issued: "2023-12-29".into(),
                account_name: Some("Extra-Konto".into()),
                depot: None,
            })
        );
    }

    #[test]
    fn the_last_ing_diba_statement_of_a_closed_account_runs_up_to_its_date() {
        assert_eq!(
            recognize_statement(&sample("ing-giro-closed")).map(|s| s.period),
            Some(period("2022-12-01", "2022-12-30"))
        );
    }

    #[test]
    fn hypovereinsbank_statements_are_read_in_every_layout_from_2007_to_2019() {
        let giro = |period: Period, opening: i64, issued: &str| Statement {
            bank: Bank::Hvb,
            number: "612345678".into(),
            iban: "DE12700202700612345678".into(),
            period,
            opening: Some(money("EUR", opening)),
            issued: issued.into(),
            account_name: None,
            depot: None,
        };
        // The IBAN at the end, and the old balance on its line.
        assert_eq!(
            recognize_statement(&sample("hvb-giro-2007")),
            Some(giro(
                period("2007-07-28", "2007-08-20"),
                1_000_00,
                "2007-08-21"
            ))
        );
        // The IBAN in the box at the top, the old balance on the next line.
        assert_eq!(
            recognize_statement(&sample("hvb-giro-2010")),
            Some(giro(
                period("2010-09-03", "2010-10-04"),
                -1_234_56,
                "2010-10-05"
            ))
        );
        // The IBAN in groups, beside another account's at the same bank.
        assert_eq!(
            recognize_statement(&sample("hvb-giro-2018")),
            Some(giro(
                period("2018-11-01", "2018-11-30"),
                12_345_67,
                "2018-12-03"
            ))
        );
    }

    #[test]
    fn statements_of_1822direkt_are_read_in_both_layouts_and_issued_on_their_periods_last_day() {
        let tagesgeld = |period: Period, opening: i64, issued: &str| Statement {
            bank: Bank::Direkt1822,
            number: "0123456789".into(),
            iban: "DE12500502010123456789".into(),
            period,
            opening: Some(money("EUR", opening)),
            issued: issued.into(),
            account_name: None,
            depot: None,
        };
        // Until August 2008: of the month it is headed with.
        assert_eq!(
            recognize_statement(&sample("1822-mega-2008")),
            Some(tagesgeld(
                period("2008-01-01", "2008-01-31"),
                1_000_00,
                "2008-01-31"
            ))
        );
        // From September 2008: of the days of its "Umsätze vom … bis …".
        assert_eq!(
            recognize_statement(&sample("1822-2014")),
            Some(tagesgeld(
                period("2014-12-30", "2015-01-31"),
                2_345_67,
                "2015-01-31"
            ))
        );
        // From 2016: the IBAN on the account's line.
        assert_eq!(
            recognize_statement(&sample("1822-2016")),
            Some(tagesgeld(
                period("2015-12-30", "2016-01-31"),
                2_345_67,
                "2016-01-31"
            ))
        );
    }

    #[test]
    fn minveos_statement_is_of_the_depots_cash_account_and_names_the_depot() {
        assert_eq!(
            recognize_statement(&sample("minveo")),
            Some(Statement {
                bank: Bank::Minveo,
                number: "1234567006".into(),
                iban: "DE12701204001234567006".into(),
                period: period("2021-02-01", "2021-02-28"),
                opening: Some(money("EUR", 1_686_61)),
                issued: "2021-03-11".into(),
                account_name: Some("Verrechnungskonto".into()),
                depot: Some(StatementDepot {
                    number: "001234567006".into(),
                    name: None,
                }),
            })
        );
    }

    #[test]
    fn statements_of_the_small_senders_are_recognized() {
        let eur = |amount: i64| Some(money("EUR", amount));
        // BHW's yearly statement of the Bausparvertrag.
        assert_eq!(
            recognize_statement(&sample("bhw-2021")),
            Some(Statement {
                bank: Bank::Bhw,
                number: "1234567801".into(),
                iban: "DE12254102001234567801".into(),
                period: period("2021-01-01", "2021-12-31"),
                opening: eur(1_234_56),
                issued: "2021-12-31".into(),
                account_name: None,
                depot: None,
            })
        );
        // Bank of Scotland's, of the year of its number, with its number
        // printed or not.
        let tagesgeld = |period: Period, opening: i64, issued: &str| Statement {
            bank: Bank::BankOfScotland,
            number: "0000123456".into(),
            iban: "DE12502205000000123456".into(),
            period,
            opening: Some(money("EUR", opening)),
            issued: issued.into(),
            account_name: None,
            depot: None,
        };
        assert_eq!(
            recognize_statement(&sample("bos-2013")),
            Some(tagesgeld(
                period("2013-01-01", "2013-12-31"),
                1_000_00,
                "2013-12-31"
            ))
        );
        assert_eq!(
            recognize_statement(&sample("bos-2015")),
            Some(tagesgeld(
                period("2015-01-01", "2015-12-31"),
                1_012_34,
                "2015-12-31"
            ))
        );
        // ATB's list of transactions, which prints no IBAN.
        assert_eq!(
            recognize_statement(&sample("atb-transactions")),
            Some(Statement {
                bank: Bank::Atb,
                number: "9001123456100".into(),
                iban: String::new(),
                period: period("2018-01-01", "2018-12-31"),
                opening: eur(2_000_00),
                issued: "2019-05-03".into(),
                account_name: None,
                depot: None,
            })
        );
        // Postbank's prints no period, only the day it ends on.
        assert_eq!(
            recognize_statement(&sample("postbank")),
            Some(Statement {
                bank: Bank::Postbank,
                number: "0123456789".into(),
                iban: "DE12700100800123456789".into(),
                period: Period {
                    start: None,
                    end: "2007-02-07".into()
                },
                opening: eur(1_234_56),
                issued: "2007-02-07".into(),
                account_name: None,
                depot: None,
            })
        );
        // Wüstenrot's, inside its yearly letter, dated by the month.
        assert_eq!(
            recognize_statement(&sample("wuestenrot")),
            Some(Statement {
                bank: Bank::Wuestenrot,
                number: "0123456789".into(),
                iban: "DE12604200000123456789".into(),
                period: period("2019-01-01", "2019-12-31"),
                opening: eur(1_000_00),
                issued: "2020-01-01".into(),
                account_name: None,
                depot: None,
            })
        );
    }

    #[test]
    fn a_statement_is_issued_on_the_date_it_prints_or_else_on_its_periods_last_day() {
        let issued = |name: &str| recognize_statement(&sample(name)).map(|s| s.issued);
        // DNB's "Dato", N26's "Erstellt am", DKB's letter date.
        assert_eq!(issued("dnb-current").as_deref(), Some("2025-01-31"));
        assert_eq!(issued("dnb-first").as_deref(), Some("2025-12-01"));
        assert_eq!(issued("n26").as_deref(), Some("2025-02-03"));
        assert_eq!(issued("dkb-new").as_deref(), Some("2023-10-05"));
        assert_eq!(issued("dkb-turn").as_deref(), Some("2025-01-06"));
        // DKB's layout until 2023 prints none.
        assert_eq!(issued("dkb-old").as_deref(), Some("2023-01-24"));
    }

    /// What the app reads of the sample bank document `name`.
    fn read_bank_document(name: &str) -> (Bank, Option<String>, String, DocumentType) {
        match recognize(&document_sample(name), &format!("{name}.pdf")) {
            Some(Recognized::BankDocument(read)) => (
                read.bank,
                read.account.map(|account| account.number),
                read.date,
                read.document_type,
            ),
            other => panic!("{name} is read as {other:?}"),
        }
    }

    #[test]
    fn bank_documents_are_recognized_by_bank_account_date_and_type() {
        use DocumentType::*;
        let some = |number: &str| Some(number.to_string());
        let cases = [
            // Of all accounts: about none of them; dated at the year's end.
            ("dnb-tax-summary", Bank::Dnb, None, "2024-12-31", TaxSummary),
            ("dkb-tax-summary", Bank::Dkb, None, "2017-12-31", TaxSummary),
            (
                "n26-fee-statement",
                Bank::N26,
                some("DE11100110012600000001"),
                "2025-03-17",
                FeeStatement,
            ),
            (
                "dkb-fee-statement",
                Bank::Dkb,
                some("DE22120300001012345678"),
                "2025-01-01",
                FeeStatement,
            ),
            // Of the month it shows.
            (
                "dnb-depot-report",
                Bank::Dnb,
                some("1234.45.67890"),
                "2024-04-30",
                DepotReport,
            ),
            // The owner's account, not the one the money came from.
            (
                "dnb-transaction-notice",
                Bank::Dnb,
                some("1234.60.11112"),
                "2024-08-27",
                TransactionNotice,
            ),
            (
                "dnb-interest-change",
                Bank::Dnb,
                some("1234.60.11112"),
                "2025-06-25",
                InterestChange,
            ),
            (
                "dnb-change-of-terms",
                Bank::Dnb,
                None,
                "2022-12-14",
                ChangeOfTerms,
            ),
            (
                "n26-terms",
                Bank::N26,
                None,
                "2022-05-25",
                TermsAndConditions,
            ),
            (
                "dnb-letter",
                Bank::Dnb,
                some("1234.70.22223"),
                "2024-07-10",
                Letter,
            ),
            // Of the depot, not of the account the money is paid from.
            (
                "ing-trade-settlement",
                Bank::IngDiba,
                some("1234567890"),
                "2016-02-16",
                TransactionNotice,
            ),
            (
                "ing-income-settlement",
                Bank::IngDiba,
                some("1234567890"),
                "2022-01-05",
                TransactionNotice,
            ),
            (
                "ing-depot-report",
                Bank::IngDiba,
                some("1234567890"),
                "2019-07-13",
                DepotReport,
            ),
            (
                "ing-cost-statement",
                Bank::IngDiba,
                some("1234567890"),
                "2021-03-11",
                FeeStatement,
            ),
            (
                "ing-cancellation",
                Bank::IngDiba,
                some("1234567890"),
                "2016-04-19",
                TransactionNotice,
            ),
            (
                "ing-tax-certificate",
                Bank::IngDiba,
                None,
                "2021-12-31",
                TaxSummary,
            ),
            (
                "ing-fee-statement",
                Bank::IngDiba,
                some("DE12500105170123456789"),
                "2020-12-31",
                FeeStatement,
            ),
            (
                "ing-income-summary",
                Bank::IngDiba,
                None,
                "2021-12-31",
                TaxSummary,
            ),
            // Dated by the month it is headed with.
            (
                "hvb-change-of-terms",
                Bank::Hvb,
                None,
                "2018-05-01",
                ChangeOfTerms,
            ),
            // Dated by the day it was delivered.
            ("hvb-letter", Bank::Hvb, None, "2017-03-02", Letter),
            // Dated "Frankfurt, 27. M¨arz 2007", as the PDF reader reads
            // the umlaut.
            (
                "1822-interest-change",
                Bank::Direkt1822,
                None,
                "2007-03-27",
                InterestChange,
            ),
            // Dated on a line of its own.
            (
                "1822-change-of-terms",
                Bank::Direkt1822,
                None,
                "2017-10-20",
                ChangeOfTerms,
            ),
            // Dated by the month it is written in, "Frankfurt, November 2008".
            ("1822-letter", Bank::Direkt1822, None, "2008-11-01", Letter),
        ];
        for (name, bank, account, date, document_type) in cases {
            assert_eq!(
                read_bank_document(name),
                (bank, account, date.to_string(), document_type),
                "{name}"
            );
        }
    }

    #[test]
    fn bank_documents_of_the_small_senders_are_recognized() {
        use DocumentType::*;
        let some = |number: &str| Some(number.to_string());
        let cases = [
            // By its "Datum" above the letter; the account it debits is
            // not the owner's at BHW.
            ("bhw-letter", Bank::Bhw, None, "2019-12-27", Letter),
            // Of the depot; its yearly papers begin with the tax summary's
            // explanation, yet are a depot report.
            (
                "union-depot-report",
                Bank::UnionInvestment,
                some("12345678"),
                "2022-12-31",
                DepotReport,
            ),
            (
                "union-tax-summary",
                Bank::UnionInvestment,
                some("12345678"),
                "2022-12-31",
                TaxSummary,
            ),
            // Dated by the month only.
            (
                "union-letter",
                Bank::UnionInvestment,
                some("12345678"),
                "2023-02-01",
                Letter,
            ),
            (
                "bos-tax-summary",
                Bank::BankOfScotland,
                None,
                "2013-12-31",
                TaxSummary,
            ),
            (
                "bos-terms",
                Bank::BankOfScotland,
                None,
                "2009-11-03",
                TermsAndConditions,
            ),
            // Of the one account it names.
            (
                "atb-tax-summary",
                Bank::Atb,
                some("9001123456100"),
                "2016-12-31",
                TaxSummary,
            ),
            (
                "storebrand-depot-report",
                Bank::Storebrand,
                None,
                "2024-01-04",
                DepotReport,
            ),
            (
                "storebrand-transaction-notice",
                Bank::Storebrand,
                None,
                "2023-02-01",
                TransactionNotice,
            ),
        ];
        for (name, bank, account, date, document_type) in cases {
            assert_eq!(
                read_bank_document(name),
                (bank, account, date.to_string(), document_type),
                "{name}"
            );
        }
    }

    #[test]
    fn minveos_documents_are_recognized_by_depot_or_bank_date_and_type() {
        use DocumentType::*;
        // The depot by its number as each prints it; `None` for the bank.
        let depot = |number: &str| Some(number.to_string());
        let cases = [
            // DAB's notices of the depot, dated as written in Munich.
            (
                "minveo-trade",
                depot("1234567006"),
                "2020-12-01",
                TransactionNotice,
            ),
            (
                "minveo-sale",
                depot("1234567006"),
                "2020-11-02",
                TransactionNotice,
            ),
            (
                "minveo-distribution",
                depot("1234567006"),
                "2021-02-18",
                TransactionNotice,
            ),
            (
                "minveo-advance-tax",
                depot("1234567006"),
                "2021-01-13",
                TransactionNotice,
            ),
            (
                "minveo-fund-notice",
                depot("1234567006"),
                "2021-02-01",
                TransactionNotice,
            ),
            (
                "minveo-depot-statement",
                depot("1234567006"),
                "2022-01-26",
                DepotReport,
            ),
            // Its reports, by their "Konto/Depotnummer".
            (
                "minveo-portfolio",
                depot("001234567006"),
                "2025-04-02",
                DepotReport,
            ),
            (
                "minveo-performance",
                depot("001234567006"),
                "2024-03-19",
                DepotReport,
            ),
            (
                "minveo-closed-trades",
                depot("001234567006"),
                "2024-03-19",
                DepotReport,
            ),
            // Of the portfolio's or the customer's number: under the bank.
            ("minveo-year-end", None, "2022-01-26", DepotReport),
            ("minveo-loss-threshold", None, "2025-06-20", DepotReport),
            ("minveo-fee", None, "2021-04-07", FeeStatement),
            ("minveo-cost-statement", None, "2022-07-19", FeeStatement),
            ("minveo-tax-certificate", None, "2021-12-31", TaxSummary),
            ("minveo-income-summary", None, "2021-12-31", TaxSummary),
            ("minveo-anlage-so", None, "2021-12-31", TaxSummary),
            // Minveo's terms by the month of their "Stand", DAB's by the
            // month their print code gives.
            ("minveo-terms", None, "2019-07-01", TermsAndConditions),
            ("minveo-price-list", None, "2023-02-01", TermsAndConditions),
            ("minveo-change-of-terms", None, "2022-12-01", ChangeOfTerms),
            ("minveo-letter", None, "2025-06-11", Letter),
        ];
        for (name, account, date, document_type) in cases {
            assert_eq!(
                read_bank_document(name),
                (Bank::Minveo, account, date.to_string(), document_type),
                "{name}"
            );
        }
        // Of the depot, never of the account its number is in the IBAN of.
        let of_depot = |name: &str| match recognize(&document_sample(name), "x.pdf") {
            Some(Recognized::BankDocument(read)) => read.account.map(|account| account.depot),
            other => panic!("{name} is read as {other:?}"),
        };
        // A KYC notice, with DAB's form to sign, prints no date of its own
        // but the owner's birth date on the form: dated by its file's name.
        match recognize(
            &document_sample("minveo-kyc"),
            "2024-10-21 KYC-UPDATE-1234567.pdf",
        ) {
            Some(Recognized::BankDocument(read)) => assert_eq!(
                (read.bank, read.account, read.date, read.document_type),
                (Bank::Minveo, None, "2024-10-21".to_string(), Letter)
            ),
            other => panic!("minveo-kyc is read as {other:?}"),
        }
        assert_eq!(of_depot("minveo-trade"), Some(true));
        assert_eq!(of_depot("minveo-portfolio"), Some(true));
        // A form the owner fills in is left to file.
        assert_eq!(
            recognize(&document_sample("minveo-form"), "x_20250101.pdf"),
            None
        );
    }

    #[test]
    fn a_bank_document_that_prints_no_date_is_dated_by_its_file_name() {
        let letter = document_sample("ing-letter");
        let read = |file: &str| match recognize(&letter, file) {
            Some(Recognized::BankDocument(read)) => Some((read.date, read.document_type)),
            _ => None,
        };
        // As ING Diba's downloads are named, or as the owner names files.
        assert_eq!(
            read("Information_20161215.pdf"),
            Some(("2016-12-15".into(), DocumentType::Letter))
        );
        assert_eq!(
            read("Persoenliche_Nachricht_20221028_2.pdf"),
            Some(("2022-10-28".into(), DocumentType::Letter))
        );
        assert_eq!(
            read("2022-11-06 Selbstauskunft.pdf"),
            Some(("2022-11-06".into(), DocumentType::Letter))
        );
        // As HypoVereinsbank named a download, the date right after a word.
        let agb = document_sample("hvb-agb-change");
        assert_eq!(
            match recognize(&agb, "AGB_Verbraucherrechte20140715.pdf") {
                Some(Recognized::BankDocument(read)) =>
                    Some((read.bank, read.date, read.document_type)),
                _ => None,
            },
            Some((Bank::Hvb, "2014-07-15".into(), DocumentType::ChangeOfTerms))
        );
        // A name with no date, or one that is no day, leaves it unrecognized.
        assert_eq!(read("agb-girokonto.pdf"), None);
        assert_eq!(read("Information_20161315.pdf"), None);
    }

    #[test]
    fn a_statement_that_cannot_be_read_is_no_bank_document() {
        type Reader = fn(&[&str]) -> Option<Statement>;
        // Each without its IBAN, so its reader cannot read it.
        let cases: [(&str, &str, Reader, &str); 3] = [
            ("ing-giro", "IBAN", ing_diba, "Kontoauszug_20210301.pdf"),
            (
                "hvb-giro-2010",
                "DE12",
                hvb,
                "612345678_Kontoauszug_20101005.pdf",
            ),
            ("1822-2014", "IBAN", direkt1822, "Kontoauszug_20150131.pdf"),
        ];
        for (name, dropped, reader, file) in cases {
            let text = std::fs::read_to_string(format!(
                "{}/testdata/statements/{name}.txt",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap();
            let lines: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with(dropped))
                .collect();
            assert_eq!(reader(&lines), None, "{name}");
            assert_eq!(bank_document::recognize(&lines, file), None, "{name}");
        }
    }

    #[test]
    fn a_credit_card_statement_is_no_bank_document() {
        assert_eq!(
            recognize(&document_sample("dkb-credit-card"), "dkb-credit-card.pdf"),
            None
        );
    }

    #[test]
    fn a_statement_is_recognized_as_a_statement_not_as_a_bank_document() {
        assert!(matches!(
            recognize(&sample("dnb-current"), "dnb-current.pdf"),
            Some(Recognized::Statement(_))
        ));
    }

    #[test]
    fn a_pdf_whose_pages_hold_comments_is_read_past_them() {
        // DAB's printing software writes comments into a page's content,
        // where the PDF reader stops (US-85).
        let text = text_of(&document_sample("minveo-loss-threshold")).unwrap_or_default();
        assert!(
            text.contains("Mitteilung zur Wertentwicklung Ihres Depots"),
            "{text:?}"
        );
    }

    #[test]
    fn anything_else_is_not_recognized() {
        assert_eq!(recognize(b"not a PDF at all", "x_20250101.pdf"), None);
        assert_eq!(recognize(b"%PDF-1.4 cut short", "x_20250101.pdf"), None);
        // A PDF, but no statement: the generator's own description.
        let letter = std::fs::read(format!(
            "{}/testdata/documents/letter.pdf",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert_eq!(recognize(&letter, "letter.pdf"), None);
    }
}
