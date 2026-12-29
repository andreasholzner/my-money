//! What DNB's documents of the aksjesparekonto say of its funds (US-94):
//! the trades of a monthly fund statement ("Transaksjonsoversikt") and of
//! a receipt ("Transaksjonskvittering" up to February 2025, "Kvittering
//! fond" after), each with its fund, day ("Kursdato"), units, price and
//! amount; the units a receipt holds after its trades; and of the ASK as a
//! whole, the account its money is in and its cash on a day, as the
//! half-year and year-end reports ("Aksjesparekonto - Skattemessige
//! verdier"), the tax summary ("Årsoppgave verdipapirer") and the dividend
//! payslip print them.
//!
//! Read from the rows of the PDF's pages, as their columns stand: the
//! header of a table says the order of its columns, which differs from one
//! kind of document to the next.

use std::sync::LazyLock;

use regex::Regex;

/// The reader and its version, as recorded with each document read.
/// Version 2 reads VPS's documents of the ASK's shares too, and the
/// dividend of DNB's payslip (US-55). Version 3 reads the prices the
/// holdings of receipts and monthly statements print (US-58).
pub const READER: &str = "dnb-fund-3";

/// What a document says of the ASK's funds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// A trade of a fund.
    Trade {
        kind: Kind,
        fund: String,
        /// Its "Kursdato", `YYYY-MM-DD`.
        day: String,
        /// Millionths of a unit.
        units: i64,
        /// One unit's price, as an exact fraction: numerator and
        /// denominator.
        price: (i64, i64),
        /// In cents.
        amount: i64,
        /// The account that paid for it, as a monthly statement prints it.
        account: Option<String>,
    },
    /// The units of a fund held on a day, after the document's trades.
    Held {
        fund: String,
        isin: Option<String>,
        day: String,
        units: i64,
    },
    /// The ASK's cash on a day, in cents.
    Cash { day: String, amount: i64 },
    /// The number of the account the ASK's money is in.
    CashAccount { number: String },
    /// Shares of a company that came into the depot or paid out (US-55):
    /// a lot of the employee share program, shares bought, a dividend.
    Shares {
        kind: Shares,
        /// The company, as printed.
        name: String,
        isin: String,
        /// The day of the change, or the dividend's day of payment.
        day: String,
        /// Millionths of a share: those that came in, or for a dividend
        /// those it was paid on.
        units: i64,
        /// One share's price, for a lot or a buy.
        price: Option<(i64, i64)>,
        /// In cents: a lot's or a buy's cost, the bank's charges in it; a
        /// dividend's money paid out.
        amount: i64,
    },
    /// A security's price on a day, as a year-end statement or the
    /// holdings of a receipt or monthly statement print it.
    Price {
        fund: String,
        /// Its ISIN, if printed.
        isin: Option<String>,
        day: String,
        price: (i64, i64),
    },
}

/// What came into the depot or was paid out of it, for shares (US-55).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shares {
    /// A lot of the employee share program, moved into the VPS account
    /// ("Overført"): paid for out of the salary.
    Lot,
    /// Shares bought ("Kjøpt"), paid from the ASK's cash.
    Buy,
    /// A dividend paid onto the ASK's cash.
    Dividend,
}

impl Shares {
    pub fn code(self) -> &'static str {
        match self {
            Shares::Lot => "lot",
            Shares::Buy => "share_buy",
            Shares::Dividend => "dividend",
        }
    }

    pub fn from_code(code: &str) -> Option<Shares> {
        match code {
            "lot" => Some(Shares::Lot),
            "share_buy" => Some(Shares::Buy),
            "dividend" => Some(Shares::Dividend),
            _ => None,
        }
    }
}

/// What a trade is to the depot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Units bought: by the savings plan ("Spareavtale"), or once.
    Buy,
    /// Units sold for money ("Enkeltinnløsning").
    Sale,
    /// Units redeemed to pay the platform fee, the money going to DNB.
    Fee,
}

