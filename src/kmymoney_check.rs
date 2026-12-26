//! The check of the importers against KMyMoney (US-29), run on the notebook:
//! every statement in the owner's folder, read by the app's own recognizer
//! and importers, and by the readers of the statements the app only files
//! (US-63), compared per account with the KMyMoney file. One that does not
//! add up is not compared. Transactions
//! pair up by booking date and amount, then where KMyMoney dates them a few
//! days otherwise or splits one in several; what is on one side only and
//! the month ends where the balances differ are reported. The pairs go to the
//! app, which keeps them to learn from and takes KMyMoney's category over
//! for those of January–March 2025.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use std::path::PathBuf;

use anyhow::{Context, bail};

use my_money_types::ImportProblem;

use crate::account_number::belongs;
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
    /// How many statement lines paired up.
    pub paired: usize,
    /// Of them, how many with a KMyMoney transaction of another day.
    pub apart: usize,
    /// Of them, how many with several KMyMoney transactions of one day.
    pub combined: usize,
    /// KMyMoney transactions of one day that cancel each other out, left
    /// aside.
    pub cancelling: usize,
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
            belongs(
                &account.number,
                &account.iban,
                &printed.number,
                &printed.iban,
            )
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
            // One that does not add up is misread: compared, it would
            // show differences of the reader's, not of KMyMoney's (US-63).
            // The app's importers are checked so by the app (US-31).
            Ok(statement)
                if statement.difference() != 0 && !crate::import::imports(read.reading.importer) =>
            {
                check.not_read.push(format!(
                "{}: its opening balance {} and its transactions do not give its closing balance {}, {} apart",
                read.file,
                money_text(statement.opening.amount),
                money_text(statement.closing.amount),
                money_text(statement.difference())
                ))
            }
            Ok(statement) => read_of
                .entry(account.id.as_str())
                .or_default()
                .push((read, statement)),
            Err(problem) => {
                let why = match problem {
                    ImportProblem::Layout => "a layout no reader knows".to_string(),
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
        let started = started(read);
        let read: Vec<(&ReadStatement, &StatementRead)> = started
            .iter()
            .zip(read.iter())
            .map(|(started, (_, statement))| (started, *statement))
            .collect();
        let kept = kept(&read);
        let legs = legs_of(file, mapping, account, &mut unmapped)?;
        let (account_check, pairs) = compare(account, &kept, &legs);
        // Only the banks the app imports go to the app to learn from: the
        // others are only compared (US-63).
        if kept
            .iter()
            .any(|(read, _)| crate::import::imports(read.reading.importer))
        {
            check.pairs.pairs.extend(pairs);
        }
        check.accounts.insert(account.name.clone(), account_check);
    }
    check.unmapped = unmapped.into_iter().collect();
    Ok(check)
}

