//! The statement archive's documents (US-17 to US-21): each a file under the
//! archive's folder, and a row saying how it is filed. A recognized statement
//! is filed under the account whose number its own matches, found anew each
//! time: converting again replaces the accounts but not the archive; so is a
//! recognized bank document, or under its bank if it names no account. A
//! document the owner filed by hand is under the account of its name, or
//! none. A document with no account to be under waits in the list to file.

use std::io::Write;

use my_money_types::{DocumentType, Filing, Kind, OtherStatement, Period, Place, ReadDocument};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::ledger::Ledger;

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
    pub filing: Option<String>,
    pub kind: Option<String>,
    pub bank: Option<String>,
    pub number: Option<String>,
    pub iban: Option<String>,
    pub account: Option<String>,
    pub period_start: Option<String>,
    pub period_end: Option<String>,
    pub date: Option<String>,
    /// A bank document's type, as [`DocumentType::code`] names it.
    pub document_type: Option<String>,
    /// A recognized statement's issue date (US-27); `None` until it is read
    /// for one filed before it was kept.
    pub issued: Option<String>,
    /// The recognizer and its version that read a recognized document, as
    /// [`crate::recognition::Bank::recognizer`] gives it (US-28).
    pub recognizer: Option<String>,
}

impl Document {
    /// Whether the app read its filing from it: a recognized statement or
    /// bank document.
    pub fn is_read(&self) -> bool {
        self.filing.as_deref() == Some("read")
    }

    /// Whether it is a statement the app recognized: one whose number no
    /// account has is filed by giving an account that number (US-19).
    pub fn is_read_statement(&self) -> bool {
        self.is_read() && self.kind.as_deref() == Some("statement")
    }

    /// Where it is, with the ledger's `accounts` as they are now.
    pub fn place(&self, accounts: &[Account]) -> Place {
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
                match account_of(accounts, number, self.iban()) {
                    Some(account) => filed(Some(account)),
                    None => Place::ToFile(self.read()),
                }
            }
            Some(_) => match self.filed_by_hand() {
                Some(filing)
                    if filing
                        .account
                        .as_ref()
                        .is_none_or(|name| accounts.iter().any(|a| &a.name == name)) =>
                {
                    Place::Filed(filing)
                }
                _ => Place::ToFile(None),
            },
            None => Place::ToFile(None),
        }
    }

    /// Whether it waits in the list to file.
    pub fn is_to_file(&self, accounts: &[Account]) -> bool {
        matches!(self.place(accounts), Place::ToFile(_))
    }

    /// How it is filed, and the account it is under, if any; `None` if it
    /// waits in the list to file. Under an account, it is at the account's
    /// bank as the ledger names it, whatever name the app read from the
    /// document: one bank, one name.
    pub fn filed_under<'a>(
        &self,
        accounts: &'a [Account],
    ) -> Option<(Filing, Option<&'a Account>)> {
        let Place::Filed(mut filing) = self.place(accounts) else {
            return None;
        };
        let account = filing
            .account
            .as_ref()
            .and_then(|name| accounts.iter().find(|account| &account.name == name));
        if let Some(bank) = account.and_then(|account| account.bank.clone()) {
            filing.bank = bank;
        }
        Some((filing, account))
    }

    /// How it was filed before it came into the list to file: by hand under
    /// an account the ledger has no more, or as it was filed until it was
    /// sent back (US-22).
    pub fn was(&self) -> Option<Filing> {
        match self.filing.as_deref() {
            Some("by_hand") => self.filed_by_hand(),
            None => self.bank.as_ref().map(|bank| Filing {
                bank: bank.clone(),
                account: self.account.clone(),
                kind: self.kind(),
            }),
            _ => None,
        }
    }

    /// How the owner filed it by hand, if they did.
    pub fn filed_by_hand(&self) -> Option<Filing> {
        (self.filing.as_deref() == Some("by_hand")).then(|| Filing {
            bank: self.bank.clone().unwrap_or_default(),
            account: self.account.clone(),
            kind: self.kind(),
        })
    }

    /// What the app read of it, if it recognized it.
    pub fn read(&self) -> Option<ReadDocument> {
        self.is_read().then(|| ReadDocument {
            bank: self.bank.clone().unwrap_or_default(),
            number: self.number.clone().unwrap_or_default(),
            kind: self.kind(),
        })
    }

    fn iban(&self) -> &str {
        self.iban.as_deref().unwrap_or_default()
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

/// The document with `id`, if there is one.
pub async fn document(ledger: &Ledger, id: i64) -> sqlx::Result<Option<Document>> {
    sqlx::query_as("SELECT * FROM document WHERE id = ?")
        .bind(id)
        .fetch_optional(ledger.pool())
        .await
}

/// Every document filed by the app or by hand, as recorded: whether it is
/// still filed depends on the accounts (see [`Document::place`]).
pub async fn filed(ledger: &Ledger) -> sqlx::Result<Vec<Document>> {
    sqlx::query_as("SELECT * FROM document WHERE filing IS NOT NULL")
        .fetch_all(ledger.pool())
        .await
}

/// Every document that waits in the list to file, oldest upload first.
pub async fn to_file(ledger: &Ledger) -> sqlx::Result<Vec<Document>> {
    let accounts = accounts(ledger).await?;
    let documents: Vec<Document> =
        sqlx::query_as("SELECT * FROM document ORDER BY uploaded_at, id")
            .fetch_all(ledger.pool())
            .await?;
    Ok(documents
        .into_iter()
        .filter(|document| document.is_to_file(&accounts))
        .collect())
}

/// An account of the ledger, as filing sees it.
#[derive(Debug, sqlx::FromRow)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub bank: Option<String>,
    pub number: Option<String>,
    pub iban: Option<String>,
    pub depot: bool,
    pub closed: bool,
}

