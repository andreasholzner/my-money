//! Importing statements into the ledger (US-23): a recognized statement of
//! the time after the cutover, filed under an account, is read by its
//! importer as soon as it is filed, and its transactions booked from 2025
//! on are added to that account. What the importer read is recorded with
//! the statement, also when it could not read it in full: then nothing of
//! it is imported.
//!
//! The ledger keeps to the archive by [`catch_up`]: a statement no longer
//! under the account it was imported for takes its transactions with it,
//! and is read again for its account now; one not read yet is read. So the
//! statements in the archive when the importer came are read once, and
//! again after the conversion replaced all transactions (US-13).
//!
//! Of an account's statements, one is imported only once (US-27): one a
//! later issued statement covers is replaced by it, which takes over its
//! transactions still printed; one overlapping another in part is not
//! imported (see [`super::standing`]). Which are set aside is worked out
//! anew each time, from the archive.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{
    FlaggedStatement, FlaggedStatements, ImportProblem, Incomplete, Misread, Money, NotImported,
    OtherStatement, StatementImport, StatementNotImported, Suspect,
};

use super::again::is_current_importer;
use super::continuity::{self, Continuity, continuity};
use super::standing::{Candidate, SetAside, set_aside};
use super::whole_history::of_whole_history;
use super::{IMPORTERS, LikelyMisread, PrintedTransaction, Reading, StatementRead};
use crate::archive::{self, Document, Placed};
use crate::history::LAST_DAY;
use crate::ledger::{Changing, Ledger};
use crate::recognition::recognize_statement;

/// What became of a statement read for import.
#[derive(Debug, Clone, PartialEq)]
pub enum Import {
    /// No importer reads its kind of statement yet: only filed.
    NoImporter,
    /// Read in full: this many transactions added.
    Imported(u64),
    /// Not read in full, or overlapping another statement in part: nothing
    /// added.
    NotImported(ImportProblem),
    /// A later issued statement covers its period (US-27): nothing added.
    Replaced(OtherStatement),
}

/// The id of the account a statement is to be imported to, if it is one: a
/// statement the app recognized, of a period ending after the cutover or
/// of the whole history, filed under an account. One filed by hand is only
/// filed.
fn account_due(placed: &Placed) -> Option<i64> {
    if !may_be_imported(&placed.document) {
        return None;
    }
    placed.account()
}

/// Whether `document` is a recognized statement of a period ending after
/// the cutover, or one imported over the whole history.
fn may_be_imported(document: &Document) -> bool {
    document.is_read_statement()
        && (of_whole_history(document)
            || document
                .period_end
                .as_deref()
                .is_some_and(|end| end > LAST_DAY))
}

/// Imports the statement `document`, just filed in the change being made,
/// if it is due. `None` if it is not due. Others it sets aside leave the
/// ledger (US-27).
pub async fn import_filed(
    ledger: &Changing<'_>,
    document: &Document,
) -> anyhow::Result<Option<Import>> {
    sync(ledger, Some(document.id), &HashSet::new()).await
}

/// What was read of a statement, as far as catching up needs it.
#[derive(sqlx::FromRow)]
struct ReadFor {
    document_id: i64,
    account_id: i64,
    importer: Option<String>,
    no_importer_among: Option<String>,
    problem: Option<String>,
}

/// Brings the imported transactions in line with the archive (see the
/// module's documentation), at the end of each change to the ledger,
/// before the categorization is brought in step (ADR-0011). A
/// statement that cannot be read from the archive is left for the next
/// time, without stopping the others.
///
/// A statement imported before it was checked for completeness (US-31), or
/// before its balance on the last day of the history was kept to check it
/// against KMyMoney (US-33), is read again to check it, keeping its
/// transactions; one an older importer read waits until it is read again
/// (US-28), so what changes is listed.
pub(crate) async fn catch_up(ledger: &Changing<'_>) -> anyhow::Result<()> {
    let unchecked: Vec<(i64, String)> = sqlx::query_as(
        "SELECT document_id, importer FROM statement_import \
         WHERE importer IS NOT NULL AND problem IS NULL \
           AND (difference IS NULL OR at_cutover IS NULL \
                OR (difference <> 0 AND misread IS NULL))",
    )
    .fetch_all(ledger.pool())
    .await?;
    let unchecked: HashSet<i64> = unchecked
        .into_iter()
        .filter(|(_, importer)| is_current_importer(importer))
        .map(|(document, _)| document)
        .collect();
    sync(ledger, None, &unchecked).await?;
    // The depots' steps, each giving the prices its documents print, kept
    // anew in place of those before.
    let mut printed = super::depot::catch_up(ledger).await?;
    printed.extend(super::dnb_ask::catch_up(ledger).await?);
    printed.extend(super::ing_depot::catch_up(ledger).await?);
    printed.extend(super::union_depot::catch_up(ledger).await?);
    crate::price::replace_printed(ledger, &printed).await?;
    Ok(())
}

/// [`catch_up`], reading the statements `again` once more from the
/// archive (US-28), even where they are in the ledger already: their
/// transactions stay where they print them still, with what the owner set
/// on them.
pub(super) async fn read_statements_again(
    ledger: &Changing<'_>,
    again: &HashSet<i64>,
) -> anyhow::Result<()> {
    sync(ledger, None, again).await.map(|_| ())
}

