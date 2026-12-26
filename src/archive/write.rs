//! What changes the archive (ADR-0009): recording what the recognizer read
//! of a document, uploaded or read again; filing one by hand, sending one
//! back to the list to file, deleting one; keeping a statement's issue date.
//! Each is made within a change to the ledger, and only here are the
//! documents' rows written and their files moved.

use my_money_types::{DocumentType, FilingProblem, Kind, Period};

use super::{
    Document, Placed, accounts, bank_document_path, by_hand_path, free_path, move_file, placed,
    remove_file, statement_path, store, to_file_path, with_hash,
};
use crate::ledger::Changing;
use crate::recognition::{Recognized, Statement};

/// What the app read of a document it recognized, as it is recorded.
pub(super) struct Read<'a> {
    pub kind: &'static str,
    pub bank: &'static str,
    pub number: Option<&'a str>,
    pub iban: Option<&'a str>,
    pub period: Option<&'a Period>,
    pub date: Option<&'a str>,
    pub document_type: Option<DocumentType>,
    pub issued: Option<&'a str>,
    pub recognizer: &'static str,
    /// The depot a statement names beside its account (US-92).
    pub depot_number: Option<&'a str>,
    /// Whether it is a bank document of a depot, by the number it names
    /// (US-85).
    pub of_depot: bool,
}