impl Account {
    /// Whether it has a number or an IBAN to match a statement's.
    pub fn numbered(&self) -> bool {
        [&self.number, &self.iban]
            .into_iter()
            .flatten()
            .any(|number| !number.trim().is_empty())
    }
}

/// The ledger's accounts, in the order they were made.
pub async fn accounts(ledger: &Ledger) -> sqlx::Result<Vec<Account>> {
    sqlx::query_as("SELECT id, name, bank, number, iban, depot, closed FROM account ORDER BY id")
        .fetch_all(ledger.pool())
        .await
}

/// The account a statement printing `number` and `iban` belongs to.
pub fn account_of<'a>(accounts: &'a [Account], number: &str, iban: &str) -> Option<&'a Account> {
    accounts.iter().find(|account| {
        [&account.number, &account.iban]
            .into_iter()
            .flatten()
            .any(|own| has_number(own, number, iban))
    })
}

/// `text` without spaces and dots, in capitals: a number as it is compared.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .collect::<String>()
        .to_uppercase()
}

/// Whether an account's number, as KMyMoney has it, is that of a document
/// printing `number` and `iban`: spaces and dots don't count, and an account
/// number matches the IBAN it is contained in (US-18), as a number printed
/// without its IBAN matches the account's IBAN it is contained in (US-21).
pub fn has_number(account: &str, number: &str, iban: &str) -> bool {
    let account = plain(account);
    if account.is_empty() {
        return false;
    }
    if account == plain(number) || account == plain(iban) {
        return true;
    }
    if iban.trim().is_empty() {
        let number = plain(number);
        return number.bytes().all(|b| b.is_ascii_digit())
            && account.len() >= 5
            && account[..2].bytes().all(|b| b.is_ascii_uppercase())
            && contained_in(&number, &account);
    }
    let iban = plain(iban);
    if !account.bytes().all(|b| b.is_ascii_digit()) || iban.len() < 5 {
        return false;
    }
    contained_in(&account, &iban)
}

/// Whether the account number `digits` is the one within `iban`.
fn contained_in(digits: &str, iban: &str) -> bool {
    if digits.is_empty() || iban.len() < 5 {
        return false;
    }
    // The account number within the IBAN: a German one is the last ten
    // digits, after the bank's code; elsewhere, as in Norway, all after the
    // check digits.
    let contained = match &iban[..2] {
        "DE" if iban.len() == 22 => &iban[12..],
        _ => &iban[4..],
    };
    let significant = |digits: &str| digits.trim_start_matches('0').to_string();
    !significant(digits).is_empty() && significant(digits) == significant(contained)
}

/// A document about to be recorded: what is known of it.
#[derive(Default)]
pub struct NewDocument<'a> {
    /// The file's name on the device it was uploaded from.
    pub uploaded_name: &'a str,
    /// The hash of its bytes: the same bytes are the same document.
    pub sha256: &'a [u8],
    /// `read` for a recognized document, else `None`: to file.
    pub filing: Option<&'a str>,
    /// What the app read of a recognized document: `statement` or
    /// `bank_document`, its bank, the number it prints as printed, the IBAN,
    /// and a statement's period or a bank document's date and type. `None`
    /// for anything else.
    pub kind: Option<&'a str>,
    pub bank: Option<&'a str>,
    pub number: Option<&'a str>,
    pub iban: Option<&'a str>,
    pub period: Option<&'a Period>,
    pub date: Option<&'a str>,
    pub document_type: Option<DocumentType>,
    /// A recognized statement's issue date (US-27).
    pub issued: Option<&'a str>,
    /// The recognizer that read a recognized document (US-28).
    pub recognizer: Option<&'a str>,
}

