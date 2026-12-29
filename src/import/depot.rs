//! The depot beside a cash account whose statements are imported over the
//! whole history (US-82, ADR-0013): Minveo's. Each buy or sale a statement
//! prints is a trade on the depot, of the security its WKN names, with its
//! units from the best source there is ([`super::units`]); a distribution a
//! trade with no units, which names its security. A month whose trades do
//! not add up to the change in units is unreconciled (US-34), and an
//! adjustment at its end makes the depot hold what the statement says. The
//! securities are known by their ISIN, and named as the latest statement
//! names them; their prices at each month end are kept.
//!
//! All of it is worked out anew at each change, from the statements
//! imported and the depot's documents in the archive, which are read once.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use my_money_types::DocumentType;
use regex::Regex;
use sqlx::SqliteConnection;

use super::depot_documents::{self, Fact, READER};
use super::units::{self, Documents, MonthEnd, Notice, Sold};
use crate::archive::{self, Placed};
use crate::ledger::Ledger;
use crate::recognition::Bank;

/// Brings the depots of cash accounts with statements of the whole history
/// in line with them and the depot's documents, at the end of each change,
/// once the statements are imported.
pub(super) async fn catch_up(ledger: &Ledger) -> anyhow::Result<()> {
    let placed = archive::filed(ledger).await?;
    read_documents(ledger, &placed).await?;
    let depots: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT depot.id, cash.id, cash.currency FROM account AS depot \
         JOIN account AS cash ON cash.id = depot.cash_account_id \
         WHERE depot.depot ORDER BY depot.id",
    )
    .fetch_all(ledger.pool())
    .await?;
    let mut tx = ledger.pool().begin().await?;
    for (depot, cash, currency) in depots {
        let documents: Vec<i64> = placed
            .iter()
            .filter(|placed| placed.account() == Some(depot))
            .map(|placed| placed.document.id)
            .collect();
        let depot = Depot {
            id: depot,
            cash,
            currency: &currency,
        };
        book(&mut tx, depot, &documents).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Reads what the depots' notices and reports of Minveo's in the archive
/// say of trades, of each not read by this reader yet. One that cannot be
/// read from the archive is left for the next time.
async fn read_documents(ledger: &Ledger, placed: &[Placed]) -> anyhow::Result<()> {
    let read: HashSet<i64> =
        sqlx::query_scalar("SELECT document_id FROM depot_document_read WHERE reader = ?")
            .bind(READER)
            .fetch_all(ledger.pool())
            .await?
            .into_iter()
            .collect();
    for placed in placed {
        let document = &placed.document;
        let of_trades = matches!(
            document.document_type(),
            Some(DocumentType::TransactionNotice | DocumentType::DepotReport)
        );
        if !of_trades
            || document.bank.as_deref() != Some(Bank::Minveo.name())
            || read.contains(&document.id)
        {
            continue;
        }
        let path = ledger.archive_dir().join(&document.path);
        let facts = match tokio::task::spawn_blocking(move || std::fs::read(path)).await? {
            Ok(pdf) => {
                let lines =
                    tokio::task::spawn_blocking(move || crate::recognition::lines_of(&pdf)).await?;
                let Some(lines) = lines else {
                    tracing::error!("No text could be read from {}", document.path);
                    continue;
                };
                depot_documents::read(&lines.iter().map(String::as_str).collect::<Vec<_>>())
            }
            Err(error) => {
                tracing::error!(
                    "Reading {} from the archive failed: {error:#}",
                    document.path
                );
                continue;
            }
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
            let (kind, isin, units, trade_date, value_date, amount) = match fact {
                Fact::Notice {
                    sale,
                    isin,
                    units,
                    trade_date,
                    value_date,
                    amount,
                } => (
                    if sale { "sell" } else { "buy" },
                    isin,
                    units,
                    trade_date,
                    Some(value_date),
                    Some(amount),
                ),
                Fact::Lot {
                    isin, units, sold, ..
                } => ("lot", isin, units, sold, None, None),
            };
            sqlx::query(
                "INSERT INTO depot_fact (document_id, kind, isin, units, trade_date, value_date, \
                                         amount) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(document.id)
            .bind(kind)
            .bind(isin)
            .bind(units)
            .bind(trade_date)
            .bind(value_date)
            .bind(amount)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// A depot and its cash account, with the cash account's currency.
#[derive(Clone, Copy)]
struct Depot<'a> {
    id: i64,
    cash: i64,
    currency: &'a str,
}

/// A statement of the cash account, with its month end.
#[derive(sqlx::FromRow)]
struct Statement {
    document_id: i64,
    period_start: Option<String>,
    period_end: String,
}

/// A security as a statement holds it at its end.
#[derive(sqlx::FromRow, Clone)]
struct Holding {
    document_id: i64,
    isin: String,
    wkn: String,
    name: String,
    units: i64,
    currency: String,
    numerator: i64,
    denominator: i64,
}

/// A leg a statement printed on the cash account, as far as trades go.
#[derive(sqlx::FromRow)]
struct Booked {
    id: i64,
    txn_id: i64,
    amount: i64,
    value_date: Option<String>,
    day: String,
    kind: Option<String>,
    wkn: Option<String>,
    statement_text: Option<String>,
}

/// A trade notice's buy or sale, as read.
#[derive(sqlx::FromRow)]
struct NoticeRow {
    kind: String,
    isin: String,
    units: i64,
    value_date: Option<String>,
    amount: Option<i64>,
}

/// What a booking on the cash account is to the depot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Traded {
    Buy,
    Sale,
    Distribution,
}

impl Booked {
    fn traded(&self) -> Option<Traded> {
        self.wkn.as_ref()?;
        match self.kind.as_deref()? {
            "Kauf" => Some(Traded::Buy),
            "Verkauf" => Some(Traded::Sale),
            kind if kind.starts_with("Dividende") || kind.contains("Ausschüttung") => {
                Some(Traded::Distribution)
            }
            _ => None,
        }
    }

    /// The units sold its tax credit names, "SOPT A3775300520210224
    /// IE0000000003*" and "61,000" below it: the security, and the day of
    /// the sale in its reference.
    fn tax_credit(&self) -> Option<Sold> {
        static SOPT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^SOPT\s+A\d*?(\d{4})(\d{2})(\d{2})\s+([A-Z]{2}[A-Z0-9]{9}\d)\*$")
                .expect("a valid pattern")
        });
        if self.kind.as_deref() != Some("Steuergutschrift") {
            return None;
        }
        let lines: Vec<&str> = self
            .statement_text
            .as_deref()?
            .lines()
            .map(str::trim)
            .collect();
        lines.windows(2).find_map(|pair| {
            let found = SOPT.captures(pair[0])?;
            Some(Sold {
                isin: found[4].to_string(),
                units: depot_documents::units(pair[1])?,
                day: format!("{}-{}-{}", &found[1], &found[2], &found[3]),
            })
        })
    }

    /// The security's name as the booking prints it, before its WKN.
    fn named(&self) -> Option<String> {
        let first = self.statement_text.as_deref()?.lines().next()?;
        let name = first.strip_suffix(self.wkn.as_deref()?)?.trim();
        (!name.is_empty()).then(|| name.to_string())
    }
}

/// The SQL for a trade, a row `trade`, booked from the statements of a
/// depot's cash account and its documents: not KMyMoney's, nor one read
/// from DNB's fund documents (US-94), from VPS's (US-55) or from ING
/// DiBa's notices (US-93).
const BOOKED_HERE: &str = "trade.units_from NOT IN ('history', 'receipt') \
     AND trade.txn_id NOT IN (SELECT txn_id FROM share_booking) \
     AND trade.txn_id NOT IN (SELECT txn_id FROM ing_depot_booking)";

/// Books the trades of the depot from the statements of its cash account
/// and its `documents`, in place of those booked before.
async fn book(
    tx: &mut SqliteConnection,
    depot: Depot<'_>,
    documents: &[i64],
) -> anyhow::Result<()> {
    // The prices read from its statements before, of the securities it
    // trades: those of other depots' documents stay (US-94).
    sqlx::query(
        "DELETE FROM price WHERE source = 'statement' \
         AND security_id IN (SELECT security_id FROM trade WHERE depot_id = ?)",
    )
    .bind(depot.id)
    .execute(&mut *tx)
    .await?;
    // The transactions of the trades booked before: an adjustment's, and a
    // trade's whose legs went with their statement, are left with nothing.
    // KMyMoney's are not, nor those read from DNB's fund documents (US-94)
    // or VPS's (US-55), or from ING DiBa's notices (US-93).
    let traded: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT txn_id FROM trade WHERE depot_id = ? AND {BOOKED_HERE}"
    ))
    .bind(depot.id)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query(&format!(
        "DELETE FROM trade WHERE depot_id = ? AND {BOOKED_HERE}"
    ))
    .bind(depot.id)
    .execute(&mut *tx)
    .await?;
    let emptied: Vec<i64> = sqlx::query_scalar(
        "SELECT value FROM json_each(?) WHERE NOT EXISTS \
         (SELECT 1 FROM leg WHERE leg.txn_id = value) AND NOT EXISTS \
         (SELECT 1 FROM trade WHERE trade.txn_id = value)",
    )
    .bind(serde_json::to_string(&traded)?)
    .fetch_all(&mut *tx)
    .await?;
    crate::split::drop_parts(&mut *tx, &emptied).await?;
    sqlx::query("DELETE FROM txn WHERE id IN (SELECT value FROM json_each(?))")
        .bind(serde_json::to_string(&emptied)?)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM statement_unreconciled WHERE document_id IN \
             (SELECT document_id FROM statement_import WHERE account_id = ?)",
    )
    .bind(depot.cash)
    .execute(&mut *tx)
    .await?;

    let statements: Vec<Statement> = sqlx::query_as(
        "SELECT document_id, document.period_start, document.period_end \
         FROM statement_import JOIN document ON document.id = document_id \
         WHERE statement_import.account_id = ? AND document.bank = ? \
           AND importer IS NOT NULL AND problem IS NULL AND document.period_end IS NOT NULL \
           AND document_id NOT IN (SELECT document_id FROM statement_set_aside) \
         ORDER BY document.period_end",
    )
    .bind(depot.cash)
    .bind(Bank::Minveo.name())
    .fetch_all(&mut *tx)
    .await?;
    if statements.is_empty() {
        return Ok(());
    }
    let ids = serde_json::to_string(&statements.iter().map(|s| s.document_id).collect::<Vec<_>>())?;
    let holdings: Vec<Holding> = sqlx::query_as(
        "SELECT document_id, isin, wkn, name, units, currency, numerator, denominator \
         FROM statement_holding WHERE document_id IN (SELECT value FROM json_each(?))",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    let booked: Vec<Booked> = sqlx::query_as(
        "SELECT leg.id, leg.txn_id, leg.amount, leg.value_date, \
                coalesce(leg.date, txn.date) AS day, leg.kind, leg.wkn, leg.statement_text \
         FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE leg.account_id = ? AND leg.document_id IN (SELECT value FROM json_each(?)) \
         ORDER BY day, leg.id",
    )
    .bind(depot.cash)
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    let documents = serde_json::to_string(documents)?;
    let notices: Vec<NoticeRow> = sqlx::query_as(
        "SELECT kind, isin, units, value_date, amount FROM depot_fact \
         WHERE document_id IN (SELECT value FROM json_each(?)) AND kind <> 'lot' \
         ORDER BY document_id, rowid",
    )
    .bind(&documents)
    .fetch_all(&mut *tx)
    .await?;
    // A report listed twice, as the owner keeps a copy of each, is one:
    // of a security and day, the units the report listing most of them
    // has.
    let lots: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT isin, trade_date, max(units) FROM ( \
             SELECT document_id, isin, trade_date, sum(units) AS units FROM depot_fact \
             WHERE document_id IN (SELECT value FROM json_each(?)) AND kind = 'lot' \
             GROUP BY document_id, isin, trade_date) \
         GROUP BY isin, trade_date ORDER BY isin, trade_date",
    )
    .bind(&documents)
    .fetch_all(&mut *tx)
    .await?;
    let mut read = Documents {
        lots: lots
            .into_iter()
            .map(|(isin, day, units)| Sold { isin, units, day })
            .collect(),
        ..Documents::default()
    };
    for notice in notices {
        if let (Some(value_date), Some(amount)) = (notice.value_date, notice.amount) {
            read.notices.push(Notice {
                isin: notice.isin,
                sale: notice.kind == "sell",
                units: notice.units,
                value_date,
                amount,
            });
        }
    }
    read.tax_credits = booked.iter().filter_map(Booked::tax_credit).collect();

    // The ISIN of each WKN: as the statements hold it, else as its trade's
    // notice has it.
    let mut isin_of: HashMap<String, String> = holdings
        .iter()
        .map(|holding| (holding.wkn.clone(), holding.isin.clone()))
        .collect();
    for booking in &booked {
        let (Some(traded), Some(wkn)) = (booking.traded(), &booking.wkn) else {
            continue;
        };
        if traded == Traded::Distribution || isin_of.contains_key(wkn) {
            continue;
        }
        let value_date = booking.value_date.as_deref().unwrap_or(&booking.day);
        let mut notices = read.notices.iter().filter(|notice| {
            notice.sale == (traded == Traded::Sale)
                && notice.amount == booking.amount.abs()
                && notice.value_date == value_date
        });
        if let (Some(notice), None) = (notices.next(), notices.next()) {
            isin_of.insert(wkn.clone(), notice.isin.clone());
        }
    }
    // A security known by its WKN alone is keyed by it.
    let key_of = |wkn: &str| isin_of.get(wkn).cloned().unwrap_or_else(|| wkn.to_string());

    let months: Vec<MonthEnd> = statements
        .iter()
        .enumerate()
        .map(|(at, statement)| MonthEnd {
            end: statement.period_end.clone(),
            after_gap: at > 0
                && statement.period_start.as_deref().is_some_and(|start| {
                    super::whole_history::day_after(&statements[at - 1].period_end)
                        .is_some_and(|next| start > next.as_str())
                }),
            holdings: holdings
                .iter()
                .filter(|holding| holding.document_id == statement.document_id)
                .map(|holding| (holding.isin.clone(), holding.units))
                .collect(),
        })
        .collect();
    let trades: Vec<units::Trade> = booked
        .iter()
        .filter_map(|booking| {
            let sale = match booking.traded()? {
                Traded::Buy => false,
                Traded::Sale => true,
                Traded::Distribution => return None,
            };
            Some(units::Trade {
                id: booking.id,
                isin: key_of(booking.wkn.as_deref()?),
                sale,
                amount: booking.amount.abs(),
                value_date: booking
                    .value_date
                    .clone()
                    .unwrap_or_else(|| booking.day.clone()),
                booking_date: booking.day.clone(),
            })
        })
        .collect();
    let worked = units::work_out(&months, &trades, &read);

    // The securities, by ISIN (or WKN): the latest statement's name,
    // currency and WKN, else the booking's name.
    let mut securities: HashMap<String, i64> = HashMap::new();
    let mut latest: HashMap<String, &Holding> = HashMap::new();
    for statement in &statements {
        for holding in holdings
            .iter()
            .filter(|h| h.document_id == statement.document_id)
        {
            latest.insert(holding.isin.clone(), holding);
        }
    }
    let mut keys: Vec<(String, String, Option<String>)> = latest
        .values()
        .map(|holding| {
            (
                holding.isin.clone(),
                holding.wkn.clone(),
                Some(holding.name.clone()),
            )
        })
        .collect();
    for booking in &booked {
        if let (Some(_), Some(wkn)) = (booking.traded(), &booking.wkn) {
            keys.push((key_of(wkn), wkn.clone(), booking.named()));
        }
    }
    for (key, wkn, name) in keys {
        if securities.contains_key(&key) {
            continue;
        }
        let held = latest.get(&key);
        let name = held
            .map(|holding| holding.name.clone())
            .or(name)
            .unwrap_or_else(|| key.clone());
        let currency = held.map_or(depot.currency, |holding| holding.currency.as_str());
        let isin = depot_documents::is_isin(&key).then_some(key.as_str());
        let id = security(tx, isin, &wkn, &name, currency).await?;
        securities.insert(key, id);
    }

    for booking in &booked {
        let (Some(traded), Some(wkn)) = (booking.traded(), &booking.wkn) else {
            continue;
        };
        let security = securities[&key_of(wkn)];
        let (kind, units, amount, from) = match traded {
            Traded::Distribution => ("dividend", 0, booking.amount, "none"),
            Traded::Buy | Traded::Sale => {
                let (units, from) = worked.units[&booking.id];
                let sale = traded == Traded::Sale;
                (
                    if sale { "sell" } else { "buy" },
                    if sale { -units } else { units },
                    -booking.amount,
                    from.code(),
                )
            }
        };
        sqlx::query(
            "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, currency, \
                                units_from) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(booking.txn_id)
        .bind(depot.id)
        .bind(security)
        .bind(kind)
        .bind(units)
        .bind(amount)
        .bind(depot.currency)
        .bind(from)
        .execute(&mut *tx)
        .await?;
    }

    for unexplained in &worked.unexplained {
        let month = &months[unexplained.month];
        let statement = &statements[unexplained.month];
        let security = match securities.get(&unexplained.isin) {
            Some(&security) => security,
            None => continue,
        };
        if unexplained.difference != 0 {
            // At the end of the missing month, or of the month itself.
            let day = match (month.after_gap, statement.period_start.as_deref()) {
                (true, Some(start)) => {
                    super::whole_history::day_before(start).unwrap_or_else(|| month.end.clone())
                }
                _ => month.end.clone(),
            };
            let txn: i64 = sqlx::query_scalar("INSERT INTO txn (date) VALUES (?) RETURNING id")
                .bind(&day)
                .fetch_one(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, \
                                    currency, units_from) \
                 VALUES (?, ?, ?, ?, ?, 0, ?, 'adjustment')",
            )
            .bind(txn)
            .bind(depot.id)
            .bind(security)
            .bind(if unexplained.difference > 0 {
                "add"
            } else {
                "remove"
            })
            .bind(unexplained.difference)
            .bind(depot.currency)
            .execute(&mut *tx)
            .await?;
        }
        if month.after_gap {
            // The break in continuity before it is listed instead.
            continue;
        }
        let name: String = sqlx::query_scalar("SELECT name FROM security WHERE id = ?")
            .bind(security)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO statement_unreconciled (document_id, isin, name, difference, unknown) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(statement.document_id)
        .bind(&unexplained.isin)
        .bind(name)
        .bind(unexplained.difference)
        .bind(unexplained.unknown as i64)
        .execute(&mut *tx)
        .await?;
    }

    for holding in &holdings {
        let Some(&security) = securities.get(&holding.isin) else {
            continue;
        };
        let end = &statements
            .iter()
            .find(|statement| statement.document_id == holding.document_id)
            .expect("among the statements")
            .period_end;
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator, source) \
             VALUES (?, ?, ?, ?, ?, 'statement') ON CONFLICT DO NOTHING",
        )
        .bind(security)
        .bind(end)
        .bind(&holding.currency)
        .bind(holding.numerator)
        .bind(holding.denominator)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// The security of `isin`, or else of the WKN `wkn` alone, named `name`