/// Every statement among `pdfs` that the app recognizes, as its importer or
/// reader reads it (US-63); one there is none for counts as one of a layout
/// no reader knows. And how many PDFs it does not recognize as statements,
/// bank documents among them.
pub fn read(pdfs: &[PathBuf]) -> anyhow::Result<(Vec<ReadStatement>, usize)> {
    let mut statements = Vec::new();
    let mut others = 0;
    for path in pdfs {
        let pdf = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let Some(statement) = recognize_statement(&pdf) else {
            others += 1;
            continue;
        };
        let reading = crate::import::read_any(&pdf, statement.bank).unwrap_or(Reading {
            importer: "none",
            result: Err(ImportProblem::Layout),
        });
        statements.push(ReadStatement {
            file: path.display().to_string(),
            statement,
            reading,
        });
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
        text += &format!("{name}: {} paired", account.paired);
        if account.apart > 0 {
            text += &format!(", {} of them days apart", account.apart);
        }
        if account.combined > 0 {
            text += &format!(", {} with several in KMyMoney", account.combined);
        }
        if account.cancelling > 0 {
            text += &format!(
                "; {} in KMyMoney that cancel out left aside",
                account.cancelling
            );
        }
        text += "\n";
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

/// The account's statements, each with a start: one that prints none, as
/// Postbank's do, starts the day after the statement before it ends, or for
/// the first on the day of its first transaction. Without, it would cover
/// all the time before it and overlap every other (US-63).
fn started(read: &[(&ReadStatement, &StatementRead)]) -> Vec<ReadStatement> {
    let mut ends: Vec<&str> = read
        .iter()
        .map(|(read, _)| read.statement.period.end.as_str())
        .collect();
    ends.sort();
    read.iter()
        .map(|(read, statement)| {
            let mut read = (*read).clone();
            let period = &mut read.statement.period;
            if period.start.is_none() {
                let before = ends.iter().rev().find(|end| **end < period.end.as_str());
                period.start = match before {
                    Some(end) => day_after(end),
                    None => statement
                        .transactions
                        .iter()
                        .map(|t| t.booking_date.clone())
                        .min()
                        .or_else(|| Some(period.end.clone())),
                };
            }
            read
        })
        .collect()
}

/// The day after `date` (`YYYY-MM-DD`).
fn day_after(date: &str) -> Option<String> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    time::Date::parse(date, format)
        .ok()?
        .next_day()?
        .format(format)
        .ok()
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
    let printed: Vec<&PrintedTransaction> = statements
        .iter()
        .flat_map(|(_, statement)| &statement.transactions)
        .filter(|printed| printed.booking_date.as_str() <= RECONCILED_UNTIL)
        .collect();
    let mut check = AccountCheck::default();
    // The KMyMoney transactions each statement line pairs with, and the
    // statement line each of them pairs with.
    let mut legs_of: Vec<Vec<usize>> = vec![Vec::new(); printed.len()];
    let mut line_of: Vec<Option<usize>> = vec![None; legs.len()];

    // By booking date and amount, in the order of each side.
    let mut same_day: HashMap<(&str, i64), Vec<usize>> = HashMap::new();
    for (j, leg) in legs.iter().enumerate().rev() {
        if covered(&leg.date) {
            same_day.entry((&leg.date, leg.amount)).or_default().push(j);
        }
    }
    for (i, printed) in printed.iter().enumerate() {
        if let Some(j) = same_day
            .get_mut(&(printed.booking_date.as_str(), printed.amount))
            .and_then(Vec::pop)
        {
            legs_of[i].push(j);
            line_of[j] = Some(i);
        }
    }

    // What KMyMoney dates otherwise: the same amount, the nearest first.
    let days: Vec<Option<i64>> = printed
        .iter()
        .map(|p| day_number(&p.booking_date))
        .collect();
    let leg_days: Vec<Option<i64>> = legs.iter().map(|leg| day_number(&leg.date)).collect();
    let apart =
        |i: usize, j: usize| Some((leg_days[j]? - days[i]?).abs()).filter(|d| *d <= DAYS_APART);
    let mut nearest = Vec::new();
    for i in (0..printed.len()).filter(|i| legs_of[*i].is_empty()) {
        for j in (0..legs.len()).filter(|j| line_of[*j].is_none()) {
            if legs[j].amount == printed[i].amount
                && let Some(days) = apart(i, j)
            {
                nearest.push((days, &printed[i].booking_date, &legs[j].date, i, j));
            }
        }
    }
    nearest.sort();
    for (days, _, _, i, j) in nearest {
        if legs_of[i].is_empty() && line_of[j].is_none() {
            legs_of[i].push(j);
            line_of[j] = Some(i);
            if days > 0 {
                check.apart += 1;
            }
        }
    }

    // One statement line against KMyMoney transactions of one day that add
    // up to it, the nearest day first.
    for i in 0..printed.len() {
        if !legs_of[i].is_empty() {
            continue;
        }
        let mut by_day: BTreeMap<(i64, &str), Vec<usize>> = BTreeMap::new();
        for j in (0..legs.len()).filter(|j| line_of[*j].is_none()) {
            if let Some(days) = apart(i, j) {
                by_day.entry((days, &legs[j].date)).or_default().push(j);
            }
        }
        let adding_up = by_day.values().find_map(|day| {
            let sum = |group: &[usize]| group.iter().map(|j| legs[*j].amount).sum::<i64>();
            let n = day.len();
            let twos = (0..n).flat_map(|a| (a + 1..n).map(move |b| vec![day[a], day[b]]));
            let threes = (0..n).flat_map(|a| {
                (a + 1..n).flat_map(move |b| (b + 1..n).map(move |c| vec![day[a], day[b], day[c]]))
            });
            twos.chain(threes)
                .find(|group| sum(group) == printed[i].amount)
        });
        if let Some(group) = adding_up {
            for j in &group {
                line_of[*j] = Some(i);
            }
            legs_of[i] = group;
            check.combined += 1;
        }
    }

    // KMyMoney transactions of one day that cancel each other out.
    let mut aside = vec![false; legs.len()];
    for j in 0..legs.len() {
        if line_of[j].is_some() || aside[j] || !covered(&legs[j].date) {
            continue;
        }
        if let Some(k) = (j + 1..legs.len()).find(|k| {
            line_of[*k].is_none()
                && !aside[*k]
                && legs[*k].date == legs[j].date
                && legs[*k].amount == -legs[j].amount
        }) {
            aside[j] = true;
            aside[k] = true;
            check.cancelling += 2;
        }
    }

    let mut pairs = Vec::new();
    for (printed, paired) in printed.iter().zip(&legs_of) {
        if paired.is_empty() {
            let year = check
                .years
                .entry(printed.booking_date[..4].to_string())
                .or_default();
            year.only_on_statements.push(Line {
                date: printed.booking_date.clone(),
                amount: printed.amount,
                // On one line of the report.
                text: printed
                    .statement_text
                    .lines()
                    .collect::<Vec<_>>()
                    .join(" / "),
            });
            continue;
        }
        let paired: Vec<&Leg> = paired.iter().map(|j| &legs[*j]).collect();
        pairs.push(Pair {
            account: account.name.clone(),
            // An account's statements are all of one bank; a line paired
            // is on one of them.
            bank: statements[0].0.statement.bank.name().to_string(),
            date: printed.booking_date.clone(),
            amount: printed.amount,
            statement_text: printed.statement_text.clone(),
            payee: paired.iter().find_map(|leg| leg.payee.clone()),
            // None where one of them is a transfer or not mapped.
            splits: if paired.iter().any(|leg| leg.splits.is_empty()) {
                Vec::new()
            } else {
                paired.iter().flat_map(|leg| leg.splits.clone()).collect()
            },
            take_over: printed.booking_date.as_str() >= TAKEN_OVER_FROM,
        });
        check.paired += 1;
    }
    pairs.sort_by(|a, b| (&a.date, a.amount).cmp(&(&b.date, b.amount)));
    for (j, leg) in legs.iter().enumerate() {
        if line_of[j].is_none() && !aside[j] && covered(&leg.date) {
            let year = check.years.entry(leg.date[..4].to_string()).or_default();
            year.only_in_kmymoney.push(Line {
                date: leg.date.clone(),
                amount: leg.amount,
                text: leg.text(),
            });
        }
    }
    for year in check.years.values_mut() {
        for lines in [&mut year.only_in_kmymoney, &mut year.only_on_statements] {
            lines.sort_by(|a, b| (&a.date, a.amount).cmp(&(&b.date, b.amount)));
        }
    }

    // A KMyMoney transaction paired with a statement line counts on its day.
    let day_of = |j: usize| match line_of[j] {
        Some(i) => printed[i].booking_date.as_str(),
        None => legs[j].date.as_str(),
    };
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
            let in_kmymoney: i64 = (0..legs.len())
                .filter(|j| day_of(*j) <= date.as_str())
                .map(|j| legs[j].amount)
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

/// How many days apart a KMyMoney transaction and the statement line it
/// pairs with may be, where KMyMoney dates it otherwise than the bank books
/// it: a transfer by the other account's day, a card settlement by the card
/// statement's, a fund purchase by its trade date.
const DAYS_APART: i64 = 7;

/// `date` (`YYYY-MM-DD`) as a number of days.
fn day_number(date: &str) -> Option<i64> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    Some(time::Date::parse(date, format).ok()?.to_julian_day().into())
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
                account_name: None,
                depot: None,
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
                    holdings: Vec::new(),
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
                ("2025-01-16", -100_00, "Visa Rema Storgata"),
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
            [line("2025-01-16", -100_00, "Visa Rema Storgata")]
        );
    }

    #[test]
    fn what_kmymoney_dates_otherwise_pairs_up_to_7_days_apart_the_nearest_first() {
        let file = kmymoney(
            &[
                payment("T1", "2025-01-10", -100, "P1", "C1"),
                payment("T2", "2025-01-13", -100, "P1", "C1"),
                // Counts on the statement's day in the balance of January.
                payment("T3", "2025-01-30", -50, "P1", "C1"),
                payment("T4", "2025-01-03", -20, "P1", "C1"),
            ]
            .concat(),
        );
        let statements = [statement(
            "2025-01-01",
            "2025-02-28",
            1000_00,
            &[
                ("2025-01-14", -100_00, "Visa Rema 1"),
                ("2025-01-09", -100_00, "Visa Rema 2"),
                ("2025-02-03", -50_00, "Visa Rema 3"),
                ("2025-01-11", -20_00, "Visa Rema 4"),
            ],
        )];

        let check = check(&file, &mapping_of(&file), &statements).unwrap();

        let account = &check.accounts["DNB brukskonto"];
        assert_eq!((account.paired, account.apart), (3, 3));
        let year = &account.years["2025"];
        assert_eq!(
            year.only_in_kmymoney,
            [line("2025-01-03", -20_00, "Rema 1000 — Notiz")]
        );
        assert_eq!(
            year.only_on_statements,
            [line("2025-01-11", -20_00, "Visa Rema 4")]
        );
        assert_eq!(year.balances, []);
        let paired: Vec<(&str, &str)> = check
            .pairs
            .pairs
            .iter()
            .map(|p| (p.date.as_str(), p.statement_text.as_str()))
            .collect();
        assert_eq!(
            paired,
            [
                ("2025-01-09", "Visa Rema 2"),
                ("2025-01-14", "Visa Rema 1"),
                ("2025-02-03", "Visa Rema 3"),
            ]
        );
    }

    #[test]
    fn one_statement_line_pairs_with_kmymoney_transactions_of_one_day_that_add_up_to_it() {
        // KMyMoney splits the quarter's interest into debit and credit
        // interest, dated the day after the bank's settlement.
        let file = kmymoney(
            &[
                payment("T1", "2025-01-01", -15, "P1", "C1"),
                payment("T2", "2025-01-01", 1, "P2", "C2"),
                payment("T3", "2025-01-01", -7, "P1", "C1"),
            ]
            .concat(),
        );
        let statements = [statement(
            "2024-12-01",
            "2025-01-31",
            1000_00,
            &[("2024-12-31", -14_00, "Abrechnung 31.12.2024")],
        )];

        let check = check(&file, &mapping_of(&file), &statements).unwrap();

        let account = &check.accounts["DNB brukskonto"];
        assert_eq!((account.paired, account.combined), (1, 1));
        let year = &account.years["2025"];
        assert_eq!(
            year.only_in_kmymoney,
            [line("2025-01-01", -7_00, "Rema 1000 — Notiz")]
        );
        assert!(!account.years.contains_key("2024"));
        assert_eq!(
            check.pairs.pairs,
            [Pair {
                account: "DNB brukskonto".into(),
                bank: "DNB".into(),
                date: "2024-12-31".into(),
                amount: -14_00,
                statement_text: "Abrechnung 31.12.2024".into(),
                payee: Some("Rema 1000".into()),
                splits: vec![
                    PairSplit {
                        category: "Lebensmittel".into(),
                        amount: -15_00,
                        currency: "NOK".into(),
                    },
                    PairSplit {
                        category: "Gehalt".into(),
                        amount: 1_00,
                        currency: "NOK".into(),
                    },
                ],
                take_over: false,
            }]
        );
    }

    #[test]
    fn kmymoney_transactions_of_one_day_that_cancel_each_other_out_are_left_aside() {
        let file = kmymoney(
            &[
                payment("T1", "2025-01-10", 150, "P2", "C2"),
                payment("T2", "2025-01-10", -150, "P1", "C1"),
                payment("T3", "2025-01-12", -150, "P1", "C1"),
            ]
            .concat(),
        );
        let statements = [statement("2025-01-01", "2025-01-31", 1000_00, &[])];

        let check = check(&file, &mapping_of(&file), &statements).unwrap();

        let account = &check.accounts["DNB brukskonto"];
        assert_eq!(account.cancelling, 2);
        assert_eq!(
            account.years["2025"].only_in_kmymoney,
            [line("2025-01-12", -150_00, "Rema 1000 — Notiz")]
        );
    }

    #[test]
    fn the_report_counts_the_pairs_kmymoney_dates_otherwise_and_what_it_left_aside() {
        let file = kmymoney(
            &[
                payment("T1", "2025-01-03", -43, "P1", "C1"),
                payment("T2", "2025-01-10", -100, "P1", "C1"),
                payment("T3", "2025-01-20", -15, "P1", "C1"),
                payment("T4", "2025-01-20", 1, "P2", "C2"),
                payment("T5", "2025-01-25", 9, "P2", "C2"),
                payment("T6", "2025-01-25", -9, "P1", "C1"),
            ]
            .concat(),
        );
        let statements = [statement(
            "2025-01-01",
            "2025-01-31",
            1000_00,
            &[
                ("2025-01-03", -43_00, "Visa Rema"),
                ("2025-01-11", -100_00, "Visa Rema"),
                ("2025-01-21", -14_00, "Abrechnung"),
            ],
        )];

        let report = report(&check(&file, &mapping_of(&file), &statements).unwrap());

        assert_eq!(
            report,
            "DNB brukskonto: 3 paired, 1 of them days apart, 1 with several in KMyMoney; \
             2 in KMyMoney that cancel out left aside\n"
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
            bank: "DNB".into(),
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

    #[test]
    fn a_statement_that_does_not_add_up_is_named_and_not_compared() {
        let file = kmymoney(&payment("T1", "2025-01-05", -100, "P1", "C1"));
        let mut misread = statement(
            "2025-01-01",
            "2025-01-31",
            1000_00,
            &[("2025-01-05", -100_00, "Visa")],
        );
        // As one of the readers of the statements the app only files reads
        // it; the app checks its own imports itself.
        misread.reading.importer = "hvb-1";
        if let Ok(read) = &mut misread.reading.result {
            read.closing.amount += 50;
        }
        misread.file = "dnb/2025-01.pdf".into();

        let check = check(&file, &mapping_of(&file), &[misread]).unwrap();

        assert_eq!(
            check.not_read,
            [
                "dnb/2025-01.pdf: its opening balance 1000.00 and its transactions do not give \
              its closing balance 900.50, 0.50 apart"
            ]
        );
        assert!(check.accounts.is_empty(), "{:?}", check.accounts);
    }

    #[test]
    fn the_statements_of_banks_the_app_imports_none_of_are_read_as_well() {
        let sample = |name: &str| -> PathBuf {
            format!("{}/testdata/{name}.pdf", env!("CARGO_MANIFEST_DIR")).into()
        };
        let pdfs = [
            sample("statements/hvb-giro-2007"),
            sample("statements/1822-2016"),
            sample("statements/ing-giro"),
            sample("statements/bhw-2021"),
            sample("documents/letter"),
        ];

        let (statements, others) = read(&pdfs).unwrap();

        assert_eq!(others, 1);
        let readers: Vec<&str> = statements.iter().map(|s| s.reading.importer).collect();
        assert_eq!(readers, ["hvb-1", "1822direkt-1", "ing-1", "bhw-1"]);
        for statement in &statements {
            let read = statement.reading.result.as_ref().expect("read in full");
            assert_eq!(read.difference(), 0, "{}", statement.file);
        }
    }

    #[test]
    fn every_statement_sample_the_app_recognizes_has_a_reader_of_its_bank() {
        let folder = format!("{}/testdata/statements", env!("CARGO_MANIFEST_DIR"));
        let mut failing = Vec::new();
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "pdf") {
                continue;
            }
            let pdf = std::fs::read(&path).unwrap();
            // The app's own importers are tested on their samples apart;
            // Minveo's statements replace KMyMoney's history of it, not
            // compared with it, and are read by their importer (US-82).
            let Some(statement) = recognize_statement(&pdf)
                .filter(|s| !matches!(s.bank, Bank::Dnb | Bank::N26 | Bank::Dkb | Bank::Minveo))
            else {
                continue;
            };
            let read = crate::import::read_any(&pdf, statement.bank);
            if !read.is_some_and(|r| r.result.is_ok_and(|s| s.difference() == 0)) {
                failing.push(path.file_name().unwrap().to_string_lossy().to_string());
            }
        }
        failing.sort();
        assert_eq!(failing, Vec::<String>::new());
    }

    #[test]
    fn the_pairs_of_banks_the_app_imports_none_of_are_compared_but_not_sent() {
        let file = kmymoney(&payment("T1", "2025-01-06", -100, "P1", "C1"));
        let mut old = statement(
            "2025-01-01",
            "2025-01-31",
            1000_00,
            &[("2025-01-06", -100_00, "Visa")],
        );
        old.reading.importer = "hvb-1";

        let check = check(&file, &mapping_of(&file), &[old]).unwrap();

        assert_eq!(check.accounts["DNB brukskonto"].paired, 1);
        assert!(check.pairs.pairs.is_empty(), "{:?}", check.pairs.pairs);
    }

    #[test]
    fn a_statement_that_prints_no_start_starts_after_the_one_before_it() {
        let file = kmymoney(&format!(
            "{}{}",
            payment("T1", "2025-01-06", -100, "P1", "C1"),
            payment("T2", "2025-02-06", -50, "P1", "C1")
        ));
        let mut january = statement(
            "2025-01-01",
            "2025-01-31",
            1000_00,
            &[("2025-01-06", -100_00, "Visa")],
        );
        let mut february = statement(
            "2025-02-01",
            "2025-02-28",
            900_00,
            &[("2025-02-06", -50_00, "Visa")],
        );
        january.statement.period.start = None;
        february.statement.period.start = None;

        let check = check(&file, &mapping_of(&file), &[january, february]).unwrap();

        // Neither is taken for one overlapping the other, and nothing
        // before the first transaction is compared.
        assert_eq!(check.accounts["DNB brukskonto"].paired, 2);
        assert_eq!(check.accounts["DNB brukskonto"].years, BTreeMap::new());
    }
}