impl<'a> Read<'a> {
    fn of(recognized: &'a Recognized) -> Read<'a> {
        match recognized {
            Recognized::Statement(statement) => Read {
                kind: "statement",
                bank: statement.bank.name(),
                number: Some(&statement.number),
                // Empty where it prints none: it is filed by its number (US-79).
                iban: Some(&statement.iban),
                period: Some(&statement.period),
                date: None,
                document_type: None,
                issued: Some(&statement.issued),
                recognizer: statement.bank.recognizer(),
                depot_number: statement.depot.as_ref().map(|depot| depot.number.as_str()),
                of_depot: false,
            },
            Recognized::BankDocument(document) => Read {
                kind: "bank_document",
                bank: document.bank.name(),
                number: document.account.as_ref().map(|a| a.number.as_str()),
                iban: document.account.as_ref().and_then(|a| a.iban.as_deref()),
                period: None,
                date: Some(&document.date),
                document_type: Some(document.document_type),
                issued: None,
                recognizer: document.bank.recognizer(),
                depot_number: None,
                of_depot: document.account.as_ref().is_some_and(|a| a.depot),
            },
        }
    }

    /// Where it goes in the archive: a statement by its bank, IBAN (or its
    /// number, if it prints none) and period, a bank document by its bank,
    /// the number it names and its date.
    fn place(&self) -> String {
        match self.period {
            Some(period) => statement_path(
                self.bank,
                self.iban
                    .filter(|iban| !iban.is_empty())
                    .or(self.number)
                    .unwrap_or_default(),
                period,
            ),
            None => bank_document_path(
                self.bank,
                self.number,
                self.date.unwrap_or_default(),
                self.document_type.unwrap_or(DocumentType::Letter),
            ),
        }
    }

    /// Whether `document` was read as this already.
    fn is_of(&self, document: &Document) -> bool {
        document.filing.as_deref() == Some("read")
            && document.kind.as_deref() == Some(self.kind)
            && document.bank.as_deref() == Some(self.bank)
            && document.number.as_deref() == self.number
            && document.iban.as_deref() == self.iban
            && document.period_start.as_ref() == self.period.and_then(|p| p.start.as_ref())
            && document.period_end.as_deref() == self.period.map(|p| p.end.as_str())
            && document.date.as_deref() == self.date
            && document.document_type.as_deref() == self.document_type.map(DocumentType::code)
            && document.issued.as_deref() == self.issued
            && document.depot_number.as_deref() == self.depot_number
            && document.of_depot == self.of_depot
    }
}

/// A document to record what the recognizer read of.
pub enum Source<'a> {
    /// Just uploaded: the name of its file on the device it came from, its
    /// bytes and their hash.
    Upload {
        file: &'a str,
        bytes: &'a [u8],
        sha256: &'a [u8],
    },
    /// In the archive, read again (US-28).
    Archived(&'a Document),
}

/// What became of a document whose recognition was recorded.
#[derive(Debug)]
pub enum Recorded {
    /// An upload kept already: the same bytes, or a statement of the same
    /// account and period (US-18); nothing was recorded.
    AlreadyThere(Placed),
    /// Recorded, and placed as it is now; whether what was read of it, and
    /// so its place, changed.
    Recorded { placed: Placed, changed: bool },
}

/// Records what the recognizer read of a document (US-17 to US-21, US-28):
/// a statement goes under its bank, IBAN and period, a bank document under
/// its bank, the number it names and its date, and one not recognized into
/// the list to file. An upload already there is not kept again. A document
/// in the archive no longer recognized goes into the list to file, keeping
/// what was read of it, to tell how it was filed.
pub async fn record(
    ledger: &Changing<'_>,
    source: Source<'_>,
    recognized: Option<&Recognized>,
) -> anyhow::Result<Recorded> {
    let read = recognized.map(Read::of);
    match source {
        Source::Upload {
            file,
            bytes,
            sha256,
        } => {
            let statement = match recognized {
                Some(Recognized::Statement(statement)) => Some(statement),
                _ => None,
            };
            if let Some(placed) = already_there(ledger, sha256, statement).await? {
                return Ok(Recorded::AlreadyThere(placed));
            }
            let place = match &read {
                Some(read) => read.place(),
                None => to_file_path(sha256),
            };
            // A document filed by hand may be at that place already.
            let path = free_path(ledger, &place, None).await?;
            store(ledger, &path, bytes, file, sha256, read.as_ref()).await?;
            let placed = with_hash(ledger, sha256)
                .await?
                .ok_or_else(|| anyhow::anyhow!("the document just stored is gone"))?;
            Ok(Recorded::Recorded {
                placed,
                changed: true,
            })
        }
        Source::Archived(document) => {
            let changed = !read.as_ref().is_some_and(|read| read.is_of(document));
            let place = match &read {
                _ if !changed => document.path.clone(),
                Some(read) => read.place(),
                None => to_file_path(&document.sha256),
            };
            let path = free_path(ledger, &place, Some(&document.path)).await?;
            move_file(ledger, &document.path, &path, || async {
                match &read {
                    Some(read) => {
                        sqlx::query(
                            "UPDATE document SET filing = 'read', kind = ?, bank = ?, number = ?, \
                                    iban = ?, period_start = ?, period_end = ?, date = ?, \
                                    document_type = ?, issued = ?, recognizer = ?, \
                                    depot_number = ?, of_depot = ?, path = ? \
                             WHERE id = ?",
                        )
                        .bind(read.kind)
                        .bind(read.bank)
                        .bind(read.number)
                        .bind(read.iban)
                        .bind(read.period.and_then(|p| p.start.as_deref()))
                        .bind(read.period.map(|p| p.end.as_str()))
                        .bind(read.date)
                        .bind(read.document_type.map(DocumentType::code))
                        .bind(read.issued)
                        .bind(read.recognizer)
                        .bind(read.depot_number)
                        .bind(read.of_depot)
                        .bind(&path)
                        .bind(document.id)
                        .execute(ledger.pool())
                        .await?
                    }
                    None => {
                        sqlx::query(
                            "UPDATE document SET filing = NULL, recognizer = NULL, path = ? \
                             WHERE id = ?",
                        )
                        .bind(&path)
                        .bind(document.id)
                        .execute(ledger.pool())
                        .await?
                    }
                };
                Ok(())
            })
            .await?;
            let placed = placed(ledger, document.id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("the document {} is gone", document.id))?;
            Ok(Recorded::Recorded { placed, changed })
        }
    }
}

/// The document kept already for an upload whose content hashes to
/// `sha256`: the same bytes are the same document, whatever it is filed as
/// now, and a `statement` of the same account and period is the same
/// statement (US-18), filed or in the list to file (US-19). A bank document
/// is the same only as the same bytes (US-21).
async fn already_there(
    ledger: &Changing<'_>,
    sha256: &[u8],
    statement: Option<&Statement>,
) -> anyhow::Result<Option<Placed>> {
    // A statement printing no IBAN is of the account by its number.
    let (iban, start, end) = match statement {
        Some(statement) => (
            Some(statement.account_key()),
            statement.period.start.as_deref(),
            Some(statement.period.end.as_str()),
        ),
        None => (None, None, None),
    };
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM document WHERE sha256 = ? \
            OR (kind = 'statement' AND (CASE iban WHEN '' THEN number ELSE iban END) = ? \
                AND ifnull(period_start, '') = ifnull(?, '') AND period_end = ?) \
         ORDER BY sha256 = ? DESC LIMIT 1",
    )
    .bind(sha256)
    .bind(iban)
    .bind(start)
    .bind(end)
    .bind(sha256)
    .fetch_optional(ledger.pool())
    .await?;
    Ok(match id {
        Some(id) => placed(ledger, id).await?,
        None => None,
    })
}

