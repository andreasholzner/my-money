//! The funds of DNB's aksjesparekonto (US-94, ADR-0013): their trades of
//! 2025, read from DNB's monthly fund statements and receipts
//! ([`super::dnb_funds`]), on the ASK's depot, KMyMoney's "DNB Aksjer
//! Norge ASK", the ledger's one depot at DNB. A trade printed on more than
//! one document is booked once. A savings plan buy is the debit of its
//! amount on the account that paid for it, 1260.45.16860, read from that
//! account's statement; a sale's money is on the ASK's cash account, the
//! account DNB's reports and payslips name (8806449), which has no
//! statements: it is read from the sale's receipt. The ledger makes that
//! account, one without imported statements, once a document names it.
//! DNB's move of the units to its nominee account in March 2025 is no
//! trade, and a redemption cancelled on its receipt is none.
//!
//! The ASK's shares, Bouvet's of the employee share program, are booked
//! from VPS's documents and DNB's dividend payslips (US-55, [`shares`]):
//! each lot, buy and dividend from 2025 on.
//!
//! What the receipts, VPS's notices and year-end statements and the ASK's
//! reports say the depot holds is checked against it, and what the reports
//! say its cash is against the cash account ([`mismatches`]): what differs
//! is listed among the things to do.
//!
//! All of it is worked out anew at each change, from the documents in the
//! archive, which are read once; the shares' bookings stay as they are
//! while their documents say the same, with what the owner set on them.

use std::collections::{HashMap, HashSet};

use my_money_types::{DepotMismatch, Mismatched, Money};
use sqlx::SqliteConnection;
use time::Duration;

use super::dnb_funds::{self, Fact, Kind, READER};
use crate::archive::{self, Placed};
use crate::history::LAST_DAY;
use crate::ledger::Ledger;
use crate::recognition::Bank;

/// The name the ASK's cash account is made with.
const CASH_ACCOUNT_NAME: &str = "DNB Aksjesparekonto";

/// The most a document's units of a fund may differ from the depot's and
/// be DNB's rounding, in millionths: its last printed decimal, 0,0001.
/// KMyMoney's units of 2024 and DNB's own receipts differ so at times.
const ROUNDING: i64 = 100;

/// How many days before a buy's day ("Kursdato") the account that paid for
/// it may be debited: DNB debits the savings plan a day or two before the
/// fund prices the units.
const DEBITED_BEFORE: i64 = 7;

/// Brings the ASK's depot in line with DNB's fund documents in the archive,
/// at the end of each change, once the statements are imported.
pub(super) async fn catch_up(ledger: &Ledger) -> anyhow::Result<()> {
    let placed = archive::filed(ledger).await?;
    let documents: Vec<&Placed> = placed
        .iter()
        .filter(|placed| placed.document.bank.as_deref() == Some(Bank::Dnb.name()))
        .collect();
    read_documents(ledger, &documents).await?;
    let ids: Vec<i64> = documents.iter().map(|placed| placed.document.id).collect();
    let mut tx = ledger.pool().begin().await?;
    book(&mut tx, &ids).await?;
    tx.commit().await?;
    Ok(())
}

