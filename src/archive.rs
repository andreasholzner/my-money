//! The statement archive's documents (US-17 to US-21): each a file under the
//! archive's folder, and a row saying how it is filed. A recognized statement
//! is filed under the account whose number its own matches, found anew each
//! time: converting again replaces the accounts but not the archive; so is a
//! recognized bank document, or under its bank if it names no account. A
//! document the owner filed by hand is under the account of its id, or
//! none (ADR-0009). A document with no account to be under waits in the
//! list to file.

use std::io::Write;

use my_money_types::{DocumentType, Filing, Kind, OtherStatement, Period, Place, ReadDocument};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::account_number::{Account, account_of, accounts, depot_of, plain};
use crate::ledger::{Changing, Ledger};

mod write;

#[cfg(test)]
mod interface_tests;

pub use write::{
    NotDone, Recorded, Source, delete, file_by_hand, record, record_issued, send_back,
};
#[cfg(test)]
pub use write::{forget_issue_dates, record_as_read_by};

/// The archive's folder for documents not filed yet.
const TO_FILE_FOLDER: &str = "to-file";

/// A document, as recorded.
#[derive(Debug, sqlx::FromRow)]
pub struct Document {
    pub id: i64,
    /// Where its file is in the archive.
    pub path: String,
    pub sha256: Vec<u8>,
    pub uploaded_name: String,
    pub uploaded_at: String,
    /// `read`, `by_hand`, or `None` if not filed.
    filing: Option<String>,
    kind: Option<String>,
    pub bank: Option<String>,
    pub number: Option<String>,
    pub iban: Option<String>,
    /// Filed by hand under an account, or sent back from one: its id.
    account_id: Option<i64>,
    /// The name the account had then, to say how the document was filed
    /// once the account is gone; never what it is filed by (ADR-0009).
    account_name: Option<String>,
    pub period_start: Option<String>,
    pub period_end: Option<String>,
    date: Option<String>,
    /// A bank document's type, as [`DocumentType::code`] names it.
    document_type: Option<String>,
    /// A recognized statement's issue date (US-27); `None` until it is read
    /// for one filed before it was kept.
    pub issued: Option<String>,
    /// The recognizer and its version that read a recognized document, as
    /// [`crate::recognition::Bank::recognizer`] gives it (US-28).
    pub recognizer: Option<String>,
    /// The depot a recognized statement names beside its account, as it
    /// prints it (US-92).
    pub depot_number: Option<String>,
    /// Whether it is a recognized bank document of a depot: under the depot
    /// of its number only (US-85).
    pub of_depot: bool,
}

impl Document {
    /// Whether the app read its filing from it: a recognized statement or
    /// bank document.
    pub fn is_read(&self) -> bool {
        self.filing.as_deref() == Some("read")
    }

    /// Whether it is a statement, recognized or filed by hand as one.
    pub fn is_statement(&self) -> bool {
        self.kind.as_deref() == Some("statement")
    }

    /// Whether it is a statement the app recognized: one whose number no
    /// account has is filed by giving an account that number (US-19).
    pub fn is_read_statement(&self) -> bool {
        self.is_read() && self.kind.as_deref() == Some("statement")
    }

    /// Where it is, with the ledger's `accounts` as they are now.
    fn place(&self, accounts: &[Account]) -> Place {
        match self.filing.as_deref() {
            Some("read") => {
                let filed = |account: Option<&Account>| {
                    Place::Filed(Filing {
                        bank: self.bank.clone().unwrap_or_default(),
                        account: account.map(|account| account.name.clone()),
                        kind: self.kind(),
                    })
                };
                // A bank document that names no account is under its bank.
                let Some(number) = &self.number else {
                    return filed(None);
                };
                // A document of a depot is under the depot, never under an
                // account whose IBAN holds the depot's number (US-85).
                let account = if self.of_depot {
                    depot_of(accounts, number)
                } else {
                    account_of(accounts, number, self.iban(), self.is_statement())
                };
                match account {
                    // A statement of a depot's cash account waits for the
                    // depot too (US-92).
                    Some(_) if self.lacks_its_depot(accounts) => Place::ToFile(self.read()),
                    Some(account) => filed(Some(account)),
                    None => Place::ToFile(self.read()),
                }
            }
            Some(_) => match (self.filed_by_hand(accounts), self.account_of(accounts)) {
                // Under its account, or under no account if it was filed so.
                (Some(filing), Ok(_)) => Place::Filed(filing),
                _ => Place::ToFile(None),
            },
            None => Place::ToFile(None),
        }
    }