/// and priced in `currency`: one the ledger has by its ISIN, or with either
/// as its symbol, as KMyMoney's are, is it, now named so; else a new one.
/// A name another security has already is told apart by the ISIN.
async fn security(
    tx: &mut SqliteConnection,
    isin: Option<&str>,
    wkn: &str,
    name: &str,
    currency: &str,
) -> sqlx::Result<i64> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM security \
         WHERE (?1 IS NOT NULL AND isin = ?1) \
            OR (isin IS NULL AND symbol IN (coalesce(?1, ?2), ?2)) \
         ORDER BY isin IS NULL, id LIMIT 1",
    )
    .bind(isin)
    .bind(wkn)
    .fetch_optional(&mut *tx)
    .await?;
    let taken: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM security WHERE name = ? AND id IS NOT ?)")
            .bind(name)
            .bind(found)
            .fetch_one(&mut *tx)
            .await?;
    let name = if taken {
        format!("{name} ({})", isin.unwrap_or(wkn))
    } else {
        name.to_string()
    };
    match found {
        Some(id) => {
            sqlx::query("UPDATE security SET name = ?, isin = coalesce(isin, ?) WHERE id = ?")
                .bind(&name)
                .bind(isin)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            Ok(id)
        }
        None => {
            sqlx::query_scalar(
                "INSERT INTO security (name, symbol, currency, isin) VALUES (?, ?, ?, ?) \
                 RETURNING id",
            )
            .bind(&name)
            .bind(wkn)
            .bind(currency)
            .bind(isin)
            .fetch_one(&mut *tx)
            .await
        }
    }
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests;