/// Reads what DNB's `documents` say of the ASK's funds, each not read by
/// this reader yet. One that cannot be read from the archive is left for
/// the next time; one of these documents that cannot be read in full says
/// nothing, and is logged.
async fn read_documents(ledger: &Ledger, documents: &[&Placed]) -> anyhow::Result<()> {
    let read: HashSet<i64> =
        sqlx::query_scalar("SELECT document_id FROM depot_document_read WHERE reader = ?")
            .bind(READER)
            .fetch_all(ledger.pool())
            .await?
            .into_iter()
            .collect();
    for placed in documents {
        let document = &placed.document;
        if read.contains(&document.id) {
            continue;
        }
        let path = ledger.archive_dir().join(&document.path);
        let pdf = match tokio::task::spawn_blocking(move || std::fs::read(path)).await? {
            Ok(pdf) => pdf,
            Err(error) => {
                tracing::error!(
                    "Reading {} from the archive failed: {error:#}",
                    document.path
                );
                continue;
            }
        };
        let date = document.date().map(str::to_string);
        let facts = tokio::task::spawn_blocking(move || {
            let texts: Vec<String> = super::layout::rows(&pdf)?
                .iter()
                .map(|row| row.text())
                .collect();
            let rows: Vec<&str> = texts.iter().map(String::as_str).collect();
            Some(dnb_funds::read(&rows, date.as_deref()))
        })
        .await?;
        let facts = match facts {
            Some(Some(facts)) => facts,
            Some(None) => {
                tracing::error!(
                    "{} is a fund document of DNB's that could not be read in full",
                    document.path
                );
                Vec::new()
            }
            None => Vec::new(),
        };
        let mut tx = ledger.pool().begin().await?;
        sqlx::query("DELETE FROM depot_document_read WHERE document_id = ?")
            .bind(document.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO depot_document_read (document_id, reader) VALUES (?, ?)")
            .bind(document.id)
            .bind(READER)
            .execute(&mut *tx)
            .await?;
        for fact in facts {
            insert_fact(&mut tx, document.id, fact).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

async fn insert_fact(tx: &mut SqliteConnection, document: i64, fact: Fact) -> sqlx::Result<()> {
    let (kind, fund, isin, day, units, price, amount, account) = match fact {
        Fact::Trade {
            kind,
            fund,
            day,
            units,
            price,
            amount,
            account,
        } => (
            kind.code(),
            Some(fund),
            None,
            Some(day),
            Some(units),
            Some(price),
            Some(amount),
            account,
        ),
        Fact::Held {
            fund,
            isin,
            day,
            units,
        } => (
            "held",
            Some(fund),
            isin,
            Some(day),
            Some(units),
            None,
            None,
            None,
        ),
        Fact::Cash { day, amount } => (
            "cash",
            None,
            None,
            Some(day),
            None,
            None,
            Some(amount),
            None,
        ),
        Fact::CashAccount { number } => (
            "cash_account",
            None,
            None,
            None,
            None,
            None,
            None,
            Some(number),
        ),
        Fact::Shares {
            kind,
            name,
            isin,
            day,
            units,
            price,
            amount,
        } => (
            kind.code(),
            Some(name),
            Some(isin),
            Some(day),
            Some(units),
            price,
            Some(amount),
            None,
        ),
        Fact::Price {
            fund,
            isin,
            day,
            price,
        } => (
            "price",
            Some(fund),
            Some(isin),
            Some(day),
            None,
            Some(price),
            None,
            None,
        ),
    };
    sqlx::query(
        "INSERT INTO fund_fact (document_id, kind, fund, isin, day, units, numerator, \
                                denominator, amount, account) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(document)
    .bind(kind)
    .bind(fund)
    .bind(isin)
    .bind(day)
    .bind(units)
    .bind(price.map(|(numerator, _)| numerator))
    .bind(price.map(|(_, denominator)| denominator))
    .bind(amount)
    .bind(account)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// A fact as kept, of a document filed.
#[derive(sqlx::FromRow, Clone)]
struct FactRow {
    document_id: i64,
    kind: String,
    fund: Option<String>,
    isin: Option<String>,
    day: Option<String>,
    units: Option<i64>,
    numerator: Option<i64>,
    denominator: Option<i64>,
    amount: Option<i64>,
    account: Option<String>,
}

/// The facts of the DNB documents `documents`, in the order read.
async fn facts(tx: &mut SqliteConnection, documents: &[i64]) -> sqlx::Result<Vec<FactRow>> {
    sqlx::query_as(
        "SELECT fund_fact.document_id, kind, fund, isin, day, units, numerator, denominator, \
                amount, account \
         FROM fund_fact JOIN depot_document_read USING (document_id) \
         WHERE reader = ? AND fund_fact.document_id IN (SELECT value FROM json_each(?)) \
         ORDER BY fund_fact.document_id, fund_fact.rowid",
    )
    .bind(READER)
    .bind(serde_json::to_string(documents).expect("ids serialize"))
    .fetch_all(&mut *tx)
    .await
}

/// The ASK's depot: the ledger's one depot at DNB, with its currency.
async fn the_depot(tx: &mut SqliteConnection) -> sqlx::Result<Option<(i64, String)>> {
    let depots: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, currency FROM account WHERE depot AND bank = ? ORDER BY id")
            .bind(Bank::Dnb.name())
            .fetch_all(&mut *tx)
            .await?;
    Ok(match depots.as_slice() {
        [depot] => Some(depot.clone()),
        _ => None,
    })
}

/// A trade to book: of a fund, on its day.
struct Trade {
    kind: Kind,
    fund: String,
    day: String,
    units: i64,
    price: (i64, i64),
    amount: i64,
    account: Option<String>,
}

/// The trades of 2025 and later the documents print, each once: one
/// printed on several documents, as a savings plan buy is on its receipt
/// and the month's statement, is booked as often as the document printing
/// it most often has it. In the order of their days.
fn trades(facts: &[FactRow]) -> Vec<Trade> {
    type Key = (String, String, String, i64, i64);
    let mut counted: HashMap<(i64, Key), usize> = HashMap::new();
    let mut order: Vec<Key> = Vec::new();
    let mut first: HashMap<Key, &FactRow> = HashMap::new();
    for fact in facts {
        let (Some(kind), Some(fund), Some(day), Some(units), Some(amount)) = (
            Kind::from_code(&fact.kind),
            &fact.fund,
            &fact.day,
            fact.units,
            fact.amount,
        ) else {
            continue;
        };
        if day.as_str() <= LAST_DAY {
            continue;
        }
        let key = (
            kind.code().to_string(),
            fund.clone(),
            day.clone(),
            units,
            amount,
        );
        *counted.entry((fact.document_id, key.clone())).or_default() += 1;
        if !first.contains_key(&key) {
            order.push(key.clone());
        }
        let kept = first.entry(key).or_insert(fact);
        if kept.account.is_none() && fact.account.is_some() {
            *kept = fact;
        }
    }
    let mut times: HashMap<&Key, usize> = HashMap::new();
    for ((_, key), count) in &counted {
        let most = times.entry(key).or_default();
        *most = (*most).max(*count);
    }
    let mut trades = Vec::new();
    for key in &order {
        let fact = first[key];
        for _ in 0..times[key] {
            trades.push(Trade {
                kind: Kind::from_code(&fact.kind).expect("a trade's kind"),
                fund: key.1.clone(),
                day: key.2.clone(),
                units: key.3,
                price: (
                    fact.numerator.unwrap_or_default(),
                    fact.denominator.unwrap_or(1),
                ),
                amount: key.4,
                account: fact.account.clone(),
            });
        }
    }
    trades.sort_by(|a, b| a.day.cmp(&b.day));
    trades
}

/// Books the ASK's trades from the facts of DNB's `documents`, in place of
/// those booked before, and lists what the depot does not hold as they say.
async fn book(tx: &mut SqliteConnection, documents: &[i64]) -> anyhow::Result<()> {
    // The trades booked before, and the money of their sales.
    let traded: Vec<i64> =
        sqlx::query_scalar("SELECT txn_id FROM trade WHERE units_from = 'receipt'")
            .fetch_all(&mut *tx)
            .await?;
    let ids = serde_json::to_string(&traded)?;
    sqlx::query("DELETE FROM trade WHERE units_from = 'receipt'")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM leg WHERE source = 'notice' AND txn_id IN (SELECT value FROM json_each(?))",
    )
    .bind(&ids)
    .execute(&mut *tx)
    .await?;
    let emptied: Vec<i64> = sqlx::query_scalar(
        "SELECT value FROM json_each(?) WHERE NOT EXISTS \
         (SELECT 1 FROM leg WHERE leg.txn_id = value) AND NOT EXISTS \
         (SELECT 1 FROM trade WHERE trade.txn_id = value)",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    crate::split::drop_parts(&mut *tx, &emptied).await?;
    sqlx::query("DELETE FROM txn WHERE id IN (SELECT value FROM json_each(?))")
        .bind(serde_json::to_string(&emptied)?)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM depot_mismatch WHERE document_id IN (SELECT id FROM document WHERE bank = ?)",
    )
    .bind(Bank::Dnb.name())
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM price WHERE source = 'receipt'")
        .execute(&mut *tx)
        .await?;

    let Some((depot, currency)) = the_depot(tx).await? else {
        return Ok(());
    };
    let facts = facts(tx, documents).await?;
    let cash = cash_account(tx, &facts, depot).await?;
    shares::book(tx, &facts, depot, &currency, cash).await?;
    if facts.is_empty() {
        return Ok(());
    }
    let isin_of: HashMap<String, String> = facts
        .iter()
        .filter_map(|fact| Some((fact.fund.clone()?, fact.isin.clone()?)))
        .collect();

    let trades = trades(&facts);
    // The account the savings plan pays from: as printed with a buy, else
    // as printed with the latest buy that prints one.
    let mut plan_account: Option<String> = None;
    let mut payers: Vec<Option<String>> = Vec::new();
    for trade in &trades {
        if trade.kind == Kind::Buy && trade.account.is_some() {
            plan_account = trade.account.clone();
        }
        payers.push(trade.account.clone());
    }
    let accounts = crate::account_number::accounts_in(&mut *tx).await?;
    let paid_by = |number: &Option<String>| {
        let number = number.as_ref().or(plan_account.as_ref())?;
        crate::account_number::account_of(&accounts, number, "", true).map(|account| account.id)
    };

    let mut securities: HashMap<String, i64> = HashMap::new();
    for trade in &trades {
        if !securities.contains_key(&trade.fund) {
            let isin = isin_of.get(&trade.fund).map(String::as_str);
            let id = match security(tx, depot, &trade.fund, isin).await? {
                Some(id) => id,
                None => new_security(tx, &trade.fund, isin, &currency).await?,
            };
            securities.insert(trade.fund.clone(), id);
        }
    }

    // The debits that paid for the buys: those naming the fund first, then
    // the latest before each buy.
    let mut paying: HashMap<usize, i64> = HashMap::new();
    let mut claimed: HashSet<i64> = HashSet::new();
    let mut candidates: HashMap<usize, Vec<Debit>> = HashMap::new();
    for (at, trade) in trades.iter().enumerate() {
        if trade.kind != Kind::Buy {
            continue;
        }
        if let Some(account) = paid_by(&payers[at]) {
            candidates.insert(at, debits(tx, account, trade).await?);
        }
    }
    for naming in [true, false] {
        for (at, trade) in trades.iter().enumerate() {
            if paying.contains_key(&at) {
                continue;
            }
            let Some(debits) = candidates.get(&at) else {
                continue;
            };
            let found = debits
                .iter()
                .filter(|debit| !claimed.contains(&debit.leg))
                .filter(|debit| !naming || names(debit.text.as_deref(), &trade.fund))
                .max_by(|a, b| a.day.cmp(&b.day).then(b.leg.cmp(&a.leg)));
            if let Some(debit) = found {
                claimed.insert(debit.leg);
                paying.insert(at, debit.txn);
            }
        }
    }

    for (at, trade) in trades.iter().enumerate() {
        let security = securities[&trade.fund];
        let (kind, units, amount) = match trade.kind {
            Kind::Buy => ("buy", trade.units, trade.amount),
            Kind::Sale => ("sell", -trade.units, -trade.amount),
            Kind::Fee => ("remove", -trade.units, 0),
        };
        let txn = match paying.get(&at) {
            Some(&txn) => txn,
            None => {
                let txn: i64 = sqlx::query_scalar("INSERT INTO txn (date) VALUES (?) RETURNING id")
                    .bind(&trade.day)
                    .fetch_one(&mut *tx)
                    .await?;
                if let (Kind::Sale, Some(cash)) = (trade.kind, cash) {
                    sqlx::query(
                        "INSERT INTO leg (txn_id, account_id, amount, source) \
                         VALUES (?, ?, ?, 'notice')",
                    )
                    .bind(txn)
                    .bind(cash)
                    .bind(trade.amount)
                    .execute(&mut *tx)
                    .await?;
                }
                txn
            }
        };
        sqlx::query(
            "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, currency, \
                                units_from) \
             VALUES (?, ?, ?, ?, ?, ?, ?, 'receipt')",
        )
        .bind(txn)
        .bind(depot)
        .bind(security)
        .bind(kind)
        .bind(units)
        .bind(amount)
        .bind(&currency)
        .execute(&mut *tx)
        .await?;
        if trade.price.0 > 0 {
            sqlx::query(
                "INSERT INTO price (security_id, date, currency, numerator, denominator, source) \
                 VALUES (?, ?, ?, ?, ?, 'receipt') ON CONFLICT DO NOTHING",
            )
            .bind(security)
            .bind(&trade.day)
            .bind(&currency)
            .bind(trade.price.0)
            .bind(trade.price.1)
            .execute(&mut *tx)
            .await?;
        }
    }

    // What the documents say the depot holds, against what it holds by the
    // trades' days: a difference within DNB's rounding is made up on the
    // day, so the depot holds what DNB's register says; a larger one is
    // listed.
    let mut held_facts: Vec<&FactRow> = facts
        .iter()
        .filter(|fact| fact.kind == "held" && fact.day.as_deref().is_some_and(|day| day > LAST_DAY))
        .collect();
    held_facts.sort_by(|a, b| a.day.cmp(&b.day).then(a.document_id.cmp(&b.document_id)));
    let mut made_up: Vec<(i64, String, i64)> = Vec::new();
    for fact in held_facts {
        let (Some(fund), Some(day), Some(printed)) = (&fact.fund, &fact.day, fact.units) else {
            continue;
        };
        let found = match securities.get(fund) {
            Some(&id) => Some(id),
            None => security(tx, depot, fund, fact.isin.as_deref()).await?,
        };
        let held = match found {
            Some(security) => {
                let other: i64 = sqlx::query_scalar(
                    "SELECT coalesce(sum(trade.units), 0) FROM trade JOIN txn ON txn.id = trade.txn_id \
                     WHERE trade.depot_id = ? AND trade.security_id = ? \
                       AND trade.units_from <> 'receipt' AND txn.date <= ?",
                )
                .bind(depot)
                .bind(security)
                .bind(day)
                .fetch_one(&mut *tx)
                .await?;
                let imported: i64 = trades
                    .iter()
                    .filter(|trade| {
                        securities.get(&trade.fund) == Some(&security) && trade.day <= *day
                    })
                    .map(|trade| match trade.kind {
                        Kind::Buy => trade.units,
                        Kind::Sale | Kind::Fee => -trade.units,
                    })
                    .sum();
                let adjusted: i64 = made_up
                    .iter()
                    .filter(|(of, on, _)| *of == security && on <= day)
                    .map(|(_, _, units)| units)
                    .sum();
                other + imported + adjusted
            }
            None => 0,
        };
        let difference = printed - held;
        if difference == 0 {
            continue;
        }
        if let (Some(security), true) = (found, difference.abs() <= ROUNDING) {
            let txn: i64 = sqlx::query_scalar("INSERT INTO txn (date) VALUES (?) RETURNING id")
                .bind(day)
                .fetch_one(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, currency, \
                                    units_from) \
                 VALUES (?, ?, ?, ?, ?, 0, ?, 'receipt')",
            )
            .bind(txn)
            .bind(depot)
            .bind(security)
            .bind(if difference > 0 { "add" } else { "remove" })
            .bind(difference)
            .bind(&currency)
            .execute(&mut *tx)
            .await?;
            made_up.push((security, day.clone(), difference));
            continue;
        }
        let name: String = match found {
            Some(security) => {
                sqlx::query_scalar("SELECT name FROM security WHERE id = ?")
                    .bind(security)
                    .fetch_one(&mut *tx)
                    .await?
            }
            None => fund.clone(),
        };
        sqlx::query(
            "INSERT INTO depot_mismatch (document_id, depot_id, security, day, printed, held) \
             VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(fact.document_id)
        .bind(depot)
        .bind(name)
        .bind(day)
        .bind(printed)
        .bind(held)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// A debit on the account that paid for a buy, of its amount.
struct Debit {
    leg: i64,
    txn: i64,
    day: String,
    text: Option<String>,
}

/// The debits of `trade`'s amount on `account`, read from its statements
/// up to [`DEBITED_BEFORE`] days before its day, each alone in its
/// transaction and no trade yet.
async fn debits(
    tx: &mut SqliteConnection,
    account: i64,
    trade: &Trade,
) -> anyhow::Result<Vec<Debit>> {
    let from = (crate::missing::day(&trade.day)? - Duration::days(DEBITED_BEFORE)).to_string();
    let rows: Vec<(i64, i64, String, Option<String>)> = sqlx::query_as(
        "SELECT leg.id, leg.txn_id, coalesce(leg.date, txn.date) AS day, leg.statement_text \
         FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE leg.account_id = ? AND leg.source = 'statement' AND leg.amount = ? \
           AND coalesce(leg.date, txn.date) BETWEEN ? AND ? \
           AND NOT EXISTS (SELECT 1 FROM leg AS other \
                           WHERE other.txn_id = leg.txn_id AND other.id <> leg.id) \
           AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = leg.txn_id) \
         ORDER BY day, leg.id",
    )
    .bind(account)
    .bind(-trade.amount)
    .bind(from)
    .bind(&trade.day)
    .fetch_all(&mut *tx)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(leg, txn, day, text)| Debit {
            leg,
            txn,
            day,
            text,
        })
        .collect())
}

/// Whether a debit's statement text names the fund `fund`: a word of its
/// name, but for the bank's and the class's, as "Verdipap.f.dnb
/// Bioteknologi b" names "DNB Bioteknologi A".
fn names(text: Option<&str>, fund: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .map(str::to_lowercase)
            .filter(|word| word.chars().count() > 3)
            .collect()
    };
    let Some(text) = text else {
        return false;
    };
    let printed = words(text);
    words(fund)
        .iter()
        .any(|word| word != "dnb" && printed.contains(word))
}

/// The security of the fund `fund`: by its ISIN, as the ledger has it or
/// as its symbol, KMyMoney's being so; else by its name; else one the
/// depot holds whose name the printed one starts with, as "Bouvet ASA"
/// names KMyMoney's "Bouvet". One found gets the ISIN if it has none.
pub(super) async fn security(
    tx: &mut SqliteConnection,
    depot: i64,
    fund: &str,
    isin: Option<&str>,
) -> sqlx::Result<Option<i64>> {
    let by_isin: Option<i64> = match isin {
        Some(isin) => {
            sqlx::query_scalar(
                "SELECT id FROM security WHERE isin = ?1 OR (isin IS NULL AND symbol = ?1) \
                 ORDER BY isin IS NULL, id LIMIT 1",
            )
            .bind(isin)
            .fetch_optional(&mut *tx)
            .await?
        }
        None => None,
    };
    let found = match by_isin {
        Some(id) => Some(id),
        None => {
            sqlx::query_scalar(
                "SELECT id FROM security WHERE name = ?1 \
                 OR (?1 LIKE name || ' %' AND id IN (SELECT security_id FROM trade \
                                                     WHERE depot_id = ?2)) \
                 ORDER BY name <> ?1, id LIMIT 1",
            )
            .bind(fund)
            .bind(depot)
            .fetch_optional(&mut *tx)
            .await?
        }
    };
    if let (Some(id), Some(isin)) = (found, isin) {
        sqlx::query(
            "UPDATE security SET isin = ? WHERE id = ? AND isin IS NULL \
             AND NOT EXISTS (SELECT 1 FROM security WHERE isin = ?)",
        )
        .bind(isin)
        .bind(id)
        .bind(isin)
        .execute(&mut *tx)
        .await?;
    }
    Ok(found)
}

/// A new security, the fund `fund`, priced in `currency`.
pub(super) async fn new_security(
    tx: &mut SqliteConnection,
    fund: &str,
    isin: Option<&str>,
    currency: &str,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO security (name, symbol, currency, isin) VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(fund)
    .bind(isin)
    .bind(currency)
    .bind(isin)
    .fetch_one(&mut *tx)
    .await
}

/// The ASK's cash account: the account of the number DNB's documents name
/// for it, made if the ledger lacks it, as one without imported
/// statements and the cash account of `depot` if it has none; `None` if no
/// document names one.
async fn cash_account(
    tx: &mut SqliteConnection,
    facts: &[FactRow],
    depot: i64,
) -> anyhow::Result<Option<i64>> {
    let Some(number) = facts
        .iter()
        .rev()
        .find(|fact| fact.kind == "cash_account")
        .and_then(|fact| fact.account.clone())
    else {
        return Ok(None);
    };
    let accounts = crate::account_number::accounts_in(&mut *tx).await?;
    if let Some(account) = crate::account_number::account_of(&accounts, &number, "", true) {
        return Ok(Some(account.id));
    }
    let taken = accounts
        .iter()
        .any(|account| account.name == CASH_ACCOUNT_NAME);
    let name = if taken {
        format!("{CASH_ACCOUNT_NAME} {number}")
    } else {
        CASH_ACCOUNT_NAME.to_string()
    };
    let currency: String = sqlx::query_scalar("SELECT currency FROM account WHERE id = ?")
        .bind(depot)
        .fetch_one(&mut *tx)
        .await?;
    let account: i64 = sqlx::query_scalar(
        "INSERT INTO account (name, currency, bank, closed, depot, loan, number, \
                              without_statements) \
         VALUES (?, ?, ?, 0, 0, 0, ?, 1) RETURNING id",
    )
    .bind(name)
    .bind(currency)
    .bind(Bank::Dnb.name())
    .bind(&number)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE account SET cash_account_id = ? WHERE id = ? AND cash_account_id IS NULL")
        .bind(account)
        .bind(depot)
        .execute(&mut *tx)
        .await?;
    Ok(Some(account))
}

/// What DNB's documents of the ASK say that the ledger does not hold: a
/// fund's units on a day the depot does not hold, as worked out at the last
/// change; or a cash the ASK's cash account does not have at the end of
/// the day, worked out now, as its transfers are derived after the
/// import. By document, then day.
pub async fn mismatches(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>> {
    let mut found: Vec<DepotMismatch> = Vec::new();
    let units: Vec<(i64, String, String, String, i64, i64)> = sqlx::query_as(
        "SELECT document_id, account.name, security, day, printed, held \
         FROM depot_mismatch JOIN account ON account.id = depot_id",
    )
    .fetch_all(ledger.pool())
    .await?;
    for (document, depot, security, day, printed, held) in units {
        found.push(DepotMismatch {
            document,
            day,
            what: Mismatched::Units {
                depot,
                security,
                printed,
                held,
            },
        });
    }
    let filed: HashSet<i64> = archive::filed(ledger)
        .await?
        .iter()
        .map(|placed| placed.document.id)
        .collect();
    let cash: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT fund_fact.document_id, day, amount FROM fund_fact \
         JOIN depot_document_read USING (document_id) \
         WHERE reader = ? AND kind = 'cash' AND day > ?",
    )
    .bind(READER)
    .bind(LAST_DAY)
    .fetch_all(ledger.pool())
    .await?;
    if !cash.is_empty() {
        let numbers: Vec<String> = sqlx::query_scalar(
            "SELECT account FROM fund_fact JOIN depot_document_read USING (document_id) \
             WHERE reader = ? AND kind = 'cash_account' ORDER BY document_id DESC",
        )
        .bind(READER)
        .fetch_all(ledger.pool())
        .await?;
        let accounts = crate::account_number::accounts(ledger).await?;
        let account = numbers
            .first()
            .and_then(|number| crate::account_number::account_of(&accounts, number, "", true));
        for (document, day, printed) in cash {
            if !filed.contains(&document) {
                continue;
            }
            let (name, currency, booked) = match account {
                Some(account) => {
                    let (currency, booked): (String, i64) = sqlx::query_as(
                        "SELECT account.currency, \
                                (SELECT coalesce(sum(leg.amount), 0) \
                                 FROM leg JOIN txn ON txn.id = leg.txn_id \
                                 WHERE leg.account_id = account.id \
                                   AND coalesce(leg.date, txn.date) <= ?) \
                         FROM account WHERE id = ?",
                    )
                    .bind(&day)
                    .bind(account.id)
                    .fetch_one(ledger.pool())
                    .await?;
                    (account.name.clone(), currency, booked)
                }
                None => (String::new(), "NOK".to_string(), 0),
            };
            if booked != printed {
                found.push(DepotMismatch {
                    document,
                    day,
                    what: Mismatched::Cash {
                        account: name,
                        printed: Money {
                            amount: printed,
                            currency: currency.clone(),
                        },
                        booked: Money {
                            amount: booked,
                            currency,
                        },
                    },
                });
            }
        }
    }
    found.retain(|mismatch| filed.contains(&mismatch.document));
    found.sort_by(|a, b| a.document.cmp(&b.document).then(a.day.cmp(&b.day)));
    Ok(found)
}

mod shares;

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests;