    /// How it is filed, and the account it is under, if any; `None` if it
    /// waits in the list to file. Under an account, it is at the account's
    /// bank as the ledger names it, whatever name the app read from the
    /// document: one bank, one name.
    fn filed_under<'a>(&self, accounts: &'a [Account]) -> Option<(Filing, Option<&'a Account>)> {
        let Place::Filed(mut filing) = self.place(accounts) else {
            return None;
        };
        let account = match self.filing.as_deref() {
            Some("read") => filing
                .account
                .as_ref()
                .and_then(|name| accounts.iter().find(|account| &account.name == name)),
            _ => self.account_of(accounts).ok().flatten(),
        };
        if let Some(bank) = account.and_then(|account| account.bank.clone()) {
            filing.bank = bank;
        }
        Some((filing, account))
    }

    /// How it was filed before it came into the list to file: by hand under
    /// an account the ledger has no more, or as it was filed until it was
    /// sent back (US-22).
    fn was(&self, accounts: &[Account]) -> Option<Filing> {
        match self.filing.as_deref() {
            Some("by_hand") => self.filed_by_hand(accounts),
            None => self.bank.as_ref().map(|bank| Filing {
                bank: bank.clone(),
                account: self.account_name_in(accounts),
                kind: self.kind(),
            }),
            _ => None,
        }
    }

    /// How the owner filed it by hand, if they did.
    fn filed_by_hand(&self, accounts: &[Account]) -> Option<Filing> {
        (self.filing.as_deref() == Some("by_hand")).then(|| Filing {
            bank: self.bank.clone().unwrap_or_default(),
            account: self.account_name_in(accounts),
            kind: self.kind(),
        })
    }

    /// The account it was filed under by hand or sent back from: `Ok(None)`
    /// if none, `Err(())` if the ledger has it no more.
    fn account_of<'a>(&self, accounts: &'a [Account]) -> Result<Option<&'a Account>, ()> {
        match (self.account_id, &self.account_name) {
            (None, None) => Ok(None),
            (Some(id), _) => accounts
                .iter()
                .find(|account| account.id == id)
                .map(Some)
                .ok_or(()),
            (None, Some(_)) => Err(()),
        }
    }

    /// The name of the account it was filed under by hand or sent back from:
    /// as the account has it now, or as it had it, once it is gone.
    fn account_name_in(&self, accounts: &[Account]) -> Option<String> {
        match self.account_of(accounts) {
            Ok(account) => account.map(|account| account.name.clone()),
            Err(()) => self.account_name.clone(),
        }
    }

    /// A recognized bank document's date, as read or filed.
    pub(crate) fn date(&self) -> Option<&str> {
        self.date.as_deref()
    }

    /// A recognized bank document's type, if it is one.
    pub(crate) fn document_type(&self) -> Option<DocumentType> {
        match self.kind() {
            Kind::BankDocument { document_type, .. } if self.is_read() => document_type,
            _ => None,
        }
    }

    /// What the app read of it, if it recognized it.
    pub fn read(&self) -> Option<ReadDocument> {
        self.is_read().then(|| ReadDocument {
            bank: self.bank.clone().unwrap_or_default(),
            number: self.number.clone().unwrap_or_default(),
            kind: self.kind(),
        })
    }

    /// Whether it names a depot the ledger does not have.
    fn lacks_its_depot(&self, accounts: &[Account]) -> bool {
        self.depot_number
            .as_deref()
            .is_some_and(|number| depot_of(accounts, number).is_none())
    }

    fn iban(&self) -> &str {
        self.iban.as_deref().unwrap_or_default()
    }

    /// What tells a statement's account: its IBAN, or its number where it
    /// prints none (US-79).
    fn account_key(&self) -> Option<&str> {
        self.iban
            .as_deref()
            .filter(|iban| !iban.is_empty())
            .or(self.number.as_deref())
    }

    /// Its period, as recognized or filed.
    fn period(&self) -> Period {
        Period {
            start: self.period_start.clone(),
            end: self.period_end.clone().unwrap_or_default(),
        }
    }

    /// The statement it is, as another statement names it (US-27).
    pub fn as_other_statement(&self) -> OtherStatement {
        OtherStatement {
            id: self.id,
            period: self.period(),
        }
    }

    fn kind(&self) -> Kind {
        match self.kind.as_deref() {
            Some("bank_document") => Kind::BankDocument {
                date: self.date.clone().unwrap_or_default(),
                document_type: self
                    .document_type
                    .as_deref()
                    .and_then(DocumentType::from_code),
            },
            _ => Kind::Statement(self.period()),
        }
    }
}

