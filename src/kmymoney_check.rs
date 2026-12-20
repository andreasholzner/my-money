//! The check of the importers against KMyMoney (US-29), run on the notebook:
//! every statement in the owner's folder, read by the app's own recognizer
//! and importers, compared per account with the KMyMoney file. Transactions
//! pair up by booking date and amount; what is on one side only and the
//! month ends where the balances differ are reported. The pairs go to the
//! app, which keeps them to learn from and takes KMyMoney's category over
//! for those of January–March 2025.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use std::path::Path;

use anyhow::{Context, bail};

use my_money_types::ImportProblem;

use crate::archive::has_number;
use crate::convert::{money, money_text};
use crate::import::{Candidate, PrintedTransaction, Reading, StatementRead, set_aside};
use crate::kmymoney::{self, AccountKind};
use crate::kmymoney_pairs::{PATH, Pair, PairSplit, Pairs, Taken};
use crate::mapping::{self, Mapping};
use crate::recognition::{Statement, recognize_statement};

/// KMyMoney was reconciled up to this day: after it, it has nothing to
/// compare with.
pub const RECONCILED_UNTIL: &str = "2025-03-31";

/// The quarter whose categories are taken over from KMyMoney.
const TAKEN_OVER_FROM: &str = "2025-01-01";

/// A statement in the owner's folder, as the app recognized and read it.
#[derive(Debug, Clone)]
pub struct ReadStatement {
    /// Where it is, to name it.
    pub file: String,
    pub statement: Statement,
    pub reading: Reading,
}

/// What the check found.
#[derive(Debug, Default)]
pub struct Check {
    /// By the account's name.
    pub accounts: BTreeMap<String, AccountCheck>,
    /// Statements an importer could not read in full, with why.
    pub not_read: Vec<String>,
    /// Statements of an account KMyMoney does not have.
    pub of_no_account: Vec<String>,
    /// KMyMoney categories the mapping does not map, by their path.
    pub unmapped: Vec<String>,
    /// What goes to the app.
    pub pairs: Pairs,
}

/// An account's differences, by year.
#[derive(Debug, Default, PartialEq)]
pub struct AccountCheck {
    pub years: BTreeMap<String, YearCheck>,
    /// How many transactions paired up.
    pub paired: usize,
}

#[derive(Debug, Default, PartialEq)]
pub struct YearCheck {
    pub only_in_kmymoney: Vec<Line>,
    pub only_on_statements: Vec<Line>,
    pub balances: Vec<BalanceDifference>,
}

/// A transaction on one side only.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub date: String,
    pub amount: i64,
    /// The statement text, or KMyMoney's payee and memo.
    pub text: String,
}

/// A month end where KMyMoney's balance is not the statement's.
#[derive(Debug, Clone, PartialEq)]
pub struct BalanceDifference {
    pub date: String,
    pub kmymoney: i64,
    pub statement: i64,
}

/// Compares `statements` with `file`, whose categories `mapping` maps.
pub fn check(
    file: &kmymoney::File,
    mapping: &Mapping,
    statements: &[ReadStatement],
) -> anyhow::Result<Check> {
    let mut check = Check::default();
    let accounts: Vec<&kmymoney::Account> = file
        .accounts
        .iter()
        .filter(|a| a.kind == AccountKind::Money)
        .collect();
    let mut read_of: HashMap<&str, Vec<(&ReadStatement, &StatementRead)>> = HashMap::new();
    for read in statements {
        let printed = &read.statement;
        let Some(account) = accounts.iter().find(|account| {
            [&account.number, &account.iban]
                .into_iter()
                .flatten()
                .any(|own| has_number(own, &printed.number, &printed.iban))
        }) else {
            check.of_no_account.push(format!(
                "{}: {} {}",
                read.file,
                printed.bank.name(),
                printed.number
            ));
            continue;
        };
        match &read.reading.result {
            Ok(statement) => read_of
                .entry(account.id.as_str())
                .or_default()
                .push((read, statement)),
            Err(problem) => {
                let why = match problem {
                    ImportProblem::Layout => "a layout the importer does not know".to_string(),
                    ImportProblem::Line(line) => format!("the line {line:?}"),
                    ImportProblem::Overlaps(other) => format!("overlaps {other:?}"),
                };
                check.not_read.push(format!("{}: {why}", read.file));
            }
        }
    }
    let mut unmapped = BTreeSet::new();
    for account in accounts {
        let Some(read) = read_of.get(account.id.as_str()) else {
            continue;
        };
        let kept = kept(read);
        let legs = legs_of(file, mapping, account, &mut unmapped)?;
        let (account_check, pairs) = compare(account, &kept, &legs);
        check.pairs.pairs.extend(pairs);
        check.accounts.insert(account.name.clone(), account_check);
    }
    check.unmapped = unmapped.into_iter().collect();
    Ok(check)
}