/// [`catch_up`]; and what became of the statement `uploaded`, if
/// given and due, failing if it cannot be read. The statements `again`,
/// if still due, are read again (US-28); one that cannot be read from the
/// archive stays as it was.
///
/// The statements due and not in the ledger yet are read first: of the
/// account's statements, those in the ledger and those read in full now
/// are the candidates to set aside (US-27). One its importer cannot read
/// in full neither replaces another nor keeps one out.
async fn sync(
    ledger: &Changing<'_>,
    uploaded: Option<i64>,
    again: &HashSet<i64>,
) -> anyhow::Result<Option<Import>> {
    read_issue_dates(ledger).await?;
    let placed = archive::filed(ledger).await?;
    let mut due: HashMap<i64, (&Document, i64)> = placed
        .iter()
        .filter_map(|placed| {
            account_due(placed).map(|account| (placed.document.id, (&placed.document, account)))
        })
        .collect();
    let documents: Vec<&Document> = placed.iter().map(|placed| &placed.document).collect();
    let recorded: Vec<ReadFor> = sqlx::query_as(
        "SELECT document_id, account_id, importer, no_importer_among, problem \
         FROM statement_import",
    )
    .fetch_all(ledger.pool())
    .await?;
    // The statements in the ledger, by id: their account.
    let mut in_ledger: HashMap<i64, i64> = HashMap::new();
    // Those to read again that are in the ledger: they stay there until
    // they are read.
    let mut was_in_ledger: HashSet<i64> = HashSet::new();
    for read in recorded {
        if again.contains(&read.document_id) && due.contains_key(&read.document_id) {
            if read.importer.is_some() && read.problem.is_none() {
                was_in_ledger.insert(read.document_id);
            }
            continue;
        }
        let still = due.get(&read.document_id).is_some_and(|&(_, account)| {
            // Under the same account, and not read with no importer for it
            // while there are others now.
            read.account_id == account
                && (read.importer.is_some()
                    || read.no_importer_among.as_deref() == Some(IMPORTERS.as_str()))
        });
        if !still {
            forget(ledger, read.document_id).await?;
            continue;
        }
        let (_, account) = due.remove(&read.document_id).expect("due");
        if read.importer.is_some() && read.problem.is_none() {
            in_ledger.insert(read.document_id, account);
        }
    }

    let mut unread: Vec<(&Document, i64)> = due.into_values().collect();
    unread.sort_by_key(|(document, _)| document.id);
    let mut readings = HashMap::new();
    let mut result = None;
    for &(document, _) in &unread {
        match read_from_archive(ledger, document).await {
            Ok(reading) => {
                readings.insert(document.id, reading);
            }
            Err(error) if Some(document.id) == uploaded => result = Some(Err(error)),
            Err(error) => tracing::error!(
                "Reading {} from the archive failed: {error:#}",
                document.path
            ),
        }
    }

    let read_in_full = |id: &i64| {
        readings
            .get(id)
            .is_some_and(|reading| matches!(reading, Some(Reading { result: Ok(_), .. })))
    };
    let mut by_account: HashMap<i64, Vec<Candidate>> = HashMap::new();
    for document in &documents {
        let account = match in_ledger.get(&document.id) {
            Some(&account) => account,
            None => match unread.iter().find(|(unread, _)| unread.id == document.id) {
                Some(&(_, account)) if read_in_full(&document.id) => account,
                // Not read from the archive again: it stays as it was.
                Some(&(_, account))
                    if was_in_ledger.contains(&document.id)
                        && !readings.contains_key(&document.id) =>
                {
                    account
                }
                _ => continue,
            },
        };
        let end = document.period_end.as_deref().unwrap_or_default();
        by_account.entry(account).or_default().push(Candidate {
            id: document.id,
            start: document.period_start.as_deref(),
            end,
            issued: document.issued.as_deref().unwrap_or(end),
            in_ledger: in_ledger.contains_key(&document.id) || was_in_ledger.contains(&document.id),
        });
    }
    let aside: HashMap<i64, SetAside> = by_account
        .values()
        .flat_map(|candidates| set_aside(candidates))
        .collect();
    record_set_aside(ledger, &aside).await?;

    // In the ledger, but set aside: they leave it, those replaced by a
    // statement imported now with it, giving it their transactions.
    let mut leaving: Vec<i64> = in_ledger
        .keys()
        .chain(&was_in_ledger)
        .copied()
        .filter(|id| aside.contains_key(id))
        .collect();
    for (document, account) in unread {
        if aside.contains_key(&document.id) {
            // What an older importer read of it goes.
            if again.contains(&document.id) && !was_in_ledger.contains(&document.id) {
                forget(ledger, document.id).await?;
            }
            continue;
        }
        let Some(reading) = readings.remove(&document.id) else {
            continue;
        };
        let replaced: Vec<i64> = leaving
            .iter()
            .copied()
            .filter(|id| aside.get(id) == Some(&SetAside::ReplacedBy(document.id)))
            .collect();
        let import = import(ledger, document, account, reading, &replaced).await;
        if import.is_ok() {
            leaving.retain(|id| !replaced.contains(id));
        } else {
            // They stay until it is read.
            leaving.retain(|id| aside.get(id) != Some(&SetAside::ReplacedBy(document.id)));
        }
        if Some(document.id) == uploaded {
            // Its failure is the caller's, once the others are done.
            result = Some(import);
            continue;
        }
        match import {
            Ok(import) => tracing::info!("Read {} from the archive: {import:?}", document.path),
            Err(error) => {
                tracing::error!(
                    "Reading {} from the archive failed: {error:#}",
                    document.path
                )
            }
        }
    }
    for document in leaving {
        forget(ledger, document).await?;
    }

    super::whole_history::catch_up(ledger).await?;

    let mut result = result.transpose()?;
    if let Some(uploaded) = uploaded
        && let Some(&set_aside) = aside.get(&uploaded)
    {
        let other = documents
            .iter()
            .find(|document| document.id == set_aside.other())
            .map(|document| document.as_other_statement())
            .ok_or_else(|| anyhow::anyhow!("no document {}", set_aside.other()))?;
        result = Some(match set_aside {
            SetAside::ReplacedBy(_) => Import::Replaced(other),
            SetAside::Overlaps(_) => Import::NotImported(ImportProblem::Overlaps(other)),
        });
    }
    Ok(result)
}

/// What the importer of its kind reads of the statement `document` in the
/// archive; `None` if there is no importer for it.
async fn read_from_archive(
    ledger: &Ledger,
    document: &Document,
) -> anyhow::Result<Option<Reading>> {
    let path = ledger.archive_dir().join(&document.path);
    Ok(
        tokio::task::spawn_blocking(move || -> std::io::Result<Option<Reading>> {
            Ok(super::read(&std::fs::read(path)?))
        })
        .await??,
    )
}

