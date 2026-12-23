//! The backup (US-8, ADR-0005): what the backup binary on the notebook pulls
//! to restore from after any loss. No page of its own: a few routes under
//! [`PATH_PREFIX`], which the API key opens besides a login.

use std::path::{Path, PathBuf};

use axum::{
    Json,
    body::Body,
    extract::{self, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio_util::io::ReaderStream;

use crate::ledger::{DB_FILENAME, Ledger};

/// Where the backup's routes are. Every route added under it opens to the
/// API key too, so only the backup's belong here.
pub const PATH_PREFIX: &str = "/api/backup/";

/// A snapshot of the whole ledger.
pub const LEDGER_PATH: &str = "/api/backup/ledger";

/// The ledger as a beancount file (US-9), to keep in the backup folder
/// beside the statement archive's documents, which it names by their paths
/// under [`crate::beancount::ARCHIVE_FOLDER`].
pub const BEANCOUNT_PATH: &str = "/api/backup/beancount";

/// The list of every statement and bank document in the statement archive.
pub const DOCUMENTS_PATH: &str = "/api/backup/documents";

/// One document, at its path in the archive after the `/`.
pub const DOCUMENT_ROUTE: &str = "/api/backup/documents/{*path}";

/// Where the backup binary confirms a complete backup (US-12), with a
/// `POST` once it has pulled everything.
pub const CONFIRMED_PATH: &str = "/api/backup/confirmed";

/// The media type of a snapshot, as registered for SQLite database files.
const SNAPSHOT_CONTENT_TYPE: &str = "application/vnd.sqlite3";

/// GET [`LEDGER_PATH`]: a snapshot of the ledger, a consistent state of it as
/// a database file of its own, ready to put in place of `ledger.db`.
///
/// `VACUUM INTO` rather than a copy of the file: the ledger is in WAL mode, so
/// its file alone may miss committed writes, and a copy taken during a write
/// can be torn. `VACUUM INTO` reads one consistent state, in a read
/// transaction that writes meanwhile do not disturb (they are in the next
/// backup), and writes it out as one file. That goes to the system's temp
/// directory, not the volume, and is unlinked as soon as it is open: the
/// stream keeps reading it, and nothing is left behind however the response
/// ends. Taken from trip-archive (its US-40).
pub async fn ledger_snapshot(State(ledger): State<Ledger>) -> Response {
    match snapshot(&ledger).await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!("Making a snapshot of the ledger failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn snapshot(ledger: &Ledger) -> anyhow::Result<Response> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(DB_FILENAME);
    let target = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("the temp path is not UTF-8"))?;
    sqlx::query("VACUUM INTO ?")
        .bind(target)
        .execute(ledger.pool())
        .await?;

    let file = tokio::fs::File::open(&path).await?;
    drop(dir);
    stream(file, SNAPSHOT_CONTENT_TYPE).await
}

/// GET [`BEANCOUNT_PATH`]: the ledger as a beancount file, of one state of
/// it, as UTF-8 text.
pub async fn beancount(State(ledger): State<Ledger>) -> Response {
    match crate::beancount::export(&ledger).await {
        Ok(text) => ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response(),
        Err(error) => {
            tracing::error!("Exporting the ledger to beancount failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `file` as the response's body, with its length, so the backup binary sees
/// whether a download is whole.
pub(crate) async fn stream(
    file: tokio::fs::File,
    content_type: &'static str,
) -> anyhow::Result<Response> {
    let length = file.metadata().await?.len();
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_LENGTH, &length.to_string()),
        ],
        Body::from_stream(ReaderStream::new(file)),
    )
        .into_response())
}

/// POST [`CONFIRMED_PATH`]: records now as the moment of the last complete
/// backup, which the settings show and the things to do go by.
pub async fn confirm(State(ledger): State<Ledger>) -> Response {
    match record_confirmation(&ledger).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => {
            tracing::error!("Recording a confirmed backup failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Keeps now, to the second, as the last confirmed backup's moment.
async fn record_confirmation(ledger: &Ledger) -> anyhow::Result<()> {
    let now = OffsetDateTime::now_utc().replace_nanosecond(0)?;
    sqlx::query("INSERT OR REPLACE INTO backup_confirmation (id, confirmed_at) VALUES (1, ?)")
        .bind(now.format(&Rfc3339)?)
        .execute(ledger.pool())
        .await?;
    Ok(())
}

/// When the backup binary last confirmed a complete backup; `None` if it
/// never has.
pub async fn last_confirmed(ledger: &Ledger) -> anyhow::Result<Option<OffsetDateTime>> {
    let confirmed_at: Option<String> =
        sqlx::query_scalar("SELECT confirmed_at FROM backup_confirmation")
            .fetch_optional(ledger.pool())
            .await?;
    Ok(confirmed_at
        .map(|moment| OffsetDateTime::parse(&moment, &Rfc3339))
        .transpose()?)
}

/// A file in the statement archive, as the backup lists it.
#[derive(Serialize)]
struct Document {
    /// Where it is in the archive, its folders separated by `/`.
    path: String,
    /// Its size in bytes, for the backup binary to see a download whole.
    size: u64,
}

/// GET [`DOCUMENTS_PATH`]: every statement and bank document in the
/// statement archive, as a JSON array of `{"path", "size"}` sorted by path.
/// Documents do not change once filed, so the backup binary fetches only
/// those it does not have yet. That holds only if a document appears in the
/// archive whole: filing must write it elsewhere and move it in, or a backup
/// taken meanwhile keeps it cut short for good.
pub async fn documents(State(ledger): State<Ledger>) -> Response {
    let archive = ledger.archive_dir().to_owned();
    match tokio::task::spawn_blocking(move || list_documents(&archive)).await {
        Ok(Ok(documents)) => Json(documents).into_response(),
        Ok(Err(error)) => {
            tracing::error!("Listing the statement archive failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(error) => {
            tracing::error!("Listing the statement archive failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Every file under `archive`, sorted by path. Links are not followed: the
/// archive holds none, and one would lead out of it.
fn list_documents(archive: &Path) -> anyhow::Result<Vec<Document>> {
    let mut documents = Vec::new();
    let mut folders = vec![(archive.to_owned(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name();
            // A name the backup could not write down would leave the document
            // out of every backup without anyone noticing: fail instead.
            let name = name
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("a name in {} is not UTF-8", folder.display()))?;
            let path = format!("{prefix}{name}");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push((entry.path(), format!("{path}/")));
            } else if kind.is_file() {
                // Gone since the folder was read, as when a document is
                // refiled meanwhile: the next backup has it where it is now.
                let size = match entry.metadata() {
                    Ok(metadata) => metadata.len(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error.into()),
                };
                documents.push(Document { path, size });
            }
        }
    }
    documents.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(documents)
}

/// GET [`DOCUMENT_ROUTE`]: one document, by the path [`documents`] lists it
/// under. Nothing else: no folder, no link, nothing outside the archive.
pub async fn document(
    State(ledger): State<Ledger>,
    extract::Path(path): extract::Path<String>,
) -> Response {
    let Some(file) = document_file(ledger.archive_dir(), &path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let opened = match tokio::fs::File::open(&file).await {
        Ok(opened) => opened,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return StatusCode::NOT_FOUND.into_response();
        }
        Err(error) => {
            tracing::error!("Opening a document for the backup failed: {error:#}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    match stream(opened, "application/octet-stream").await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!("Delivering a document for the backup failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The file at `path` in `archive`, if it is a document: every part of the
/// path a name (none empty, `.` or `..`), each one a folder up to the last,
/// which is a file, and none a link.
fn document_file(archive: &Path, path: &str) -> Option<PathBuf> {
    let mut file = archive.to_owned();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if part.is_empty() || part == "." || part == ".." || part.contains('\0') {
            return None;
        }
        file.push(part);
        let kind = std::fs::symlink_metadata(&file).ok()?.file_type();
        let is_last = parts.peek().is_none();
        if (is_last && !kind.is_file()) || (!is_last && !kind.is_dir()) {
            return None;
        }
    }
    Some(file)
}