/// Every statement in `folder` and the folders in it that the app
/// recognizes and has an importer for, as it reads them; and how many PDFs
/// it does not recognize as such, bank documents among them.
pub fn read_folder(folder: &Path) -> anyhow::Result<(Vec<ReadStatement>, usize)> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in
            std::fs::read_dir(&folder).with_context(|| format!("reading {}", folder.display()))?
        {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
            {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut statements = Vec::new();
    let mut others = 0;
    for path in files {
        let pdf = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let recognized = recognize_statement(&pdf).zip(crate::import::read(&pdf));
        match recognized {
            Some((statement, reading)) => statements.push(ReadStatement {
                file: path
                    .strip_prefix(folder)
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                statement,
                reading,
            }),
            None => others += 1,
        }
    }
    Ok((statements, others))
}

/// Sends the pairs to the app at `url` with the API key; what the app did
/// with them once it kept them.
pub fn send(url: &str, api_key: &str, pairs: &Pairs) -> anyhow::Result<Taken> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .post(format!("{}{PATH}", url.trim_end_matches('/')))
        .header("Authorization", format!("Bearer {api_key}"))
        .send_json(pairs)
        .context("sending the pairs to the app failed")?;
    let status = response.status().as_u16();
    let body = response.body_mut().read_to_string().unwrap_or_default();
    match status {
        200 => serde_json::from_str(&body).context("the app's answer"),
        401 => bail!("the app does not take the API key; make one in its settings"),
        _ => bail!("the app refused the pairs ({status}): {body}"),
    }
}

/// The check as the command prints it.
pub fn report(check: &Check) -> String {
    let mut text = String::new();
    for (name, account) in &check.accounts {
        text += &format!("{name}: {} paired\n", account.paired);
        for (year, differences) in &account.years {
            text += &format!("  {year}\n");
            for (side, lines) in [
                ("only in KMyMoney:  ", &differences.only_in_kmymoney),
                ("only on statements:", &differences.only_on_statements),
            ] {
                for line in lines {
                    text += &format!(
                        "    {side} {} {:>12}  {}\n",
                        line.date,
                        money_text(line.amount),
                        line.text
                    );
                }
            }
            for balance in &differences.balances {
                text += &format!(
                    "    balance on {}: KMyMoney {}, statements {}\n",
                    balance.date,
                    money_text(balance.kmymoney),
                    money_text(balance.statement)
                );
            }
        }
    }
    for (heading, lines) in [
        ("Not read in full, so not compared:", &check.not_read),
        ("Of no account in KMyMoney:", &check.of_no_account),
        ("Not in the category mapping, so not sent:", &check.unmapped),
    ] {
        if !lines.is_empty() {
            text += heading;
            text += "\n";
            for line in lines {
                text += &format!("  {line}\n");
            }
        }
    }
    text
}

/// The statements of an account that are not replaced by a later issued
/// one, nor overlap one before them in part (US-27).
fn kept<'a>(
    read: &[(&'a ReadStatement, &'a StatementRead)],
) -> Vec<(&'a ReadStatement, &'a StatementRead)> {
    let candidates: Vec<Candidate> = read
        .iter()
        .enumerate()
        .map(|(id, (read, _))| Candidate {
            id: id as i64,
            start: read.statement.period.start.as_deref(),
            end: &read.statement.period.end,
            issued: &read.statement.issued,
            in_ledger: false,
        })
        .collect();
    let aside = set_aside(&candidates);
    read.iter()
        .enumerate()
        .filter(|(id, _)| !aside.contains_key(&(*id as i64)))
        .map(|(_, read)| *read)
        .collect()
}