/// Records the statements set aside, in place of those before.
async fn record_set_aside(ledger: &Ledger, aside: &HashMap<i64, SetAside>) -> sqlx::Result<()> {
    let mut tx = ledger.pool().begin().await?;
    sqlx::query("DELETE FROM statement_set_aside")
        .execute(&mut *tx)
        .await?;
    for (&document, set_aside) in aside {
        let (replaced_by, overlaps) = match *set_aside {
            SetAside::ReplacedBy(by) => (Some(by), None),
            SetAside::Overlaps(with) => (None, Some(with)),
        };
        sqlx::query(
            "INSERT INTO statement_set_aside (document_id, replaced_by, overlaps) \
             VALUES (?, ?, ?)",
        )
        .bind(document)
        .bind(replaced_by)
        .bind(overlaps)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// Reads the issue date of each statement that could be due, filed before
/// it was kept (US-27), from the archive. One it cannot read is issued, as
/// far as the app is concerned, on its period's last day.
async fn read_issue_dates(ledger: &Changing<'_>) -> anyhow::Result<()> {
    let documents = archive::filed(ledger).await?;
    for document in documents
        .iter()
        .map(|placed| &placed.document)
        .filter(|document| document.issued.is_none() && may_be_imported(document))
    {
        let path = ledger.archive_dir().join(&document.path);
        let issued = tokio::task::spawn_blocking(move || {
            std::fs::read(path)
                .ok()
                .and_then(|pdf| recognize_statement(&pdf))
                .map(|statement| statement.issued)
        })
        .await?
        .or_else(|| document.period_end.clone());
        archive::record_issued(ledger, document.id, issued.as_deref()).await?;
    }
    Ok(())
}

/// Takes a statement's transactions out of the ledger, and what was read of
/// it: it is under no account any more, is to be read again, or is set
/// aside. What the owner set on them goes with them; US-28 will show what
/// is gone.
async fn forget(ledger: &Ledger, document: i64) -> anyhow::Result<()> {
    let mut tx = ledger.pool().begin().await?;
    forget_in(&mut tx, document).await?;
    tx.commit().await?;
    Ok(())
}

/// [`forget`], within the transaction `tx`.
async fn forget_in(tx: &mut sqlx::SqliteConnection, document: i64) -> anyhow::Result<()> {
    let legs = own_legs(&mut *tx, document).await?;
    drop_legs(&mut *tx, &legs).await?;
    sqlx::query("DELETE FROM statement_import WHERE document_id = ?")
        .bind(document)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// The legs imported from the statement `document`.
async fn own_legs(tx: &mut sqlx::SqliteConnection, document: i64) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar("SELECT id FROM leg WHERE document_id = ?")
        .bind(document)
        .fetch_all(&mut *tx)
        .await
}

/// Takes the `legs` out of the ledger, with their transactions and what the
/// owner set on them.
async fn drop_legs(tx: &mut sqlx::SqliteConnection, legs: &[i64]) -> anyhow::Result<()> {
    if legs.is_empty() {
        return Ok(());
    }
    let legs = serde_json::to_string(legs)?;
    let txns: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT txn_id FROM leg WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(&legs)
    .fetch_all(&mut *tx)
    .await?;
    crate::split::drop_parts(tx, &txns).await?;
    let txns = serde_json::to_string(&txns)?;
    sqlx::query("DELETE FROM leg WHERE id IN (SELECT value FROM json_each(?))")
        .bind(&legs)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM txn WHERE id IN (SELECT value FROM json_each(?)) \
           AND NOT EXISTS (SELECT 1 FROM leg WHERE leg.txn_id = txn.id) \
           AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id)",
    )
    .bind(&txns)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Adds the transactions of the statement `document`, as `reading` gives
/// them, booked after the cutover to `account`, recording what was read,
/// all at once. The statements it `replaces` leave the ledger at the same
/// time, but a transaction of theirs it prints too stays, with what the
/// owner set on it (US-27).
async fn import(
    ledger: &Ledger,
    document: &Document,
    account: i64,
    reading: Option<Reading>,
    replaces: &[i64],
) -> anyhow::Result<Import> {
    let (importer, read, problem) = match reading {
        None => (None, None, None),
        Some(Reading { importer, result }) => match result {
            Ok(read) => (Some(importer), Some(read), None),
            Err(problem) => (Some(importer), None, Some(problem)),
        },
    };
    let (problem_code, problem_line) = match &problem {
        None => (None, None),
        Some(ImportProblem::Layout) => (Some("layout"), None),
        Some(ImportProblem::Line(line)) => (Some("line"), Some(line.as_str())),
        Some(ImportProblem::Overlaps(_)) => unreachable!("an importer reads no overlap"),
    };
    // Why it most likely does not add up (US-34), and the transaction.
    let misread =
        read.as_ref()
            .and_then(StatementRead::likely_misread)
            .map(|misread| match misread {
                LikelyMisread::WrongSign(transaction) => ("wrong_sign", Some(transaction)),
                LikelyMisread::ReadTwice(transaction) => ("read_twice", Some(transaction)),
                LikelyMisread::NotRead => ("not_read", None),
            });
    let mut tx = ledger.pool().begin().await?;
    // Read again (US-28): in place of what was read before.
    sqlx::query("DELETE FROM statement_import WHERE document_id = ?")
        .bind(document.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO statement_import (document_id, account_id, importer, no_importer_among, \
                                       number, currency, opening, closing, difference, \
                                       at_cutover, problem, problem_line, misread, \
                                       misread_date, misread_text, misread_amount) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(document.id)
    .bind(account)
    .bind(importer)
    .bind(importer.is_none().then_some(IMPORTERS.as_str()))
    .bind(read.as_ref().and_then(|read| read.number))
    .bind(read.as_ref().map(|read| read.opening.currency.as_str()))
    .bind(read.as_ref().map(|read| read.opening.amount))
    .bind(read.as_ref().map(|read| read.closing.amount))
    .bind(read.as_ref().map(StatementRead::difference))
    .bind(read.as_ref().map(StatementRead::at_cutover))
    .bind(problem_code)
    .bind(problem_line)
    .bind(misread.map(|(kind, _)| kind))
    .bind(
        misread
            .and_then(|(_, t)| t)
            .map(|t| t.booking_date.as_str()),
    )
    .bind(
        misread
            .and_then(|(_, t)| t)
            .map(|t| t.statement_text.as_str()),
    )
    .bind(misread.and_then(|(_, t)| t).map(|t| t.amount))
    .execute(&mut *tx)
    .await?;
    if let Some(read) = &read {
        hold(&mut tx, document.id, read).await?;
    }
    let (import, gone) = match (importer, read, problem) {
        (_, Some(read), _) => {
            let whole = of_whole_history(document);
            let (added, gone) = add(&mut tx, &read, document.id, account, replaces, whole).await?;
            (Import::Imported(added), gone)
        }
        (_, _, Some(problem)) => (
            Import::NotImported(problem),
            own_legs(&mut tx, document.id).await?,
        ),
        _ => (Import::NoImporter, own_legs(&mut tx, document.id).await?),
    };
    // What it printed when read before, and prints no more.
    drop_legs(&mut tx, &gone).await?;
    if matches!(import, Import::Imported(_)) {
        for &replaced in replaces {
            forget_in(&mut tx, replaced).await?;
        }
    }
    tx.commit().await?;
    Ok(import)
}

/// Keeps what `read`, of the statement `document`, says the depot beside
/// its account holds at its end (US-82), with what was read of it.
async fn hold(
    tx: &mut sqlx::SqliteConnection,
    document: i64,
    read: &StatementRead,
) -> sqlx::Result<()> {
    for holding in &read.holdings {
        sqlx::query(
            "INSERT INTO statement_holding (document_id, isin, wkn, name, units, currency, \
                                            numerator, denominator) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(document)
        .bind(&holding.isin)
        .bind(&holding.wkn)
        .bind(&holding.name)
        .bind(holding.units)
        .bind(&holding.currency)
        .bind(holding.price.0)
        .bind(holding.price.1)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// A transaction of a statement being replaced, as matched with those of
/// the statement replacing it.
#[derive(sqlx::FromRow)]
struct Leaving {
    id: i64,
    date: String,
    amount: i64,
    statement_text: Option<String>,
}

impl Leaving {
    /// In how many of booking date, amount and statement text it agrees
    /// with `transaction`.
    fn agrees(&self, transaction: &PrintedTransaction) -> usize {
        [
            self.date == transaction.booking_date,
            self.amount == transaction.amount,
            self.statement_text.as_deref() == Some(transaction.statement_text.as_str()),
        ]
        .into_iter()
        .filter(|&agrees| agrees)
        .count()
    }
}

/// Adds the transactions of `read` booked after the cutover to `account`:
/// earlier ones are in the history from KMyMoney; all of them for a
/// statement of the `whole` history. One that a statement it
/// `replaces` has too, with the same booking date, amount and statement
/// text, is that one, now of `document`. So is one that `document` had when
/// read before (US-28), or failing that, one it had in the same place agreeing
/// in two of the three: its facts corrected. Gives how many it added, and
/// the legs `document` had before that it no longer prints.
async fn add(
    tx: &mut sqlx::SqliteConnection,
    read: &StatementRead,
    document: i64,
    account: i64,
    replaces: &[i64],
    whole: bool,
) -> sqlx::Result<(u64, Vec<i64>)> {
    let legs = |documents: &[i64]| {
        sqlx::query_as::<_, Leaving>(
            "SELECT leg.id, coalesce(leg.date, txn.date) AS date, leg.amount, leg.statement_text \
             FROM leg JOIN txn ON txn.id = leg.txn_id \
             WHERE leg.document_id IN (SELECT value FROM json_each(?)) \
             ORDER BY leg.id",
        )
        .bind(serde_json::to_string(documents).expect("ids as JSON"))
    };
    let mut leaving: Vec<Leaving> = legs(replaces).fetch_all(&mut *tx).await?;
    let mut own: Vec<Leaving> = legs(&[document]).fetch_all(&mut *tx).await?;
    let transactions: Vec<&PrintedTransaction> = read
        .transactions
        .iter()
        .filter(|transaction| whole || transaction.booking_date.as_str() > LAST_DAY)
        .collect();
    let mut kept: Vec<Option<i64>> = vec![None; transactions.len()];
    for (transaction, kept) in transactions.iter().zip(&mut kept) {
        let at = |legs: &[Leaving]| legs.iter().position(|leg| leg.agrees(transaction) == 3);
        *kept = match (at(&own), at(&leaving)) {
            (Some(at), _) => Some(own.remove(at).id),
            (None, Some(at)) => Some(leaving.swap_remove(at).id),
            (None, None) => None,
        };
    }
    // In the same place: the next of those it had and no longer prints
    // exactly, in the order read.
    for (transaction, kept) in transactions.iter().zip(&mut kept) {
        if kept.is_none() && own.first().is_some_and(|leg| leg.agrees(transaction) == 2) {
            *kept = Some(own.remove(0).id);
        }
    }

    let mut added = 0;
    for (transaction, leg) in transactions.into_iter().zip(kept) {
        let txn = match leg {
            // Its booking date: its own where it has one, as the leg
            // that came in of a transfer matched (US-44) has.
            Some(leg) => {
                sqlx::query("UPDATE leg SET date = ?1 WHERE id = ?2 AND date IS NOT NULL")
                    .bind(&transaction.booking_date)
                    .bind(leg)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query(
                    "UPDATE txn SET date = ?1 \
                     WHERE id = (SELECT txn_id FROM leg WHERE id = ?2 AND date IS NULL)",
                )
                .bind(&transaction.booking_date)
                .bind(leg)
                .execute(&mut *tx)
                .await?;
                None
            }
            None => Some(
                sqlx::query("INSERT INTO txn (date, payee_id) VALUES (?, NULL)")
                    .bind(&transaction.booking_date)
                    .execute(&mut *tx)
                    .await?
                    .last_insert_rowid(),
            ),
        };
        let facts = &transaction.facts;
        let query = match leg {
            // Its facts as this statement prints them.
            Some(_) => {
                "UPDATE leg SET account_id = ?2, amount = ?3, statement_text = ?4, \
                        document_id = ?5, date_of_use = ?6, value_date = ?7, other_party = ?8, \
                        kind = ?9, bank_category = ?10, iban = ?11, bic = ?12, reference = ?13, \
                        original_amount = ?14, original_currency = ?15, exchange_rate = ?16, \
                        card_fee = ?17, archive_reference = ?18, wkn = ?19 \
                 WHERE id = ?1"
            }
            None => {
                "INSERT INTO leg (txn_id, account_id, amount, statement_text, document_id, \
                                  date_of_use, value_date, other_party, kind, bank_category, \
                                  iban, bic, reference, original_amount, original_currency, \
                                  exchange_rate, card_fee, archive_reference, wkn, source) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'statement')"
            }
        };
        sqlx::query(query)
            .bind(leg.or(txn))
            .bind(account)
            .bind(transaction.amount)
            .bind(&transaction.statement_text)
            .bind(document)
            .bind(&facts.date_of_use)
            .bind(&facts.value_date)
            .bind(&facts.other_party)
            .bind(&facts.kind)
            .bind(&facts.bank_category)
            .bind(&facts.iban)
            .bind(&facts.bic)
            .bind(&facts.reference)
            .bind(facts.original.as_ref().map(|money| money.amount))
            .bind(facts.original.as_ref().map(|money| money.currency.as_str()))
            .bind(&facts.exchange_rate)
            .bind(facts.card_fee)
            .bind(&facts.archive_reference)
            .bind(&facts.security)
            .execute(&mut *tx)
            .await?;
        if let Some(leg) = leg {
            crate::split::hold_what_is_left(tx, leg).await?;
        }
        added += 1;
    }
    Ok((added, own.into_iter().map(|leg| leg.id).collect()))
}

/// What was read of a statement, as recorded.
#[derive(sqlx::FromRow)]
struct Recorded {
    document_id: i64,
    account_id: i64,
    importer: Option<String>,
    number: Option<i64>,
    currency: Option<String>,
    opening: Option<i64>,
    closing: Option<i64>,
    difference: Option<i64>,
    misread: Option<String>,
    misread_date: Option<String>,
    misread_text: Option<String>,
    misread_amount: Option<i64>,
    problem: Option<String>,
    problem_line: Option<String>,
    transactions: i64,
}

impl Recorded {
    /// Why it was not imported, if it was not.
    fn problem(&self) -> Option<ImportProblem> {
        match self.problem.as_deref()? {
            "layout" => Some(ImportProblem::Layout),
            _ => Some(ImportProblem::Line(
                self.problem_line.clone().unwrap_or_default(),
            )),
        }
    }

    /// Why it most likely does not add up (US-34), if that was worked out.
    fn misread(&self, currency: &str) -> Option<Misread> {
        let suspect = || {
            Some(Suspect {
                date: self.misread_date.clone()?,
                statement_text: self.misread_text.clone(),
                amount: Money {
                    currency: currency.into(),
                    amount: self.misread_amount?,
                },
            })
        };
        match self.misread.as_deref()? {
            "wrong_sign" => suspect().map(Misread::WrongSign),
            "read_twice" => suspect().map(Misread::ReadTwice),
            _ => Some(Misread::NotRead),
        }
    }

    /// What it shows in the archive, with how it misses the statement
    /// before it (US-32) or the history from KMyMoney (US-33); `None` if no
    /// importer read it.
    fn import(&self, continuity: Continuity) -> Option<StatementImport> {
        let importer = self.importer.clone()?;
        if let Some(problem) = self.problem() {
            return Some(StatementImport::NotImported { problem, importer });
        }
        let currency = self.currency.clone()?;
        let money = |amount: Option<i64>| {
            amount.map(|amount| Money {
                currency: currency.clone(),
                amount,
            })
        };
        Some(StatementImport::Imported {
            number: self.number,
            opening: money(self.opening)?,
            closing: money(self.closing)?,
            transactions: self.transactions as u64,
            importer,
            incomplete: self
                .difference
                .filter(|&difference| difference != 0)
                .map(|difference| Incomplete {
                    difference: Money {
                        currency: currency.clone(),
                        amount: difference,
                    },
                    likely: self.misread(&currency),
                }),
            discontinuity: continuity.discontinuity,
            against_kmymoney: continuity.against_kmymoney,
            unreconciled: continuity.unreconciled,
        })
    }
}

/// What was read of each statement, with how many of its transactions are
/// in the ledger.
const RECORDED: &str = "SELECT statement_import.*, \
        (SELECT count(*) FROM leg WHERE leg.document_id = statement_import.document_id) \
            AS transactions \
     FROM statement_import";

/// A statement set aside (US-27), as recorded.
#[derive(sqlx::FromRow)]
struct RecordedSetAside {
    document_id: i64,
    replaced_by: Option<i64>,
    overlaps: Option<i64>,
}

impl RecordedSetAside {
    /// Why it is set aside.
    fn set_aside(&self) -> Option<SetAside> {
        match (self.replaced_by, self.overlaps) {
            (Some(by), _) => Some(SetAside::ReplacedBy(by)),
            (None, Some(with)) => Some(SetAside::Overlaps(with)),
            (None, None) => None,
        }
    }

    /// Why it is set aside, and the other statement as the archive has it.
    async fn read(&self, ledger: &Ledger) -> sqlx::Result<Option<(SetAside, OtherStatement)>> {
        let Some(set_aside) = self.set_aside() else {
            return Ok(None);
        };
        Ok(archive::placed(ledger, set_aside.other())
            .await?
            .map(|placed| (set_aside, placed.document.as_other_statement())))
    }
}

/// What an importer made of the statement `document`, if one read it, or
/// why it is set aside.
pub async fn import_of(ledger: &Ledger, document: i64) -> sqlx::Result<Option<StatementImport>> {
    let set_aside: Option<RecordedSetAside> =
        sqlx::query_as("SELECT * FROM statement_set_aside WHERE document_id = ?")
            .bind(document)
            .fetch_optional(ledger.pool())
            .await?;
    if let Some(set_aside) = set_aside {
        return Ok(set_aside
            .read(ledger)
            .await?
            .map(|(set_aside, other)| match set_aside {
                SetAside::ReplacedBy(_) => StatementImport::Replaced(other),
                SetAside::Overlaps(_) => StatementImport::Overlaps(other),
            }));
    }
    let recorded: Option<Recorded> = sqlx::query_as(&format!("{RECORDED} WHERE document_id = ?"))
        .bind(document)
        .fetch_optional(ledger.pool())
        .await?;
    let Some(recorded) = recorded else {
        return Ok(None);
    };
    let continuity = continuity(ledger, document, recorded.account_id).await?;
    Ok(recorded.import(continuity))
}

/// The statements flagged (US-34): those that fail a check, but for one the
/// owner accepted; by bank, account and period.
pub async fn flagged(ledger: &Ledger) -> anyhow::Result<FlaggedStatements> {
    let recorded: Vec<Recorded> = sqlx::query_as(&format!(
        "{RECORDED} WHERE importer IS NOT NULL AND problem IS NULL"
    ))
    .fetch_all(ledger.pool())
    .await?;
    let mut continuity: HashMap<i64, Continuity> = HashMap::new();
    let accounts: HashSet<i64> = recorded.iter().map(|read| read.account_id).collect();
    for account in accounts {
        continuity.extend(continuity::of_account(ledger, account).await?);
    }
    let names: HashMap<i64, String> = crate::account_number::accounts(ledger)
        .await?
        .into_iter()
        .map(|account| (account.id, account.name))
        .collect();
    let placed: HashMap<i64, Placed> = archive::filed(ledger)
        .await?
        .into_iter()
        .map(|placed| (placed.document.id, placed))
        .collect();
    let mut statements: Vec<FlaggedStatement> = recorded
        .iter()
        .filter_map(|read| {
            let import = read.import(continuity.remove(&read.document_id).unwrap_or_default())?;
            let placed = placed.get(&read.document_id)?;
            let (filing, _) = placed.filed()?;
            import.flagged().then(|| FlaggedStatement {
                statement: placed.document.as_other_statement(),
                account_id: read.account_id,
                bank: filing.bank.clone(),
                account: names.get(&read.account_id).cloned().unwrap_or_default(),
                import,
            })
        })
        .collect();
    statements.sort_by(|a, b| {
        let key = |flagged: &FlaggedStatement| {
            (
                flagged.bank.clone(),
                flagged.account.clone(),
                flagged.statement.period.end.clone(),
                flagged.statement.period.start.clone(),
                flagged.statement.id,
            )
        };
        key(a).cmp(&key(b))
    });
    let mut depots = super::dnb_ask::mismatches(ledger).await?;
    depots.extend(super::union_depot::mismatches(ledger).await?);
    depots.extend(super::ing_depot::gains(ledger).await?);
    depots.sort_by(|a, b| a.document.cmp(&b.document).then(a.day.cmp(&b.day)));
    Ok(FlaggedStatements { statements, depots })
}

/// GET [`my_money_types::FLAGGED_PATH`].
pub async fn list_flagged(State(ledger): State<Ledger>) -> Response {
    match flagged(&ledger).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => {
            tracing::error!("Listing the flagged statements failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// How many statements are filed but not imported: an importer could not
/// read them in full, or they overlap another in part.
pub async fn not_imported_count(ledger: &Ledger) -> sqlx::Result<u64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM statement_import WHERE problem IS NOT NULL) \
              + (SELECT count(*) FROM statement_set_aside WHERE overlaps IS NOT NULL)",
    )
    .fetch_one(ledger.pool())
    .await?;
    Ok(count as u64)
}

/// GET [`my_money_types::NOT_IMPORTED_PATH`].
pub async fn not_imported(State(ledger): State<Ledger>) -> Response {
    match read_not_imported(&ledger).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => {
            tracing::error!("Listing the statements not imported failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The statements filed but not imported, by their period's end, then as
/// uploaded.
async fn read_not_imported(ledger: &Ledger) -> anyhow::Result<NotImported> {
    let recorded: Vec<Recorded> = sqlx::query_as(&format!("{RECORDED} WHERE problem IS NOT NULL"))
        .fetch_all(ledger.pool())
        .await?;
    let mut why: Vec<(i64, ImportProblem)> = recorded
        .iter()
        .filter_map(|recorded| Some((recorded.document_id, recorded.problem()?)))
        .collect();
    let overlapping: Vec<RecordedSetAside> =
        sqlx::query_as("SELECT * FROM statement_set_aside WHERE overlaps IS NOT NULL")
            .fetch_all(ledger.pool())
            .await?;
    for set_aside in overlapping {
        if let Some((_, other)) = set_aside.read(ledger).await? {
            why.push((set_aside.document_id, ImportProblem::Overlaps(other)));
        }
    }
    let mut statements = Vec::new();
    for (id, problem) in why {
        let Some(placed) = archive::placed(ledger, id).await? else {
            continue;
        };
        let Some((filing, _)) = placed.filed() else {
            continue;
        };
        let (filing, document) = (filing.clone(), &placed.document);
        statements.push((
            document.period_end.clone().unwrap_or_default(),
            StatementNotImported {
                id: document.id,
                filing,
                problem,
            },
        ));
    }
    statements.sort_by(|a, b| (&a.0, a.1.id).cmp(&(&b.0, b.1.id)));
    Ok(NotImported {
        statements: statements.into_iter().map(|(_, s)| s).collect(),
    })
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use crate::test_app::*;
    use my_money_types::{
        AccountNumber, ArchivedDocument, Facts, Filing, ImportProblem, Incomplete, Kind, Misread,
        Money, NOT_IMPORTED_PATH, NotImported, Outcome, Overview, Period, StatementImport, Suspect,
        THINGS_TO_DO_PATH, ThingToDo, ThingsToDo, TransactionPage, account_number_path,
        document_path, filing_path, transactions_path,
    };

    fn dnb_current() -> Filing {
        Filing {
            bank: "DNB".into(),
            account: Some("DNB brukskonto".into()),
            kind: Kind::Statement(Period {
                start: Some("2025-01-01".into()),
                end: "2025-01-31".into(),
            }),
        }
    }

    async fn account_id(app: &App, name: &str) -> i64 {
        let overview: Overview = get_json(app, my_money_types::OVERVIEW_PATH).await;
        overview
            .accounts()
            .find(|account| account.name == name)
            .unwrap_or_else(|| panic!("no account {name}"))
            .id
    }

    /// The first page of the account's transactions, newest first.
    async fn transactions(app: &App, name: &str) -> TransactionPage {
        get_json(app, &transactions_path(account_id(app, name).await)).await
    }

    async fn things_to_do(app: &App) -> Vec<ThingToDo> {
        let things: ThingsToDo = get_json(app, THINGS_TO_DO_PATH).await;
        things.lines
    }

    #[tokio::test]
    async fn a_statement_is_imported_as_it_is_filed_and_its_line_says_how_many_transactions() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert_eq!(
            lines[0].outcome,
            Outcome::Imported {
                filing: dnb_current(),
                transactions: 18
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_accounts_transactions_have_the_statements_dates_amounts_texts_and_facts() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let page = transactions(&app, "DNB brukskonto").await;

        assert_eq!(page.rows.len(), 18);
        assert_eq!(page.account.balance, 33_952_25 - 12_345_67);
        let newest = &page.rows[0];
        assert_eq!(
            (newest.date.as_str(), newest.amount, newest.balance),
            ("2025-01-31", -472_91, 33_952_25 - 12_345_67)
        );
        assert_eq!(
            newest.statement_text.as_deref(),
            Some("Giro nr. 329\nIshavskraft AS\nAvtalegiro\n323006101296777")
        );
        let card = page.rows.iter().find(|row| row.amount == -245_58).unwrap();
        assert_eq!(card.date, "2025-01-23");
        assert_eq!(
            card.facts,
            Facts {
                date_of_use: Some("2025-01-22".into()),
                value_date: Some("2025-01-23".into()),
                original: Some(Money {
                    currency: "EUR".into(),
                    amount: 20_22
                }),
                exchange_rate: Some("12.1454".into()),
                archive_reference: Some("785113779".into()),
                ..Facts::default()
            }
        );
        let refund = page.rows.iter().find(|row| row.amount == 898_00).unwrap();
        assert_eq!(refund.facts.reference.as_deref(), Some("22553607"));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_statement_keeps_its_number_balances_and_the_importer_that_read_it() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let opened: ArchivedDocument = get_json(
            &app,
            &document_path(id_of(&app, &sample("dnb-current")).await),
        )
        .await;

        let nok = |amount| Money {
            currency: "NOK".into(),
            amount,
        };
        assert_eq!(
            opened.import,
            Some(StatementImport::Imported {
                number: Some(1),
                opening: nok(12_345_67),
                closing: nok(33_952_25),
                transactions: 18,
                importer: "dnb-2".into(),
                incomplete: None,
                discontinuity: None,
                against_kmymoney: None,
                unreconciled: Vec::new(),
            })
        );
        app.ledger.close().await.unwrap();
    }

    fn nok(amount: i64) -> Money {
        Money {
            currency: "NOK".into(),
            amount,
        }
    }

    /// What the statement `pdf` shows in the archive of what was read.
    async fn import_shown(app: &App, pdf: &[u8]) -> StatementImport {
        let opened: ArchivedDocument = get_json(app, &document_path(id_of(app, pdf).await)).await;
        opened.import.expect("read by an importer")
    }

    /// By how much the statement `pdf` does not add up, in cents of NOK, as
    /// it shows (US-31).
    async fn difference(app: &App, pdf: &[u8]) -> Option<i64> {
        incomplete(app, pdf).await.map(|incomplete| {
            assert_eq!(incomplete.difference.currency, "NOK");
            incomplete.difference.amount
        })
    }

    /// How the statement `pdf` shows it does not add up (US-31, US-34).
    async fn incomplete(app: &App, pdf: &[u8]) -> Option<Incomplete> {
        match import_shown(app, pdf).await {
            StatementImport::Imported { incomplete, .. } => incomplete,
            other => panic!("not imported: {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_statement_off_by_one_of_its_transactions_names_it_as_likely_read_twice() {
        let app = app(&history(accounts())).await;
        // The card payment of 43,00 read as 93,00: 50,00 too much out, as
        // much as another payment.
        let misread = changed("dnb-current", "43,00", "93,00");

        upload(&app, &[("januar.pdf", &misread)]).await;

        assert_eq!(
            incomplete(&app, &misread).await,
            Some(Incomplete {
                difference: nok(50_00),
                likely: Some(Misread::ReadTwice(Suspect {
                    date: "2025-01-13".into(),
                    statement_text: Some("Overføring\nOla Hansen\nTpp: Vipps Mobilepay AS".into()),
                    amount: nok(-50_00),
                })),
            })
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_transactions_of_a_statement_that_does_not_add_up_are_marked_as_possibly_changing()
    {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &misread_by_a_cent())]).await;

        let page = transactions(&app, "DNB brukskonto").await;

        assert_eq!(page.rows.len(), 18);
        assert!(
            page.rows.iter().all(|row| row.possibly_changing),
            "{page:?}"
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_transactions_of_a_statement_that_adds_up_are_not_marked() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let page = transactions(&app, "DNB brukskonto").await;

        assert!(
            page.rows.iter().all(|row| !row.possibly_changing),
            "{page:?}"
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_off_by_no_transaction_is_likely_missing_one() {
        let app = app(&history(accounts())).await;
        let misread = misread_by_a_cent();

        upload(&app, &[("januar.pdf", &misread)]).await;

        assert_eq!(
            incomplete(&app, &misread).await.and_then(|i| i.likely),
            Some(Misread::NotRead)
        );
        app.ledger.close().await.unwrap();
    }

    /// The DNB current account sample, its first card payment misread by a
    /// cent more: its transactions miss its closing balance by a cent.
    fn misread_by_a_cent() -> Vec<u8> {
        changed("dnb-current", "43,00", "43,01")
    }

    #[tokio::test]
    async fn a_statement_whose_transactions_miss_its_closing_balance_is_imported_and_flagged() {
        let app = app(&history(accounts())).await;
        let misread = misread_by_a_cent();

        let lines = upload(&app, &[("januar.pdf", &misread)]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 18,
                    ..
                }
            ),
            "{lines:?}"
        );
        assert_eq!(difference(&app, &misread).await, Some(1));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_transactions_before_the_cutover_count_when_checking_a_statement_starting_before_it()
     {
        let app = app(&history(accounts())).await;
        let straddling = changed_all(
            "dnb-current",
            &[
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 30.11.2024",
                ),
                ("01.01.25  03.01.25", "01.12.24  03.12.24"),
            ],
        );

        upload(&app, &[("januar.pdf", &straddling)]).await;

        assert_eq!(difference(&app, &straddling).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_imported_before_the_check_is_checked_keeping_its_transactions() {
        let app = app(&history(accounts())).await;
        let misread = misread_by_a_cent();
        upload(&app, &[("januar.pdf", &misread)]).await;
        let before = transactions(&app, "DNB brukskonto").await;
        // As it was imported before the check was there.
        sqlx::query("UPDATE statement_import SET difference = NULL")
            .execute(app.ledger.pool())
            .await
            .unwrap();

        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(difference(&app, &misread).await, Some(1));
        assert_eq!(transactions(&app, "DNB brukskonto").await, before);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_an_older_importer_read_is_checked_only_when_read_again() {
        let app = app(&history(accounts())).await;
        let misread = misread_by_a_cent();
        upload(&app, &[("januar.pdf", &misread)]).await;
        // As an older importer read it, before the check was there.
        sqlx::query("UPDATE statement_import SET difference = NULL, importer = 'dnb-1'")
            .execute(app.ledger.pool())
            .await
            .unwrap();

        app.ledger.change(async |_| Ok(())).await.unwrap();
        assert_eq!(difference(&app, &misread).await, None);

        request(&app, "POST", my_money_types::READ_AGAIN_PATH, None).await;
        assert_eq!(difference(&app, &misread).await, Some(1));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_the_importer_cannot_read_in_full_is_filed_not_imported_and_listed() {
        let app = app(&history(accounts())).await;
        let misprinted = changed("dnb-current", "03.01.25", "O3.01.25");

        let lines = upload(&app, &[("januar.pdf", &misprinted)]).await;

        let problem = ImportProblem::Line("01.01.25 O3.01.25 Visa 43,00 03.01.25 785113770".into());
        assert_eq!(
            lines[0].outcome,
            Outcome::NotImported {
                filing: dnb_current(),
                problem: problem.clone(),
            }
        );
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        assert!(
            things_to_do(&app)
                .await
                .contains(&ThingToDo::NotImported { statements: 1 })
        );
        let listed: NotImported = get_json(&app, NOT_IMPORTED_PATH).await;
        assert_eq!(listed.statements.len(), 1);
        assert_eq!(
            (
                listed.statements[0].id,
                &listed.statements[0].filing,
                &listed.statements[0].problem
            ),
            (id_of(&app, &misprinted).await, &dnb_current(), &problem)
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn without_statements_not_imported_there_is_no_such_line() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert!(
            !things_to_do(&app)
                .await
                .iter()
                .any(|line| matches!(line, ThingToDo::NotImported { .. }))
        );
        let listed: NotImported = get_json(&app, NOT_IMPORTED_PATH).await;
        assert_eq!(listed.statements, vec![]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn statements_ending_before_2025_are_only_filed() {
        let app = app(&history(accounts())).await;
        let december = changed(
            "dnb-current",
            "Ny saldo per 31.01.2025",
            "Ny saldo per 31.12.2024",
        );
        let december = {
            // Its period then starts a month earlier too.
            let from = b"Saldo forrige utskrift 31.12.2024";
            let at = december
                .windows(from.len())
                .position(|w| w == from)
                .unwrap();
            let mut bytes = december;
            bytes[at..at + from.len()].copy_from_slice(b"Saldo forrige utskrift 30.11.2024");
            bytes
        };

        let lines = upload(
            &app,
            &[("desember.pdf", &december), ("dkb.pdf", &sample("dkb-new"))],
        )
        .await;

        assert!(matches!(lines[0].outcome, Outcome::Filed(_)), "{lines:?}");
        assert!(matches!(lines[1].outcome, Outcome::Filed(_)), "{lines:?}");
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        assert_eq!(transactions(&app, "DKB-Cash").await.rows, vec![]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn of_a_statement_starting_before_2025_only_the_transactions_from_2025_are_imported() {
        let app = app(&history(accounts())).await;
        // The period starts in December, its first transaction booked then.
        let mut straddling = changed(
            "dnb-current",
            "Saldo forrige utskrift 31.12.2024",
            "Saldo forrige utskrift 30.11.2024",
        );
        let from = b"01.01.25  03.01.25";
        let at = straddling
            .windows(from.len())
            .position(|w| w == from)
            .unwrap();
        straddling[at..at + from.len()].copy_from_slice(b"01.12.24  03.12.24");

        let lines = upload(&app, &[("januar.pdf", &straddling)]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 17,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "DNB brukskonto").await;
        assert!(
            page.rows
                .iter()
                .all(|row| row.date.as_str() >= "2025-01-01")
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_savings_account_statement_over_a_year_is_imported_as_it_is_filed() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("sparing.pdf", &sample("dnb-savings"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 4,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "DNB Sparekonto Pluss").await;
        let rows: Vec<(&str, i64)> = page
            .rows
            .iter()
            .map(|row| (row.date.as_str(), row.amount))
            .collect();
        assert_eq!(
            rows,
            [
                ("2025-12-31", 52_250_00),
                ("2025-09-11", -1_250_000_00),
                ("2025-09-11", 1_200_000_00),
                ("2025-04-01", 50_000_00),
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_fixed_term_deposits_first_statement_is_imported_as_it_is_filed() {
        let mut accounts = accounts();
        accounts.push(account(
            "DNB Fastrenteinnskudd",
            "DNB",
            Some("1234.60.55556"),
        ));
        let app = app(&history(accounts)).await;

        let lines = upload(&app, &[("fastrente.pdf", &sample("dnb-fastrente"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 2,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "DNB Fastrenteinnskudd").await;
        assert_eq!(page.account.balance, 76_538_63);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_savings_account_statement_filed_while_no_importer_read_it_is_read_from_the_archive()
    {
        let app = app(&history(accounts())).await;
        upload(&app, &[("sparing.pdf", &sample("dnb-savings"))]).await;
        // As it was filed before DNB's importer read savings accounts.
        let document = id_of(&app, &sample("dnb-savings")).await;
        let account = account_id(&app, "DNB Sparekonto Pluss").await;
        super::forget(&app.ledger, document).await.unwrap();
        sqlx::query(
            "INSERT INTO statement_import (document_id, account_id, no_importer_among) \
             VALUES (?, ?, 'dnb-1')",
        )
        .bind(document)
        .bind(account)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(
            transactions(&app, "DNB Sparekonto Pluss").await.rows.len(),
            4
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_n26_statement_is_imported_as_it_is_filed() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("n26.pdf", &sample("n26"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 8,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "N26 Konto").await;
        assert_eq!(page.account.balance, 1_114_01 - 1_000_00);
        assert_eq!(page.rows[0].date, "2025-01-31");
        // What its importer picks out comes back with each transaction.
        let card = page
            .rows
            .iter()
            .find(|row| row.date == "2025-01-04")
            .unwrap();
        assert_eq!(
            (
                card.facts.other_party.as_deref(),
                card.facts.kind.as_deref(),
                card.facts.bank_category.as_deref()
            ),
            (
                Some("REWE Markt GmbH"),
                Some("Mastercard"),
                Some("Lebensmittel")
            )
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_n26_statement_filed_while_no_importer_read_it_is_read_from_the_archive() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("n26.pdf", &sample("n26"))]).await;
        // As it was filed before N26's importer was there.
        let document = id_of(&app, &sample("n26")).await;
        let account = account_id(&app, "N26 Konto").await;
        super::forget(&app.ledger, document).await.unwrap();
        sqlx::query(
            "INSERT INTO statement_import (document_id, account_id, no_importer_among) \
             VALUES (?, ?, 'dnb-2')",
        )
        .bind(document)
        .bind(account)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(transactions(&app, "N26 Konto").await.rows.len(), 8);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn of_a_dkb_statement_from_2024_into_2025_only_the_transactions_from_2025_are_imported() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("dkb.pdf", &sample("dkb-turn"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 1,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "DKB-Cash").await;
        let rows: Vec<(&str, i64)> = page
            .rows
            .iter()
            .map(|row| (row.date.as_str(), row.amount))
            .collect();
        assert_eq!(rows, [("2025-01-02", -23_45)]);
        assert_eq!(
            (
                page.rows[0].facts.kind.as_deref(),
                page.rows[0].facts.date_of_use.as_deref()
            ),
            (Some("Kartenzahlung"), Some("2024-12-30"))
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_dkb_statement_filed_while_no_importer_read_it_is_read_from_the_archive() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("dkb.pdf", &sample("dkb-turn"))]).await;
        // As it was filed before DKB's importer was there.
        let document = id_of(&app, &sample("dkb-turn")).await;
        let account = account_id(&app, "DKB-Cash").await;
        super::forget(&app.ledger, document).await.unwrap();
        sqlx::query(
            "INSERT INTO statement_import (document_id, account_id, no_importer_among) \
             VALUES (?, ?, 'dnb-2 n26-1')",
        )
        .bind(document)
        .bind(account)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(transactions(&app, "DKB-Cash").await.rows.len(), 1);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_bhw_yearly_statement_from_2025_is_imported_as_it_is_filed() {
        // The 2025 statement opens with 2.000,00.
        let app = app(&history_with_bhw(2_000_00)).await;

        let lines = upload(&app, &[("bhw.pdf", &sample("bhw-2025"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 4,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "BHW Dispo maXX").await;
        assert_eq!(page.account.balance, 3_371_37);
        let rows: Vec<(&str, i64)> = page
            .rows
            .iter()
            .map(|row| (row.date.as_str(), row.amount))
            .collect();
        assert_eq!(
            rows,
            [
                ("2025-12-30", 21_37),
                ("2025-12-30", 450_00),
                ("2025-02-28", 450_00),
                ("2025-01-31", 450_00),
                ("2024-12-31", 2_000_00),
            ]
        );
        let opened: ArchivedDocument =
            get_json(&app, &document_path(id_of(&app, &sample("bhw-2025")).await)).await;
        assert!(
            matches!(
                opened.import,
                Some(StatementImport::Imported {
                    incomplete: None,
                    against_kmymoney: None,
                    discontinuity: None,
                    ..
                })
            ),
            "{:?}",
            opened.import
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_bhw_statement_opening_with_another_balance_than_kmymoneys_is_flagged() {
        let app = app(&history_with_bhw(1_999_00)).await;

        upload(&app, &[("bhw.pdf", &sample("bhw-2025"))]).await;

        let opened: ArchivedDocument =
            get_json(&app, &document_path(id_of(&app, &sample("bhw-2025")).await)).await;
        match opened.import {
            Some(StatementImport::Imported {
                against_kmymoney: Some(against),
                ..
            }) => assert_eq!(
                against.difference,
                Money {
                    currency: "EUR".into(),
                    amount: 1_00
                }
            ),
            other => panic!("not flagged: {other:?}"),
        }
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_bhw_yearly_statement_ending_before_2025_is_only_filed() {
        let app = app(&history_with_bhw(0)).await;

        let lines = upload(&app, &[("bhw.pdf", &sample("bhw-2021"))]).await;

        match &lines[0].outcome {
            Outcome::Filed(filing) => {
                assert_eq!(filing.account.as_deref(), Some("BHW Dispo maXX"))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(transactions(&app, "BHW Dispo maXX").await.rows.len(), 1);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_bhw_statement_filed_while_no_importer_read_it_is_read_from_the_archive() {
        let app = app(&history_with_bhw(2_000_00)).await;
        upload(&app, &[("bhw.pdf", &sample("bhw-2025"))]).await;
        // As it was filed before BHW's importer was there.
        let document = id_of(&app, &sample("bhw-2025")).await;
        let account = account_id(&app, "BHW Dispo maXX").await;
        super::forget(&app.ledger, document).await.unwrap();
        sqlx::query(
            "INSERT INTO statement_import (document_id, account_id, no_importer_among) \
             VALUES (?, ?, 'dnb-2 n26-1 dkb-2')",
        )
        .bind(document)
        .bind(account)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(transactions(&app, "BHW Dispo maXX").await.rows.len(), 5);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_filed_by_hand_is_only_filed() {
        let app = app(&history(accounts())).await;
        // Not recognized: its bank's BIC misprinted.
        let unrecognized = changed("dnb-current", "DNBANOKKXXX", "DNBANOKKXXY");
        upload(&app, &[("januar.pdf", &unrecognized)]).await;
        let how = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"statement": {"start": "2025-01-01", "end": "2025-01-31"}},
        });

        let response = request(
            &app,
            "POST",
            &filing_path(id_of(&app, &unrecognized).await),
            Some(&how),
        )
        .await;

        assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn statements_in_the_archive_are_read_from_it_once() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        // Converting again replaces all transactions, the imported ones
        // too, as before this importer was there.
        crate::conversion::put(&app.ledger, &history(accounts()))
            .await
            .unwrap();
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);

        app.ledger.change(async |_| Ok(())).await.unwrap();
        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(transactions(&app, "DNB brukskonto").await.rows.len(), 18);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_corrected_number_takes_the_imported_transactions_with_the_statement() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let set = |number: &str| {
            serde_json::to_value(AccountNumber {
                number: Some(number.into()),
                iban: None,
            })
            .unwrap()
        };

        // The statement's number moves from one account to another.
        let current = account_id(&app, "DNB brukskonto").await;
        let response = request(
            &app,
            "PUT",
            &account_number_path(current),
            Some(&set("1234.56.00000")),
        )
        .await;
        assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        let cash = account_id(&app, "Bargeld").await;
        request(
            &app,
            "PUT",
            &account_number_path(cash),
            Some(&set("1234.56.78903")),
        )
        .await;

        assert_eq!(transactions(&app, "Bargeld").await.rows.len(), 18);
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        app.ledger.close().await.unwrap();
    }
}