/// A document with its place under the accounts as they are now
/// (ADR-0009): what the archive's readers get, never working out the place
/// themselves.
#[derive(Debug)]
pub struct Placed {
    pub document: Document,
    pub place: Where,
    /// Its place as an upload's outcome tells it: at the bank read from
    /// the document.
    as_read: Place,
}

/// Where a document is.
#[derive(Debug, Clone, PartialEq)]
pub enum Where {
    /// Filed as `filing` says, under the account of the id `account`, or
    /// under its bank alone.
    Filed {
        filing: Filing,
        account: Option<i64>,
    },
    /// Waiting in the list to file: what the app read of it, if it
    /// recognized it, and how it was filed before, if it was (US-22).
    ToFile {
        read: Option<ReadDocument>,
        was: Option<Filing>,
    },
}

impl Placed {
    fn of(document: Document, accounts: &[Account]) -> Placed {
        let as_read = document.place(accounts);
        let place = match document.filed_under(accounts) {
            Some((filing, account)) => Where::Filed {
                filing,
                account: account.map(|account| account.id),
            },
            None => Where::ToFile {
                read: match &as_read {
                    Place::ToFile(read) => read.clone(),
                    Place::Filed(_) => None,
                },
                was: document.was(accounts),
            },
        };
        Placed {
            document,
            place,
            as_read,
        }
    }

    /// How it is filed and the id of the account it is under, if it is.
    pub fn filed(&self) -> Option<(&Filing, Option<i64>)> {
        match &self.place {
            Where::Filed { filing, account } => Some((filing, *account)),
            Where::ToFile { .. } => None,
        }
    }

    /// The id of the account it is filed under, if any.
    pub fn account(&self) -> Option<i64> {
        self.filed().and_then(|(_, account)| account)
    }

    pub fn is_to_file(&self) -> bool {
        matches!(self.place, Where::ToFile { .. })
    }

    /// Its place as an upload's outcome tells it: filed at the bank read
    /// from the document, where the archive's screens show the bank of the
    /// account it is under.
    pub fn as_place(&self) -> Place {
        self.as_read.clone()
    }
}

/// Every document, placed, oldest upload first.
pub async fn all(ledger: &Ledger) -> sqlx::Result<Vec<Placed>> {
    let accounts = accounts(ledger).await?;
    let documents: Vec<Document> =
        sqlx::query_as("SELECT * FROM document ORDER BY uploaded_at, id")
            .fetch_all(ledger.pool())
            .await?;
    Ok(documents
        .into_iter()
        .map(|document| Placed::of(document, &accounts))
        .collect())
}

/// Every document filed, oldest upload first.
pub async fn filed(ledger: &Ledger) -> sqlx::Result<Vec<Placed>> {
    let mut documents = all(ledger).await?;
    documents.retain(|document| !document.is_to_file());
    Ok(documents)
}

/// Every document that waits in the list to file, oldest upload first.
pub async fn to_file(ledger: &Ledger) -> sqlx::Result<Vec<Placed>> {
    let mut documents = all(ledger).await?;
    documents.retain(Placed::is_to_file);
    Ok(documents)
}

/// The banks the documents are of, as read from them or as the owner
/// filed them by hand, sent back ones too.
pub async fn banks(ledger: &Ledger) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar("SELECT DISTINCT bank FROM document WHERE bank IS NOT NULL")
        .fetch_all(ledger.pool())
        .await
}