impl Kind {
    pub fn code(self) -> &'static str {
        match self {
            Kind::Buy => "buy",
            Kind::Sale => "sell",
            Kind::Fee => "fee",
        }
    }

    pub fn from_code(code: &str) -> Option<Kind> {
        match code {
            "buy" => Some(Kind::Buy),
            "sell" => Some(Kind::Sale),
            "fee" => Some(Kind::Fee),
            _ => None,
        }
    }
}

/// What the document of `rows`, issued on `date` (`YYYY-MM-DD`), says of
/// the ASK's funds: `Some` empty for a document of another kind, `None` for
/// one of these that cannot be read in full.
pub fn read(rows: &[&str], date: Option<&str>) -> Option<Vec<Fact>> {
    if rows.contains(&"Aksjesparekonto - Skattemessige verdier") {
        return ask_report(rows, date);
    }
    if rows.contains(&"Bekreftelse på utbetaling av utbytte") {
        return payslip(rows);
    }
    if let Some(facts) = super::dnb_vps::read(rows) {
        return facts;
    }
    if let Some(year) = rows
        .iter()
        .find_map(|row| row.strip_prefix("Årsoppgave verdipapirer "))
    {
        return tax_summary(rows, year);
    }
    if rows.iter().any(|row| is_trades_header(row)) {
        return trades(rows);
    }
    Some(Vec::new())
}

/// Whether `row` heads a table of trades: "Fond Transaksjonstype Kursdato
/// Kurs Antall andeler Beløp" and the like.
fn is_trades_header(row: &str) -> bool {
    row.starts_with("Fond ") && row.contains(" Kursdato ") && row.contains(" Beløp")
}

/// Whether `row` heads a table of what is held: "Fond Kursdato Kurs Antall
/// andeler Beholdning" and the like.
fn is_holdings_header(row: &str) -> bool {
    row.contains(" Kursdato ") && row.contains(" Beholdning") && !row.contains(" Beløp")
}

/// A column of a table, after its "Kursdato".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Account,
    Units,
    Price,
    Amount,
    Other,
}

/// The columns after "Kursdato" a header names, in order.
fn columns(header: &str) -> Vec<Column> {
    let after = header
        .split_once(" Kursdato ")
        .map_or("", |(_, after)| after);
    after
        .split_whitespace()
        .filter_map(|word| match word {
            "Kontonr." => Some(Column::Account),
            "Antall" => Some(Column::Units),
            "Kurs" => Some(Column::Price),
            "Beløp" => Some(Column::Amount),
            "Beholdning" | "Omkost." | "Kvitterings" | "Herav" | "Investert" | "Urealisert" => {
                Some(Column::Other)
            }
            _ => None,
        })
        .collect()
}

/// A row of a table: what stands before its day, the day, and its values.
fn table_row(row: &str) -> Option<(&str, String, Vec<&str>)> {
    static ROW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(.+?) (\d\d)\.(\d\d)\.(\d{4}) (.+)$").expect("a valid pattern")
    });
    let found = ROW.captures(row)?;
    let day = format!("{}-{}-{}", &found[4], &found[3], &found[2]);
    let before = found.get(1)?.as_str();
    let values = found.get(5)?.as_str().split_whitespace().collect();
    Some((before, day, values))
}

/// Whether `row` ends a table.
fn ends_table(row: &str) -> bool {
    [
        "Beholdningsoversikt",
        "(Transaksjonene",
        "*",
        "Sum ",
        "Total ",
        "Dronning ",
        "For nærmere",
    ]
    .iter()
    .any(|start| row.starts_with(start))
}

/// The first words of the kinds of trade DNB prints.
const KINDS: [&str; 9] = [
    "Spareavtale",
    "Tegning",
    "Engangstegning",
    "Kjøp",
    "Enkeltinnløsning",
    "Innløsning",
    "Salg",
    "Kansellert",
    "Overf.",
];

/// A trade as printed, before the cancelled ones are taken out.
struct Printed {
    fund: String,
    kind: String,
    day: String,
    units: i64,
    price: (i64, i64),
    amount: i64,
    account: Option<String>,
}