/// Where a recognized statement goes in the archive: by bank and IBAN,
/// named for its period, or for its last day if it is the account's first.
pub fn statement_path(bank: &str, iban: &str, period: &Period) -> String {
    format!("{bank}/{iban}/{}", period_name(period))
}

/// Where a recognized bank document goes in the archive: by bank and, if it
/// names one, by the account's number, named for its date and type.
pub fn bank_document_path(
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
pub fn to_file_path(sha256: &[u8]) -> String {
    format!("{TO_FILE_FOLDER}/{}.pdf", hex::encode(&sha256[..8]))
}

fn period_name(period: &Period) -> String {
    match &period.start {
        Some(start) => format!("{start}_{}.pdf", period.end),
        None => format!("{}.pdf", period.end),
    }
}

/// Where a document filed by hand goes: by bank, then by account (its IBAN,
/// else its number, else its name) if it has one, named for its period or
/// date. A name a folder cannot have is made into one it can.
pub fn by_hand_path(bank: &str, account: Option<&Account>, kind: &Kind) -> String {
    let name = match kind {
        Kind::Statement(period) => period_name(period),
        Kind::BankDocument {
            date,
            document_type,
        } => bank_document_name(date, *document_type),
    };
    let folder = account.map(|account| {
        [&account.iban, &account.number]
            .into_iter()
            .flatten()
            .map(|number| plain(number))
            .find(|number| !number.is_empty())
            .unwrap_or_else(|| account.name.clone())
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

/// `path`, or if a document is there already, the first of `name-2.pdf`,
/// `name-3.pdf`, … that is free; a document's `own` path is free for it.
pub async fn free_path(ledger: &Ledger, path: &str, own: Option<&str>) -> sqlx::Result<String> {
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
pub async fn store(
    ledger: &Ledger,
    path: &str,
    bytes: &[u8],
    new: &NewDocument<'_>,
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
                               recognizer) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(path)
    .bind(new.sha256)
    .bind(new.uploaded_name)
    .bind(
        OffsetDateTime::now_utc()
            .replace_nanosecond(0)?
            .format(&Rfc3339)?,
    )
    .bind(new.filing)
    .bind(new.kind)
    .bind(new.bank)
    .bind(new.number)
    .bind(new.iban)
    .bind(new.period.and_then(|p| p.start.as_deref()))
    .bind(new.period.map(|p| p.end.as_str()))
    .bind(new.date)
    .bind(new.document_type.map(DocumentType::code))
    .bind(new.issued)
    .bind(new.recognizer)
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
pub async fn move_file<F, Fut>(
    ledger: &Ledger,
    from: &str,
    to: &str,
    record: F,
) -> anyhow::Result<()>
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
pub async fn remove_file<F, Fut>(ledger: &Ledger, path: &str, forget: F) -> anyhow::Result<()>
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
    fn an_account_number_matches_the_iban_it_is_contained_in_and_no_other() {
        let statement = ("1003088091", "DE81120300001003088091");
        assert!(has_number("1003088091", statement.0, statement.1));
        assert!(has_number(
            "DE81 1203 0000 1003 0880 91",
            statement.0,
            statement.1
        ));
        assert!(has_number(
            "1226.56.04461",
            "NO9112265604461",
            "NO9112265604461"
        ));
        assert!(!has_number("1003088092", statement.0, statement.1));
        assert!(!has_number(
            "3088091",
            "DE81120300001003088091",
            "DE81120300001003088091"
        ));
        assert!(!has_number(
            "DE81120300001003088092",
            statement.0,
            statement.1
        ));
        assert!(!has_number("", statement.0, statement.1));
    }

    #[test]
    fn a_number_printed_without_its_iban_matches_the_accounts_iban() {
        assert!(has_number("NO91 1226 5604 461", "1226.56.04461", ""));
        assert!(has_number("1226.56.04461", "12265604461", ""));
        assert!(!has_number("NO91 1226 5604 462", "1226.56.04461", ""));
        assert!(!has_number("DE81120300001003088091", "", ""));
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