/// The first of the statements in the list to file printing the number of
/// `statement`'s account: an account's statements wait in the list
/// together, and an account made from them starts where the earliest does
/// (US-19).
pub async fn first_waiting_like(
    ledger: &Ledger,
    statement: &Document,
) -> sqlx::Result<Option<Placed>> {
    let waiting = to_file(ledger).await?;
    let first = first_like(&waiting, statement).map(|placed| placed.document.id);
    Ok(waiting
        .into_iter()
        .find(|placed| Some(placed.document.id) == first))
}

/// The first of the statements among `waiting` printing the number of
/// `statement`'s account, as [`first_waiting_like`].
pub fn first_like<'a>(waiting: &'a [Placed], statement: &Document) -> Option<&'a Placed> {
    waiting_like(waiting, statement).into_iter().next()
}

/// The statements among `waiting` printing the number of `statement`'s
/// account, by period, the first first.
pub fn waiting_like<'a>(waiting: &'a [Placed], statement: &Document) -> Vec<&'a Placed> {
    let mut like: Vec<&Placed> = waiting
        .iter()
        .filter(|placed| {
            placed.is_to_file()
                && placed.document.is_read_statement()
                && placed.document.account_key() == statement.account_key()
        })
        .collect();
    like.sort_by_key(|placed| {
        (
            placed.document.period_start.is_some(),
            placed.document.period_start.clone(),
            placed.document.period_end.clone(),
        )
    });
    like
}

/// The document with `id`, placed, if there is one.
pub async fn placed(ledger: &Ledger, id: i64) -> sqlx::Result<Option<Placed>> {
    let document: Option<Document> = sqlx::query_as("SELECT * FROM document WHERE id = ?")
        .bind(id)
        .fetch_optional(ledger.pool())
        .await?;
    let Some(document) = document else {
        return Ok(None);
    };
    Ok(Some(Placed::of(document, &accounts(ledger).await?)))
}

/// The document whose bytes have the hash `sha256`, placed, if there is
/// one: the same bytes are the same document.
pub async fn with_hash(ledger: &Ledger, sha256: &[u8]) -> sqlx::Result<Option<Placed>> {
    let document: Option<Document> = sqlx::query_as("SELECT * FROM document WHERE sha256 = ?")
        .bind(sha256)
        .fetch_optional(ledger.pool())
        .await?;
    let Some(document) = document else {
        return Ok(None);
    };
    Ok(Some(Placed::of(document, &accounts(ledger).await?)))
}

/// Where a recognized statement goes in the archive: by bank and IBAN,
/// named for its period, or for its last day if it is the account's first.
fn statement_path(bank: &str, iban: &str, period: &Period) -> String {
    format!("{bank}/{iban}/{}", period_name(period))
}

/// Where a recognized bank document goes in the archive: by bank and, if it
/// names one, by the account's number, named for its date and type.
fn bank_document_path(
    bank: &str,
    number: Option<&str>,
    date: &str,
    document_type: DocumentType,
) -> String {
    let name = bank_document_name(date, Some(document_type));
    match number {
        Some(number) => format!("{bank}/{}/{name}", folder_name(&plain(number))),
        None => format!("{bank}/{name}"),
    }
}

/// A bank document's file name: its date, and its type if it has one.
fn bank_document_name(date: &str, document_type: Option<DocumentType>) -> String {
    match document_type {
        Some(document_type) => format!("{date}_{}.pdf", document_type.code()),
        None => format!("{date}.pdf"),
    }
}

/// Where a document not filed yet goes: by its content, which is unique.
fn to_file_path(sha256: &[u8]) -> String {
    format!("{TO_FILE_FOLDER}/{}.pdf", hex::encode(&sha256[..8]))
}

fn period_name(period: &Period) -> String {
    match &period.start {
        Some(start) => format!("{start}_{}.pdf", period.end),
        None => format!("{}.pdf", period.end),
    }
}

/// Where a document filed by hand goes: by bank, then by account if it has
/// one, in the folder of its IBAN, else its number; an account with neither
/// has no folder, and its documents lie in its bank's (ADR-0009). Named for
/// its period or date. A name a folder cannot have is made into one it can.
fn by_hand_path(bank: &str, account: Option<&Account>, kind: &Kind) -> String {
    let name = match kind {
        Kind::Statement(period) => period_name(period),
        Kind::BankDocument {
            date,
            document_type,
        } => bank_document_name(date, *document_type),
    };
    let folder = account.and_then(|account| {
        [&account.iban, &account.number]
            .into_iter()
            .flatten()
            .map(|number| plain(number))
            .find(|number| !number.is_empty())
    });
    match folder {
        Some(folder) => format!("{}/{}/{name}", folder_name(bank), folder_name(&folder)),
        None => format!("{}/{name}", folder_name(bank)),
    }
}