/// The trades of a monthly statement or a receipt, and for a receipt the
/// units held after them: a monthly statement's ("Aksje- og
/// Kombinasjonsfond") are not, as March 2025's shows none after the move. A trade cancelled on the same document is none,
/// and a move of units to DNB's nominee account ("Overf. Konto Ut",
/// "Overf. Depot Ut") is no trade: the units stay the owner's.
fn trades(rows: &[&str]) -> Option<Vec<Fact>> {
    let mut printed: Vec<Printed> = Vec::new();
    let mut facts = Vec::new();
    let mut monthly = false;
    let mut at = 0;
    while at < rows.len() {
        let row = rows[at];
        at += 1;
        if is_trades_header(row) {
            let columns = columns(row);
            monthly |= columns.contains(&Column::Account);
            let mut in_table = false;
            while at < rows.len() && !ends_table(rows[at]) {
                let row = rows[at];
                at += 1;
                match table_row(row) {
                    Some((before, day, values)) => {
                        printed.push(trade(before, day, &values, &columns)?);
                        in_table = true;
                    }
                    // A kind printed over more than one line.
                    None if in_table => {
                        let last = printed.last_mut().expect("in the table");
                        last.kind = format!("{} {row}", last.kind);
                    }
                    // The rest of the header.
                    None => {}
                }
            }
        } else if is_holdings_header(row) {
            // A receipt's units held; a monthly statement's prices alone.
            let held = !monthly && !row.starts_with("Aksje- og ");
            let columns = columns(row);
            let at_column = |column| columns.iter().position(|c| *c == column);
            while at < rows.len() && !ends_table(rows[at]) {
                let row = rows[at];
                at += 1;
                let Some((fund, day, values)) = table_row(row) else {
                    continue;
                };
                if values.len() != columns.len() {
                    if held {
                        return None;
                    }
                    continue;
                }
                if let Some(price) = at_column(Column::Price).and_then(|i| decimal(values[i])) {
                    facts.push(Fact::Price {
                        fund: fund.to_string(),
                        isin: None,
                        day: day.clone(),
                        price,
                    });
                }
                if held {
                    let units = at_column(Column::Units).and_then(|i| units(values[i]))?;
                    facts.push(Fact::Held {
                        fund: fund.to_string(),
                        isin: None,
                        day,
                        units: units.abs(),
                    });
                }
            }
        }
    }

    let (cancelled, mut trades): (Vec<Printed>, Vec<Printed>) = printed
        .into_iter()
        .partition(|trade| trade.kind.starts_with("Kansellert"));
    for cancel in cancelled {
        let at = trades.iter().position(|trade| {
            trade.fund == cancel.fund
                && trade.day == cancel.day
                && trade.units == cancel.units
                && trade.amount == cancel.amount
                && cancel.kind.ends_with(&trade.kind)
        })?;
        trades.remove(at);
    }
    let mut read = Vec::new();
    for trade in trades {
        let kind = if trade.kind.starts_with("Overf.") {
            continue;
        } else if trade.kind.starts_with("Innløsning") && trade.kind.contains("Plattformhonorar") {
            Kind::Fee
        } else if ["Enkeltinnløsning", "Innløsning", "Salg"]
            .iter()
            .any(|start| trade.kind.starts_with(start))
        {
            Kind::Sale
        } else {
            Kind::Buy
        };
        read.push(Fact::Trade {
            kind,
            fund: trade.fund,
            day: trade.day,
            units: trade.units,
            price: trade.price,
            amount: trade.amount,
            account: trade.account,
        });
    }
    read.extend(facts);
    Some(read)
}