/// A KMyMoney transaction as it touches one account.
struct Leg {
    date: String,
    amount: i64,
    payee: Option<String>,
    memo: String,
    /// Its categories; none for a transfer, or where one is not mapped.
    splits: Vec<PairSplit>,
}

impl Leg {
    fn text(&self) -> String {
        [self.payee.as_deref().unwrap_or(""), self.memo.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" — ")
    }
}

/// Every KMyMoney transaction on `account`, by date.
fn legs_of(
    file: &kmymoney::File,
    mapping: &Mapping,
    account: &kmymoney::Account,
    unmapped: &mut BTreeSet<String>,
) -> anyhow::Result<Vec<Leg>> {
    let kinds: HashMap<&str, AccountKind> = file
        .accounts
        .iter()
        .map(|a| (a.id.as_str(), a.kind))
        .collect();
    let mut legs = Vec::new();
    for transaction in &file.transactions {
        let id = &transaction.id;
        let transfer = transaction.splits.iter().any(|split| {
            split.account != account.id
                && matches!(
                    kinds.get(split.account.as_str()),
                    Some(AccountKind::Money | AccountKind::Investment | AccountKind::Stock)
                )
        });
        let mut splits = Vec::new();
        let mut all_mapped = true;
        for split in &transaction.splits {
            if !matches!(
                kinds.get(split.account.as_str()),
                Some(AccountKind::Income | AccountKind::Expense)
            ) {
                continue;
            }
            let path = mapping::kmymoney_path(file, &split.account)?;
            match mapping.category_of(&path) {
                Some(category) => splits.push(PairSplit {
                    category: mapping.name(category),
                    amount: -money(split.value, id)?,
                    currency: transaction.commodity.clone(),
                }),
                None => {
                    all_mapped = false;
                    unmapped.insert(path);
                }
            }
        }
        if transfer || !all_mapped {
            splits.clear();
        }
        let payee = transaction.splits.iter().find_map(|s| s.payee.clone());
        for split in transaction
            .splits
            .iter()
            .filter(|s| s.account == account.id)
        {
            legs.push(Leg {
                date: transaction.date.clone(),
                amount: money(split.shares, id)?,
                payee: payee.clone(),
                memo: [&split.memo, &transaction.memo]
                    .into_iter()
                    .find(|memo| !memo.is_empty())
                    .cloned()
                    .unwrap_or_default(),
                splits: splits.clone(),
            });
        }
    }
    legs.sort_by(|a, b| a.date.cmp(&b.date));
    Ok(legs)
}