/// Keeps the issue date of the statement `id`, read from it (US-27).
pub async fn record_issued(
    ledger: &Changing<'_>,
    id: i64,
    issued: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE document SET issued = ? WHERE id = ?")
        .bind(issued)
        .bind(id)
        .execute(ledger.pool())
        .await?;
    Ok(())
}

/// Why a document was not filed, sent back or deleted.
#[derive(Debug, PartialEq)]
pub enum NotDone {
    NoSuchDocument,
    /// Not where it would have to be: sent back while in the list, deleted
    /// while filed, or a statement the app recognized, filed by what it
    /// prints, filed or sent back by hand.
    NotThere,
    Problem(FilingProblem),
}

/// Files the document `id` as the owner says (US-19, US-21): one the app did
/// not recognize, or a bank document it did whose number no account has,
/// under `bank`, the account named `account` or none, as `kind`; or refiles
/// one filed by hand or a recognized bank document (US-22), which is filed
/// by hand from then on. Never a statement the app recognized: its filing
/// is read from it. Only filed: a statement filed by hand is never imported.
/// Its file moves to its new place, or stays where it is if that is its
/// place still.
pub async fn file_by_hand(
    ledger: &Changing<'_>,
    id: i64,
    bank: &str,
    account: Option<&str>,
    kind: Kind,
) -> anyhow::Result<Result<(), NotDone>> {
    let Some(Placed { document, .. }) = placed(ledger, id).await? else {
        return Ok(Err(NotDone::NoSuchDocument));
    };
    if document.is_read_statement() {
        return Ok(Err(NotDone::Problem(FilingProblem::Invalid)));
    }
    let accounts = accounts(ledger).await?;
    let bank = bank.trim();
    let account = match account {
        None => None,
        Some(name) => match accounts.iter().find(|a| a.name == name) {
            Some(account) => Some(account),
            None => return Ok(Err(NotDone::Problem(FilingProblem::Invalid))),
        },
    };
    let dates_fit = match &kind {
        Kind::Statement(Period { start, end }) => {
            is_date(end)
                && start
                    .as_deref()
                    .is_none_or(|s| is_date(s) && s <= end.as_str())
        }
        Kind::BankDocument { date, .. } => is_date(date),
    };
    if bank.is_empty() || !dates_fit {
        return Ok(Err(NotDone::Problem(FilingProblem::Invalid)));
    }
    let path = free_path(
        ledger,
        &by_hand_path(bank, account, &kind),
        Some(&document.path),
    )
    .await?;
    let (kind_name, start, end, date, document_type) = match &kind {
        Kind::Statement(period) => (
            "statement",
            period.start.as_deref(),
            Some(period.end.as_str()),
            None,
            None,
        ),
        Kind::BankDocument {
            date,
            document_type,
        } => (
            "bank_document",
            None,
            None,
            Some(date.as_str()),
            document_type.map(DocumentType::code),
        ),
    };
    // What the app read of it is no longer what it is filed by.
    move_file(ledger, &document.path, &path, || async {
        sqlx::query(
            "UPDATE document SET filing = 'by_hand', kind = ?, bank = ?, account_id = ?, \
                                 account_name = ?, period_start = ?, period_end = ?, date = ?, \
                                 document_type = ?, number = NULL, iban = NULL, path = ? \
             WHERE id = ?",
        )
        .bind(kind_name)
        .bind(bank)
        .bind(account.map(|a| a.id))
        .bind(account.map(|a| a.name.as_str()))
        .bind(start)
        .bind(end)
        .bind(date)
        .bind(document_type)
        .bind(&path)
        .bind(document.id)
        .execute(ledger.pool())
        .await?;
        Ok(())
    })
    .await?;
    Ok(Ok(()))
}