/// A row of a table of trades: the fund and its kind before the day, the
/// values after it in the header's columns.
fn trade(before: &str, day: String, values: &[&str], columns: &[Column]) -> Option<Printed> {
    let words: Vec<&str> = before.split_whitespace().collect();
    let kind_at = words.iter().position(|word| KINDS.contains(word))?;
    if kind_at == 0 || values.len() != columns.len() {
        return None;
    }
    let value = |column: Column| columns.iter().position(|c| *c == column).map(|i| values[i]);
    let account =
        value(Column::Account).filter(|number| !number.trim_matches(['0', '.']).is_empty());
    Some(Printed {
        fund: words[..kind_at].join(" "),
        kind: words[kind_at..].join(" "),
        day,
        units: units(value(Column::Units)?)?.abs(),
        price: decimal(value(Column::Price)?).map(|(n, d)| (n.abs(), d))?,
        amount: amount(value(Column::Amount)?)?.abs(),
        account: account.map(str::to_string),
    })
}

/// The half-year or year-end report of the ASK: its account, its cash and
/// each security's units, on the day of "Inngangsverdi 30.06.2025", or
/// for "Inngangsverdi ved årsslutt" the last day of the year it is issued
/// in.
fn ask_report(rows: &[&str], date: Option<&str>) -> Option<Vec<Fact>> {
    static HELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([A-Z]{2}[A-Z0-9]{9}\d) (.+) (-?[\d.]+,\d+) (-?[\d.]+,\d+) (-?[\d.]+,\d+)$")
            .expect("a valid pattern")
    });
    static CASH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^Formuesverdi kontantdel Finans > Aksjesparekonto (-?[\d.]+,\d\d)(?: |$)")
            .expect("a valid pattern")
    });
    let mut facts = Vec::new();
    if let Some(number) = rows
        .iter()
        .find_map(|row| row.strip_prefix("Kontonummer: "))
    {
        facts.push(Fact::CashAccount {
            number: number.trim().to_string(),
        });
    }
    let as_of = rows
        .iter()
        .find_map(|row| row.strip_prefix("Inngangsverdi "))?;
    let day = if as_of.starts_with("ved årsslutt") {
        format!("{}-12-31", date?.get(..4)?)
    } else {
        crate::recognition::date(as_of.split_whitespace().next()?)?
    };
    let cash = rows.iter().find_map(|row| CASH.captures(row))?;
    facts.push(Fact::Cash {
        day: day.clone(),
        amount: amount(&cash[1])?,
    });
    for found in rows.iter().filter_map(|row| HELD.captures(row)) {
        facts.push(Fact::Held {
            fund: found[2].to_string(),
            isin: Some(found[1].to_string()),
            day: day.clone(),
            units: units(&found[4])?,
        });
    }
    Some(facts)
}

/// A dividend payslip of the ASK: the account its money is paid to, and
/// the dividend (US-55), paid on its "Betalingsdato", in numbers printed
/// with a decimal point and commas between the thousands. Of one with tax
/// withheld only the account is read, and logged: what was withheld has no
/// booking yet, and VPS's notice of it prints only what is paid before tax.
fn payslip(rows: &[&str]) -> Option<Vec<Fact>> {
    if !rows.contains(&"Kontonavn Aksjesparekonto") {
        return Some(Vec::new());
    }
    let value = |label: &str| {
        rows.iter()
            .find_map(|row| row.strip_prefix(label))
            .map(str::trim)
    };
    let mut facts = Vec::new();
    if let Some(number) = value("Bankkonto for oppgjør ") {
        facts.push(Fact::CashAccount {
            number: number.to_string(),
        });
    }
    let english = |text: &str| decimal(&text.replace(',', ""));
    let tax = rows.iter().find_map(|row| {
        row.strip_prefix("Skatt ")
            .filter(|tax| !tax.starts_with('('))
    })?;
    if english(tax)?.0 != 0 {
        tracing::warn!("a dividend payslip of DNB's has tax withheld, which is not booked");
        return Some(facts);
    }
    let paid = value("Netto utbetalt ")?;
    let amount = match english(paid.strip_prefix("NOK ")?)? {
        (cents, 100) => cents,
        _ => return None,
    };
    let (shares, denominator) = english(value("Antall aksjer ")?)?;
    facts.push(Fact::Shares {
        kind: Shares::Dividend,
        name: value("Verdipapirnavn ")?.to_string(),
        isin: value("ISIN ")?.to_string(),
        day: value("Betalingsdato ")?.to_string(),
        units: shares * (1_000_000 / denominator),
        price: None,
        amount,
    });
    Some(facts)
}