/// `name` as a folder's name: no separators, control characters or leading
/// dots, and never empty.
fn folder_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() {
        "_".into()
    } else {
        cleaned.into()
    }
}

/// Puts every document where it belongs under the accounts as they are
/// now (ADR-0009), at the end of each change to the ledger: one filed by
/// hand under an account moves to the account's folder, which follows its
/// number. Doing it again changes nothing.
pub async fn put_in_place(ledger: &Changing<'_>) -> anyhow::Result<()> {
    let accounts = accounts(ledger).await?;
    let by_hand: Vec<Document> = sqlx::query_as(
        "SELECT * FROM document WHERE filing = 'by_hand' AND account_id IS NOT NULL",
    )
    .fetch_all(ledger.pool())
    .await?;
    for document in by_hand {
        let Some((filing, Some(account))) = document.filed_under(&accounts) else {
            continue;
        };
        let place = by_hand_path(&filing.bank, Some(account), &filing.kind);
        if is_at(&document.path, &place) {
            continue;
        }
        let path = free_path(ledger, &place, Some(&document.path)).await?;
        move_file(ledger, &document.path, &path, || async {
            sqlx::query("UPDATE document SET path = ? WHERE id = ?")
                .bind(&path)
                .bind(document.id)
                .execute(ledger.pool())
                .await?;
            Ok(())
        })
        .await?;
    }
    Ok(())
}

/// Whether a document at `path` is at `place`: there, or beside a document
/// there already, as [`free_path`] puts it.
fn is_at(path: &str, place: &str) -> bool {
    let stem = place.strip_suffix(".pdf").unwrap_or(place);
    path == place
        || path
            .strip_prefix(stem)
            .and_then(|rest| rest.strip_prefix('-'))
            .and_then(|rest| rest.strip_suffix(".pdf"))
            .is_some_and(|n| n.parse::<u32>().is_ok_and(|n| n >= 2))
}

/// `path`, or if a document is there already, the first of `name-2.pdf`,
/// `name-3.pdf`, … that is free; a document's `own` path is free for it.
async fn free_path(ledger: &Ledger, path: &str, own: Option<&str>) -> sqlx::Result<String> {
    let stem = path.strip_suffix(".pdf").unwrap_or(path);
    let mut candidate = path.to_string();
    for n in 2.. {
        if own == Some(candidate.as_str()) {
            break;
        }
        let taken: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM document WHERE path = ?)")
                .bind(&candidate)
                .fetch_one(ledger.pool())
                .await?;
        if !taken && !ledger.archive_dir().join(&candidate).exists() {
            break;
        }
        candidate = format!("{stem}-{n}.pdf");
    }
    Ok(candidate)
}