/// Whether `text` is a real date, `YYYY-MM-DD`.
fn is_date(text: &str) -> bool {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    time::Date::parse(text, &format).is_ok()
}

/// Sends the filed document `id` back to the list to file (US-22), its file
/// and all, remembering how it was filed; never a statement the app
/// recognized, whose filing is read from it.
pub async fn send_back(ledger: &Changing<'_>, id: i64) -> anyhow::Result<Result<(), NotDone>> {
    let Some(placed) = placed(ledger, id).await? else {
        return Ok(Err(NotDone::NoSuchDocument));
    };
    let super::Where::Filed {
        filing: was,
        account,
    } = placed.place
    else {
        return Ok(Err(NotDone::NotThere));
    };
    let document = placed.document;
    if document.is_read_statement() {
        return Ok(Err(NotDone::NotThere));
    }
    let path = free_path(
        ledger,
        &to_file_path(&document.sha256),
        Some(&document.path),
    )
    .await?;
    move_file(ledger, &document.path, &path, || async {
        sqlx::query(
            "UPDATE document SET filing = NULL, bank = ?, account_id = ?, account_name = ?, \
                                 number = NULL, iban = NULL, path = ? \
             WHERE id = ?",
        )
        .bind(&was.bank)
        .bind(account)
        .bind(&was.account)
        .bind(&path)
        .bind(id)
        .execute(ledger.pool())
        .await?;
        Ok(())
    })
    .await?;
    Ok(Ok(()))
}

/// Removes the document `id` of the list to file, one uploaded by mistake,
/// file and all; never one filed.
pub async fn delete(ledger: &Changing<'_>, id: i64) -> anyhow::Result<Result<(), NotDone>> {
    let Some(placed) = placed(ledger, id).await? else {
        return Ok(Err(NotDone::NoSuchDocument));
    };
    if !placed.is_to_file() {
        return Ok(Err(NotDone::NotThere));
    }
    remove_file(ledger, &placed.document.path, || async {
        sqlx::query("DELETE FROM document WHERE id = ?")
            .bind(id)
            .execute(ledger.pool())
            .await?;
        Ok(())
    })
    .await?;
    Ok(Ok(()))
}

/// Records `recognized` for the document `id` as the recognizer `recognizer`
/// read it, an older one than the app has: how documents read before a
/// deploy are, for the tests of reading them again (US-28).
#[cfg(test)]
pub async fn record_as_read_by(
    ledger: &Changing<'_>,
    id: i64,
    recognized: &Recognized,
    recognizer: &str,
) -> anyhow::Result<()> {
    let document = placed(ledger, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no document {id}"))?
        .document;
    record(ledger, Source::Archived(&document), Some(recognized)).await?;
    sqlx::query("UPDATE document SET recognizer = ? WHERE id = ?")
        .bind(recognizer)
        .bind(id)
        .execute(ledger.pool())
        .await?;
    Ok(())
}

/// Forgets every statement's issue date: how statements filed before it was
/// kept are, for the tests of reading it (US-27).
#[cfg(test)]
pub async fn forget_issue_dates(ledger: &Changing<'_>) -> sqlx::Result<()> {
    sqlx::query("UPDATE document SET issued = NULL")
        .execute(ledger.pool())
        .await?;
    Ok(())
}