/// The tax summary of a year: the ASK's cash at its end.
fn tax_summary(rows: &[&str], year: &str) -> Option<Vec<Fact>> {
    static CASH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"Formue aksjesparekonto kontantdel (-?[\d.]+,\d\d)$").expect("a valid pattern")
    });
    let year = year.trim();
    if year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) {
        return Some(Vec::new());
    }
    Some(
        rows.iter()
            .find_map(|row| CASH.captures(row))
            .and_then(|found| amount(&found[1]))
            .map(|amount| Fact::Cash {
                day: format!("{year}-12-31"),
                amount,
            })
            .into_iter()
            .collect(),
    )
}

/// A number as DNB prints it, as an exact fraction: "5.448,1711" with a
/// decimal comma and dots between the thousands, or "5448.1711" and
/// "-0.0018" with a decimal point and none.
pub(super) fn decimal(text: &str) -> Option<(i64, i64)> {
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = if text.contains(',') {
        let (whole, fraction) = text.split_once(',')?;
        (whole.replace('.', ""), fraction)
    } else {
        match text.split_once('.') {
            Some((whole, fraction)) => (whole.to_string(), fraction),
            None => (text.to_string(), ""),
        }
    };
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 9
    {
        return None;
    }
    let denominator = 10_i64.pow(fraction.len() as u32);
    let numerator = whole.parse::<i64>().ok()? * denominator + fraction.parse::<i64>().unwrap_or(0);
    Some((if negative { -numerator } else { numerator }, denominator))
}

/// A number of units, in millionths; `None` for more than six decimals.
pub(super) fn units(text: &str) -> Option<i64> {
    let (numerator, denominator) = decimal(text)?;
    (denominator <= 1_000_000).then(|| numerator * (1_000_000 / denominator))
}