/// Puts the document's `bytes` into the archive at `path` and records it
/// there, both or neither. The file is written whole beside the archive and
/// only then moved in, so it is never seen there cut short (US-8).
async fn store(
    ledger: &Ledger,
    path: &str,
    bytes: &[u8],
    uploaded_name: &str,
    sha256: &[u8],
    read: Option<&write::Read<'_>>,
) -> anyhow::Result<()> {
    let target = ledger.archive_dir().join(path);
    let folder = target
        .parent()
        .expect("a path in the archive has a folder")
        .to_owned();
    let data_dir = data_dir(ledger);
    let bytes = bytes.to_vec();
    let written = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        std::fs::create_dir_all(&folder)?;
        let mut written = tempfile::NamedTempFile::new_in(&data_dir)?;
        written.write_all(&bytes)?;
        written.as_file().sync_all()?;
        Ok(written)
    })
    .await??;

    let mut tx = ledger.pool().begin().await?;
    sqlx::query(
        "INSERT INTO document (path, sha256, uploaded_name, uploaded_at, filing, kind, bank, \
                               number, iban, period_start, period_end, date, document_type, issued, \
                               recognizer, depot_number, of_depot) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(path)
    .bind(sha256)
    .bind(uploaded_name)
    .bind(
        OffsetDateTime::now_utc()
            .replace_nanosecond(0)?
            .format(&Rfc3339)?,
    )
    .bind(read.map(|_| "read"))
    .bind(read.map(|read| read.kind))
    .bind(read.map(|read| read.bank))
    .bind(read.and_then(|read| read.number))
    .bind(read.and_then(|read| read.iban))
    .bind(read.and_then(|read| read.period?.start.as_deref()))
    .bind(read.and_then(|read| read.period).map(|p| p.end.as_str()))
    .bind(read.and_then(|read| read.date))
    .bind(read.and_then(|read| read.document_type).map(DocumentType::code))
    .bind(read.and_then(|read| read.issued))
    .bind(read.map(|read| read.recognizer))
    .bind(read.and_then(|read| read.depot_number))
    .bind(read.is_some_and(|read| read.of_depot))
    .execute(&mut *tx)
    .await?;
    let moved = target.clone();
    tokio::task::spawn_blocking(move || written.persist_noclobber(moved))
        .await?
        .map_err(|error| error.error)?;
    if let Err(error) = tx.commit().await {
        let _ = std::fs::remove_file(&target);
        return Err(error.into());
    }
    Ok(())
}

/// Moves a document's file from `from` to `to` in the archive, then runs
/// `record` to say so in the ledger; if that fails, the file goes back. If
/// `from` is `to`, only `record` runs.
/// A move within the archive's file system is whole: the backup sees the
/// file at one place or the other, never cut short.
async fn move_file<F, Fut>(ledger: &Ledger, from: &str, to: &str, record: F) -> anyhow::Result<()>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    if from == to {
        return record().await;
    }
    let (from, to) = (
        ledger.archive_dir().join(from),
        ledger.archive_dir().join(to),
    );
    let (source, target) = (from.clone(), to.clone());
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        std::fs::create_dir_all(target.parent().expect("a path in the archive has a folder"))?;
        if target.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} is taken", target.display()),
            ));
        }
        std::fs::rename(&source, &target)
    })
    .await??;
    if let Err(error) = record().await {
        let _ = std::fs::rename(&to, &from);
        return Err(error);
    }
    Ok(())
}

/// Takes a document out of the archive for good: its file goes first beside
/// the archive, then `forget` removes its row; if that fails, the file goes
/// back, and otherwise it is deleted.
async fn remove_file<F, Fut>(ledger: &Ledger, path: &str, forget: F) -> anyhow::Result<()>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let file = ledger.archive_dir().join(path);
    let aside = tempfile::Builder::new()
        .prefix("removed-")
        .tempfile_in(data_dir(ledger))?
        .into_temp_path();
    std::fs::rename(&file, &aside)?;
    if let Err(error) = forget().await {
        let _ = std::fs::rename(&aside, &file);
        return Err(error);
    }
    // Deleted as `aside` is dropped.
    Ok(())
}

fn data_dir(ledger: &Ledger) -> std::path::PathBuf {
    ledger
        .archive_dir()
        .parent()
        .expect("the archive is in the data directory")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_beside_another_at_its_place_is_at_its_place() {
        assert!(is_at("DNB/123/2025-02-20.pdf", "DNB/123/2025-02-20.pdf"));
        assert!(is_at("DNB/123/2025-02-20-2.pdf", "DNB/123/2025-02-20.pdf"));
        assert!(!is_at("DNB/123/2025-02-20-1.pdf", "DNB/123/2025-02-20.pdf"));
        assert!(!is_at("DNB/123/2025-02-20-x.pdf", "DNB/123/2025-02-20.pdf"));
        assert!(!is_at("DNB/Konto/2025-02-20.pdf", "DNB/123/2025-02-20.pdf"));
    }

    #[test]
    fn a_name_that_cannot_be_a_folder_is_made_into_one() {
        assert_eq!(folder_name("DNB"), "DNB");
        assert_eq!(folder_name(" 1822direkt "), "1822direkt");
        assert_eq!(folder_name("A/B\\C"), "A_B_C");
        assert_eq!(folder_name(".."), "_");
        assert_eq!(folder_name(""), "_");
    }
}