/// Pairs the account's transactions on `statements` with its `legs` in
/// KMyMoney, up to the day KMyMoney was reconciled and within the periods
/// the statements cover, and compares the balances at every month end.
fn compare(
    account: &kmymoney::Account,
    statements: &[(&ReadStatement, &StatementRead)],
    legs: &[Leg],
) -> (AccountCheck, Vec<Pair>) {
    let covered = |date: &str| {
        date <= RECONCILED_UNTIL
            && statements.iter().any(|(read, _)| {
                let period = &read.statement.period;
                period.start.as_deref().is_none_or(|start| start <= date)
                    && date <= period.end.as_str()
            })
    };
    // By booking date and amount: KMyMoney's and the statements'.
    type Side<'a> = (Vec<&'a Leg>, Vec<&'a PrintedTransaction>);
    let mut by_day: BTreeMap<(&str, i64), Side> = BTreeMap::new();
    for leg in legs.iter().filter(|leg| covered(&leg.date)) {
        by_day
            .entry((&leg.date, leg.amount))
            .or_default()
            .0
            .push(leg);
    }
    for (_, statement) in statements {
        for printed in &statement.transactions {
            if printed.booking_date.as_str() <= RECONCILED_UNTIL {
                by_day
                    .entry((&printed.booking_date, printed.amount))
                    .or_default()
                    .1
                    .push(printed);
            }
        }
    }
    let mut check = AccountCheck::default();
    let mut pairs = Vec::new();
    for ((date, amount), (kmymoney, printed)) in by_day {
        let year = check.years.entry(date[..4].to_string()).or_default();
        for (leg, printed) in kmymoney.iter().zip(&printed) {
            pairs.push(Pair {
                account: account.name.clone(),
                date: date.to_string(),
                amount,
                statement_text: printed.statement_text.clone(),
                payee: leg.payee.clone(),
                splits: leg.splits.clone(),
                take_over: date >= TAKEN_OVER_FROM,
            });
        }
        check.paired += kmymoney.len().min(printed.len());
        for leg in kmymoney.iter().skip(printed.len()) {
            year.only_in_kmymoney.push(Line {
                date: date.to_string(),
                amount,
                text: leg.text(),
            });
        }
        for printed in printed.iter().skip(kmymoney.len()) {
            year.only_on_statements.push(Line {
                date: date.to_string(),
                amount,
                // On one line of the report.
                text: printed
                    .statement_text
                    .lines()
                    .collect::<Vec<_>>()
                    .join(" / "),
            });
        }
    }
    for (read, statement) in statements {
        let period = &read.statement.period;
        let from = period.start.as_deref().unwrap_or(&period.end);
        for date in month_ends(from, &period.end) {
            if date.as_str() > RECONCILED_UNTIL {
                break;
            }
            let on_statement = statement.opening.amount
                + statement
                    .transactions
                    .iter()
                    .filter(|t| t.booking_date <= date)
                    .map(|t| t.amount)
                    .sum::<i64>();
            let in_kmymoney: i64 = legs
                .iter()
                .filter(|leg| leg.date <= date)
                .map(|leg| leg.amount)
                .sum();
            if on_statement != in_kmymoney {
                check
                    .years
                    .entry(date[..4].to_string())
                    .or_default()
                    .balances
                    .push(BalanceDifference {
                        date,
                        kmymoney: in_kmymoney,
                        statement: on_statement,
                    });
            }
        }
    }
    for year in check.years.values_mut() {
        year.balances.sort_by(|a, b| a.date.cmp(&b.date));
    }
    check.years.retain(|_, year| *year != YearCheck::default());
    (check, pairs)
}