/// An amount with two decimals, in cents.
pub(super) fn amount(text: &str) -> Option<i64> {
    match decimal(text)? {
        (numerator, 100) => Some(numerator),
        _ => None,
    }
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    fn read_sample(name: &str, date: Option<&str>) -> Option<Vec<Fact>> {
        let text = std::fs::read_to_string(format!("testdata/documents/{name}.txt")).unwrap();
        let rows: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        read(&rows, date)
    }

    fn trade(
        kind: Kind,
        fund: &str,
        day: &str,
        units: i64,
        price: (i64, i64),
        amount: i64,
    ) -> Fact {
        Fact::Trade {
            kind,
            fund: fund.into(),
            day: day.into(),
            units,
            price,
            amount,
            account: None,
        }
    }

    /// `trade`, paid from the account of the samples.
    fn paid(trade: Fact) -> Fact {
        match trade {
            Fact::Trade {
                kind,
                fund,
                day,
                units,
                price,
                amount,
                ..
            } => Fact::Trade {
                kind,
                fund,
                day,
                units,
                price,
                amount,
                account: Some("1234.56.78901".into()),
            },
            other => other,
        }
    }

    fn held(fund: &str, day: &str, units: i64) -> Fact {
        Fact::Held {
            fund: fund.into(),
            isin: None,
            day: day.into(),
            units,
        }
    }

    /// The price of `fund` its holdings print, in ten-thousandths.
    fn price(fund: &str, day: &str, price: i64) -> Fact {
        Fact::Price {
            fund: fund.into(),
            isin: None,
            day: day.into(),
            price: (price, 10_000),
        }
    }

    const TEKNOLOGI: &str = "DNB Teknologi A";
    const STOREBRAND: &str = "Storebrand Global Indeks N";

    #[test]
    fn numbers_are_read_with_a_decimal_comma_or_point() {
        assert_eq!(decimal("5.448,1711"), Some((54_481_711, 10_000)));
        assert_eq!(decimal("5448.1711"), Some((54_481_711, 10_000)));
        assert_eq!(decimal("-0.0018"), Some((-18, 10_000)));
        assert_eq!(units("-694.6929"), Some(-694_692_900));
        assert_eq!(units("0,9177"), Some(917_700));
        assert_eq!(amount("-87.677,90"), Some(-87_677_90));
        assert_eq!(amount("5.000,00"), Some(5_000_00));
        assert_eq!(amount("12,3"), None);
        assert_eq!(decimal("1.2,3x"), None);
    }

    #[test]
    fn a_monthly_statement_gives_its_trades_with_the_account_that_paid() {
        assert_eq!(
            read_sample("dnb-fund-statement", None),
            Some(vec![
                paid(trade(
                    Kind::Buy,
                    "DNB Teknologi A",
                    "2025-02-18",
                    1_000_000,
                    (50_000_000, 10_000),
                    5_000_00
                )),
                paid(trade(
                    Kind::Buy,
                    "Storebrand Global Indeks N",
                    "2025-02-19",
                    2_500_000,
                    (20_000_000, 10_000),
                    5_000_00
                )),
                price(TEKNOLOGI, "2025-02-27", 51_000_000),
                price(STOREBRAND, "2025-02-26", 20_100_000),
            ])
        );
    }

    #[test]
    fn a_monthly_statements_units_are_not_read_even_without_trades() {
        let text = std::fs::read_to_string("testdata/documents/dnb-fund-move.txt").unwrap();
        let rows: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.contains("Overf.") && !l.contains("Kontonr."))
            .collect();
        assert_eq!(read(&rows, None), Some(vec![]));
    }

    /// The prices the holdings of March 2025's statement print.
    fn move_prices() -> Vec<Fact> {
        vec![
            price(TEKNOLOGI, "2025-03-30", 48_000_000),
            price(STOREBRAND, "2025-03-27", 19_000_000),
        ]
    }

    #[test]
    fn the_move_to_the_nominee_account_is_no_trade() {
        assert_eq!(read_sample("dnb-fund-move", None), Some(move_prices()));
    }

    #[test]
    fn a_receipt_of_before_march_2025_gives_its_trades_and_the_units_held() {
        assert_eq!(
            read_sample("dnb-fund-receipt-old", None),
            Some(vec![
                trade(
                    Kind::Buy,
                    "DNB Teknologi A",
                    "2025-01-20",
                    1_000_000,
                    (50_000_000, 10_000),
                    5_000_00
                ),
                price(TEKNOLOGI, "2025-01-21", 50_000_000),
                held(TEKNOLOGI, "2025-01-21", 10_000_000),
                price(STOREBRAND, "2025-01-20", 20_000_000),
                held(STOREBRAND, "2025-01-20", 20_000_000),
            ])
        );
    }

    #[test]
    fn a_receipt_of_a_buy_gives_it_and_the_units_held_after() {
        assert_eq!(
            read_sample("dnb-fund-receipt-buy", None),
            Some(vec![
                trade(
                    Kind::Buy,
                    "DNB Teknologi A",
                    "2025-04-23",
                    1_250_000,
                    (40_000_000, 10_000),
                    5_000_00
                ),
                trade(
                    Kind::Buy,
                    "Storebrand Global Indeks N",
                    "2025-04-23",
                    2_500_000,
                    (20_000_000, 10_000),
                    5_000_00
                ),
                price(TEKNOLOGI, "2025-04-23", 40_000_000),
                held(TEKNOLOGI, "2025-04-23", 12_250_000),
                price(STOREBRAND, "2025-04-23", 20_000_000),
                held(STOREBRAND, "2025-04-23", 25_000_000),
            ])
        );
    }

    #[test]
    fn a_receipt_of_a_sale_gives_it() {
        assert_eq!(
            read_sample("dnb-fund-receipt-sale", None),
            Some(vec![
                trade(
                    Kind::Sale,
                    "DNB Teknologi A",
                    "2025-07-03",
                    12_250_000,
                    (60_000_000, 10_000),
                    73_500_00
                ),
                price(STOREBRAND, "2025-07-03", 20_000_000),
                held(STOREBRAND, "2025-07-03", 25_000_000),
            ])
        );
    }

    #[test]
    fn a_redemption_cancelled_on_the_same_receipt_is_none() {
        assert_eq!(
            read_sample("dnb-fund-receipt-cancelled", None),
            Some(vec![
                price(TEKNOLOGI, "2025-06-25", 50_000_000),
                held(TEKNOLOGI, "2025-06-25", 12_250_000),
                price(STOREBRAND, "2025-06-25", 20_000_000),
                held(STOREBRAND, "2025-06-25", 25_000_000),
            ])
        );
    }

    #[test]
    fn a_redemption_for_the_fee_not_cancelled_is_one() {
        let rows = [
            "Fond Transaksjonstype Kursdato Kurs Antall andeler Beløp",
            "DNB Teknologi A Innløsning Av Fondsandeler 24.06.2025 5000.0000 -0.0020 -10,00",
            "Til Plattformhonorar",
            "Dronning Eufemias gate 30",
        ];
        assert_eq!(
            read(&rows, None),
            Some(vec![trade(
                Kind::Fee,
                "DNB Teknologi A",
                "2025-06-24",
                2_000,
                (50_000_000, 10_000),
                10_00
            )])
        );
    }

    #[test]
    fn a_trade_of_a_kind_not_known_or_a_cancellation_of_nothing_is_not_read() {
        let unknown = [
            "Fond Transaksjonstype Kursdato Kurs Antall andeler Beløp",
            "DNB Teknologi A Bytte 24.06.2025 5000.0000 1.0000 5.000,00",
        ];
        assert_eq!(read(&unknown, None), None);
        let cancelled = [
            "Fond Transaksjonstype Kursdato Kurs Antall andeler Beløp",
            "DNB Teknologi A Kansellert Enkeltinnløsning 24.06.2025 5000.0000 1.0000 5.000,00",
        ];
        assert_eq!(read(&cancelled, None), None);
    }

    #[test]
    fn the_half_year_report_gives_the_account_its_cash_and_units() {
        let fund = |fund: &str, isin: &str, units| Fact::Held {
            fund: fund.into(),
            isin: Some(isin.into()),
            day: "2025-06-30".into(),
            units,
        };
        assert_eq!(
            read_sample("dnb-ask-report", Some("2025-09-25")),
            Some(vec![
                Fact::CashAccount {
                    number: "1234567".into()
                },
                Fact::Cash {
                    day: "2025-06-30".into(),
                    amount: 15_000_00
                },
                fund("DNB Teknologi A", "NO0010337678", 12_250_000),
                fund("Eksempel ASA", "NO0000000001", 700_000_000),
                fund("Storebrand Global Indeks N", "NO0010817851", 25_000_000),
            ])
        );
    }

    #[test]
    fn the_year_end_report_is_of_the_last_day_of_its_year() {
        let text = std::fs::read_to_string("testdata/documents/dnb-ask-report.txt").unwrap();
        let text = text
            .replace("Inngangsverdi 30.06.2025", "Inngangsverdi ved årsslutt")
            .replace(
                "Formuesverdi kontantdel Finans > Aksjesparekonto 15.000,00",
                "Formuesverdi kontantdel Finans > Aksjesparekonto 400,00 Mottat Returprovisjon 0,00",
            );
        let rows: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let facts = read(&rows, Some("2025-12-31")).unwrap();
        assert_eq!(
            facts[1],
            Fact::Cash {
                day: "2025-12-31".into(),
                amount: 400_00
            }
        );
        assert_eq!(read(&rows, None), None);
    }

    #[test]
    fn the_dividend_payslip_names_the_account_of_the_ask() {
        assert_eq!(
            read_sample("dnb-dividend-payslip", None).unwrap()[0],
            Fact::CashAccount {
                number: "1234567".into()
            }
        );
    }

    fn shares(kind: Shares, day: &str, units: i64, price: Option<(i64, i64)>, amount: i64) -> Fact {
        Fact::Shares {
            kind,
            name: "EKSEMPEL ASA".into(),
            isin: "NO0000000001".into(),
            day: day.into(),
            units,
            price,
            amount,
        }
    }

    fn shares_held(day: &str, units: i64) -> Fact {
        Fact::Held {
            fund: "EKSEMPEL ASA".into(),
            isin: Some("NO0000000001".into()),
            day: day.into(),
            units,
        }
    }

    #[test]
    fn the_dividend_payslip_gives_the_dividend_too() {
        let facts = read_sample("dnb-dividend-payslip", None).unwrap();
        assert_eq!(
            facts[1],
            Fact::Shares {
                kind: Shares::Dividend,
                name: "Eksempel ASA".into(),
                isin: "NO0000000001".into(),
                day: "2025-05-20".into(),
                units: 700_000_000,
                price: None,
                amount: 1_400_00,
            }
        );
        assert_eq!(facts.len(), 2);
    }

    #[test]
    fn a_payslip_with_tax_withheld_still_names_the_account_but_gives_no_dividend() {
        let text = std::fs::read_to_string("testdata/documents/dnb-dividend-payslip.txt").unwrap();
        let text = text.replace("Skatt 0.00", "Skatt 350.00");
        let rows: Vec<&str> = text.lines().map(str::trim).collect();
        assert_eq!(
            read(&rows, None),
            Some(vec![Fact::CashAccount {
                number: "1234567".into()
            }])
        );
    }

    #[test]
    fn a_notice_of_change_gives_the_lot_moved_in_and_the_shares_held_after() {
        assert_eq!(
            read_sample("dnb-vps-lot", None),
            Some(vec![
                shares(
                    Shares::Lot,
                    "2025-11-25",
                    500_000_000,
                    Some((5_000, 100)),
                    25_000_00
                ),
                shares_held("2025-11-25", 1_200_000_000),
            ])
        );
    }

    #[test]
    fn a_notice_of_change_gives_shares_bought_with_the_charges_in_their_cost() {
        assert_eq!(
            read_sample("dnb-vps-buy", None),
            Some(vec![
                shares(
                    Shares::Buy,
                    "2026-07-06",
                    100_000_000,
                    Some((4_000, 100)),
                    4_079_00
                ),
                shares_held("2026-07-08", 1_300_000_000),
            ])
        );
    }

    #[test]
    fn a_change_of_another_kind_cannot_be_read_in_full() {
        let text = std::fs::read_to_string("testdata/documents/dnb-vps-lot.txt").unwrap();
        let text = text.replace("Overført 25.11.2025", "Solgt 25.11.2025");
        let rows: Vec<&str> = text.lines().map(str::trim).collect();
        assert_eq!(read(&rows, None), None);
    }

    #[test]
    fn a_notice_of_payment_gives_the_dividend() {
        assert_eq!(
            read_sample("dnb-vps-dividend", None),
            Some(vec![shares(
                Shares::Dividend,
                "2025-05-20",
                700_000_000,
                None,
                1_400_00
            )])
        );
    }

    #[test]
    fn the_year_end_statement_gives_the_shares_held_and_their_price() {
        assert_eq!(
            read_sample("dnb-vps-year-end", None),
            Some(vec![
                shares_held("2025-12-31", 1_200_000_000),
                Fact::Price {
                    fund: "EKSEMPEL ASA".into(),
                    isin: Some("NO0000000001".into()),
                    day: "2025-12-31".into(),
                    price: (5_500, 100),
                },
            ])
        );
    }

    #[test]
    fn the_tax_summary_gives_the_cash_at_the_year_end() {
        assert_eq!(
            read_sample("dnb-securities-tax", None),
            Some(vec![Fact::Cash {
                day: "2025-12-31".into(),
                amount: 400_00
            }])
        );
    }

    #[test]
    fn another_document_says_nothing() {
        assert_eq!(read_sample("dnb-letter", None), Some(vec![]));
    }
}