/// The last days of the months from `from`'s to `to`'s (`YYYY-MM-DD`)
/// that lie between the two, both included.
fn month_ends(from: &str, to: &str) -> Vec<String> {
    let year_month = |date: &str| -> Option<(i32, u32)> {
        Some((date.get(..4)?.parse().ok()?, date.get(5..7)?.parse().ok()?))
    };
    let (Some((mut year, mut month)), Some(last)) = (year_month(from), year_month(to)) else {
        return Vec::new();
    };
    let mut ends = Vec::new();
    while (year, month) <= last {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        let end = format!("{year:04}-{month:02}-{days:02}");
        if from <= end.as_str() && end.as_str() <= to {
            ends.push(end);
        }
        (year, month) = if month == 12 {
            (year + 1, 1)
        } else {
            (year, month + 1)
        };
    }
    ends
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;
    use crate::recognition::Bank;
    use my_money_types::{Facts, Money, Period};

    /// A KMyMoney file with a DNB current account, a savings account, the
    /// categories `Lebensmittel` and `Gehalt`, and `transactions`, each
    /// written as KMyMoney writes them.
    fn kmymoney(transactions: &str) -> kmymoney::File {
        let xml = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE KMYMONEY-FILE>
<KMYMONEY-FILE>
 <INSTITUTIONS><INSTITUTION id="I1" name="DNB"/></INSTITUTIONS>
 <PAYEES><PAYEE id="P1" name="Rema 1000"/><PAYEE id="P2" name="Arbeid AS"/></PAYEES>
 <ACCOUNTS>
  <ACCOUNT id="AStd::Asset" parentaccount="" institution="" type="9" name="Eiendel" currency="NOK"/>
  <ACCOUNT id="AStd::Expense" parentaccount="" institution="" type="13" name="Utgift" currency="NOK"/>
  <ACCOUNT id="AStd::Income" parentaccount="" institution="" type="12" name="Inntekt" currency="NOK"/>
  <ACCOUNT id="AStd::Equity" parentaccount="" institution="" type="16" name="Egenkapital" currency="NOK"/>
  <ACCOUNT id="A1" parentaccount="AStd::Asset" institution="I1" number="1234.56.78903" type="1" name="DNB brukskonto" currency="NOK"/>
  <ACCOUNT id="A2" parentaccount="AStd::Asset" institution="I1" number="1234.56.11111" type="2" name="DNB sparekonto" currency="NOK"/>
  <ACCOUNT id="A9" parentaccount="AStd::Equity" institution="" type="16" name="Anfangsbestand" currency="NOK"/>
  <ACCOUNT id="C1" parentaccount="AStd::Expense" institution="" type="13" name="Lebensmittel" currency="NOK"/>
  <ACCOUNT id="C2" parentaccount="AStd::Income" institution="" type="12" name="Gehalt" currency="NOK"/>
  <ACCOUNT id="C3" parentaccount="AStd::Expense" institution="" type="13" name="Neu" currency="NOK"/>
 </ACCOUNTS>
 <TRANSACTIONS>
  <TRANSACTION id="T0" postdate="2004-12-31" memo="" commodity="NOK"><SPLITS>
   <SPLIT payee="" action="" value="1000/1" shares="1000/1" memo="" account="A1"/>
   <SPLIT payee="" action="" value="-1000/1" shares="-1000/1" memo="" account="A9"/>
  </SPLITS></TRANSACTION>
  <TRANSACTION id="T00" postdate="2004-12-31" memo="" commodity="NOK"><SPLITS>
   <SPLIT payee="P1" action="" value="-1/1" shares="-1/1" memo="" account="A1"/>
   <SPLIT payee="P1" action="" value="1/1" shares="1/1" memo="" account="C1"/>
  </SPLITS></TRANSACTION>
  <TRANSACTION id="T01" postdate="2004-12-31" memo="" commodity="NOK"><SPLITS>
   <SPLIT payee="P2" action="" value="1/1" shares="1/1" memo="" account="A1"/>
   <SPLIT payee="P2" action="" value="-1/1" shares="-1/1" memo="" account="C2"/>
  </SPLITS></TRANSACTION>
  {transactions}
 </TRANSACTIONS>
</KMYMONEY-FILE>"#
        );
        kmymoney::File::parse(xml.as_bytes()).unwrap()
    }

    /// A payment of `amount` (in whole NOK, negative for money out) on
    /// `date` to `payee` in `category`, on the current account.
    fn payment(id: &str, date: &str, amount: i64, payee: &str, category: &str) -> String {
        format!(
            r#"<TRANSACTION id="{id}" postdate="{date}" memo="" commodity="NOK"><SPLITS>
   <SPLIT payee="{payee}" action="" value="{amount}/1" shares="{amount}/1" memo="Notiz" account="A1"/>
   <SPLIT payee="{payee}" action="" value="{minus}/1" shares="{minus}/1" memo="" account="{category}"/>
  </SPLITS></TRANSACTION>"#,
            minus = -amount
        )
    }

    fn mapping_of(file: &kmymoney::File) -> Mapping {
        Mapping::parse(&mapping::draft(file).unwrap()).unwrap()
    }

    fn nok(amount: i64) -> Money {
        Money {
            currency: "NOK".into(),
            amount,
        }
    }

    /// A statement of the current account over `start`..=`end`, read in
    /// full: `opening` and `(booking date, amount in øre, text)`.
    fn statement(
        start: &str,
        end: &str,
        opening: i64,
        transactions: &[(&str, i64, &str)],
    ) -> ReadStatement {
        let closing = opening + transactions.iter().map(|t| t.1).sum::<i64>();
        ReadStatement {
            file: format!("{end}.pdf"),
            statement: Statement {
                bank: Bank::Dnb,
                number: "1234.56.78903".into(),
                iban: "NO1212345678903".into(),
                period: Period {
                    start: Some(start.into()),
                    end: end.into(),
                },
                opening: Some(nok(opening)),
                issued: end.into(),
            },
            reading: Reading {
                importer: "dnb-2",
                result: Ok(StatementRead {
                    number: None,
                    opening: nok(opening),
                    closing: nok(closing),
                    transactions: transactions
                        .iter()
                        .map(|(date, amount, text)| PrintedTransaction {
                            booking_date: date.to_string(),
                            amount: *amount,
                            statement_text: text.to_string(),
                            facts: Facts::default(),
                        })
                        .collect(),
                }),
            },
        }
    }

    fn line(date: &str, amount: i64, text: &str) -> Line {
        Line {
            date: date.into(),
            amount,
            text: text.into(),
        }
    }

    #[test]
    fn transactions_pair_by_booking_date_and_amount_and_the_rest_is_listed_by_account_and_year() {
        let file = kmymoney(
            &[
                payment("T1", "2025-01-03", -43, "P1", "C1"),
                payment("T2", "2025-01-05", -100, "P1", "C1"),
            ]
            .concat(),
        );
        let statements = [statement(
            "2025-01-01",
            "2025-01-31",
            1000_00,
            &[
                ("2025-01-03", -43_00, "Visa Rema"),
                ("2025-01-06", -100_00, "Visa Rema Storgata"),
            ],
        )];

        let check = check(&file, &mapping_of(&file), &statements).unwrap();

        let account = &check.accounts["DNB brukskonto"];
        assert_eq!(account.paired, 1);
        let year = &account.years["2025"];
        assert_eq!(
            year.only_in_kmymoney,
            [line("2025-01-05", -100_00, "Rema 1000 — Notiz")]
        );
        assert_eq!(
            year.only_on_statements,
            [line("2025-01-06", -100_00, "Visa Rema Storgata")]
        );
    }

    #[test]
    fn the_month_ends_where_the_balances_differ_are_listed() {
        // KMyMoney starts January at 1 000 NOK; the statements at 1 010.
        let file = kmymoney(
            &[
                payment("T1", "2025-01-03", -43, "P1", "C1"),
                payment("T2", "2025-02-10", -100, "P1", "C1"),
            ]
            .concat(),
        );
        let statements = [
            statement(
                "2025-01-01",
                "2025-01-31",
                1010_00,
                &[("2025-01-03", -43_00, "Visa Rema")],
            ),
            statement(
                "2025-02-01",
                "2025-03-15",
                967_00,
                &[("2025-02-10", -100_00, "Visa Rema")],
            ),
        ];

        let check = check(&file, &mapping_of(&file), &statements).unwrap();

        let differences = |year: &str| {
            check.accounts["DNB brukskonto"].years[year]
                .balances
                .clone()
        };
        assert_eq!(
            differences("2025"),
            [
                BalanceDifference {
                    date: "2025-01-31".into(),
                    kmymoney: 957_00,
                    statement: 967_00,
                },
                BalanceDifference {
                    date: "2025-02-28".into(),
                    kmymoney: 857_00,
                    statement: 867_00,
                },
            ]
        );
    }

    #[test]
    fn only_the_days_the_statements_cover_are_compared_and_none_after_kmymoney_was_reconciled() {
        let file = kmymoney(
            &[
                // Before the first statement in the folder, and in a gap.
                payment("T1", "2024-12-20", -10, "P1", "C1"),
                payment("T2", "2025-02-10", -20, "P1", "C1"),
                payment("T3", "2025-01-03", -43, "P1", "C1"),
            ]
            .concat(),
        );
        let statements = [
            statement(
                "2025-01-01",
                "2025-01-31",
                990_00,
                &[("2025-01-03", -43_00, "Visa Rema")],
            ),
            statement(
                "2025-03-01",
                "2025-04-30",
                927_00,
                &[("2025-04-02", -5_00, "Visa Rema")],
            ),
        ];

        let check = check(&file, &mapping_of(&file), &statements).unwrap();

        let account = &check.accounts["DNB brukskonto"];
        assert_eq!(account.paired, 1);
        assert_eq!(account.years, BTreeMap::new());
    }

    #[test]
    fn a_statement_replaced_by_a_later_issued_one_is_left_out() {
        let file = kmymoney(&payment("T1", "2025-01-03", -43, "P1", "C1"));
        let mut replaced = statement(
            "2025-01-01",
            "2025-01-31",
            1000_00,
            &[("2025-01-03", -44_00, "Visa Rema")],
        );
        replaced.statement.issued = "2025-01-31".into();
        let mut correction = statement(
            "2025-01-01",
            "2025-01-31",
            1000_00,
            &[("2025-01-03", -43_00, "Visa Rema")],
        );
        correction.statement.issued = "2025-02-15".into();

        let check = check(&file, &mapping_of(&file), &[correction, replaced]).unwrap();

        let account = &check.accounts["DNB brukskonto"];
        assert_eq!((account.paired, &account.years), (1, &BTreeMap::new()));
    }

    #[test]
    fn every_pair_goes_to_the_app_with_kmymoneys_payee_and_categories_taken_over_from_2025() {
        let transfer = r#"<TRANSACTION id="T3" postdate="2025-01-20" memo="" commodity="NOK"><SPLITS>
   <SPLIT payee="" action="" value="-500/1" shares="-500/1" memo="" account="A1"/>
   <SPLIT payee="" action="" value="500/1" shares="500/1" memo="" account="A2"/>
  </SPLITS></TRANSACTION>"#;
        let file = kmymoney(
            &[
                payment("T1", "2024-12-03", -43, "P1", "C1"),
                payment("T2", "2025-01-25", 2000, "P2", "C2"),
                transfer.to_string(),
            ]
            .concat(),
        );
        let statements = [statement(
            "2024-12-01",
            "2025-01-31",
            1043_00,
            &[
                ("2024-12-03", -43_00, "Visa Rema"),
                ("2025-01-20", -500_00, "Overføring Mellom Egne Konti"),
                ("2025-01-25", 2000_00, "Lønn Arbeid AS"),
            ],
        )];

        let check = check(&file, &mapping_of(&file), &statements).unwrap();

        let pair = |date: &str,
                    amount: i64,
                    text: &str,
                    payee: Option<&str>,
                    splits: &[(&str, i64)],
                    take_over| Pair {
            account: "DNB brukskonto".into(),
            date: date.into(),
            amount,
            statement_text: text.into(),
            payee: payee.map(String::from),
            splits: splits
                .iter()
                .map(|(category, amount)| PairSplit {
                    category: category.to_string(),
                    amount: *amount,
                    currency: "NOK".into(),
                })
                .collect(),
            take_over,
        };
        assert_eq!(
            check.pairs.pairs,
            [
                pair(
                    "2024-12-03",
                    -43_00,
                    "Visa Rema",
                    Some("Rema 1000"),
                    &[("Lebensmittel", -43_00)],
                    false
                ),
                pair(
                    "2025-01-20",
                    -500_00,
                    "Overføring Mellom Egne Konti",
                    None,
                    &[],
                    true
                ),
                pair(
                    "2025-01-25",
                    2000_00,
                    "Lønn Arbeid AS",
                    Some("Arbeid AS"),
                    &[("Gehalt", 2000_00)],
                    true
                ),
            ]
        );
    }

    #[test]
    fn the_report_names_by_account_and_year_what_differs_and_the_statements_it_could_not_compare() {
        let file = kmymoney(&payment("T1", "2025-01-05", -100, "P1", "C1"));
        let mut not_read = statement("2025-02-01", "2025-02-28", 0, &[]);
        not_read.file = "dnb/2025-02.pdf".into();
        not_read.reading.result = Err(ImportProblem::Line("Visa 12,00 ??".into()));
        let mut of_no_account = statement("2025-01-01", "2025-01-31", 0, &[]);
        of_no_account.file = "dnb/other.pdf".into();
        of_no_account.statement.number = "9999.99.99999".into();
        of_no_account.statement.iban = "NO9399999999999".into();
        let statements = [
            statement(
                "2025-01-01",
                "2025-01-31",
                1000_00,
                &[("2025-01-06", -1234_50, "Visa\nRema Storgata")],
            ),
            not_read,
            of_no_account,
        ];

        let report = report(&check(&file, &mapping_of(&file), &statements).unwrap());

        assert_eq!(
            report,
            "\
DNB brukskonto: 0 paired
  2025
    only in KMyMoney:   2025-01-05      -100.00  Rema 1000 — Notiz
    only on statements: 2025-01-06     -1234.50  Visa / Rema Storgata
    balance on 2025-01-31: KMyMoney 900.00, statements -234.50
Not read in full, so not compared:
  dnb/2025-02.pdf: the line \"Visa 12,00 ??\"
Of no account in KMyMoney:
  dnb/other.pdf: DNB 9999.99.99999
"
        );
    }
}
