//! A depot's bank documents read once from the archive, by a reader of one
//! bank's documents ([`DocumentReader`]): Minveo's (US-82), DNB's (US-94,
//! US-55), ING DiBa's (US-93) and Union Investment's (US-56). What each
//! says is kept, and `depot_document_read` records that its reader read
//! it, so it is not read again until a new version of that reader reads
//! every document anew.

use std::collections::HashSet;

use sqlx::SqliteConnection;

use crate::archive::Placed;
use crate::ledger::Ledger;

/// What reads one bank's documents of a depot, and keeps what they say.
pub(super) trait DocumentReader: 'static {
    /// What a document says, as the reader reads it.
    type Fact: Send + 'static;
    /// The reader and its version, as recorded with each document read.
    const NAME: &'static str;
    /// The documents it reads, as the log names one: "a fund document of
    /// DNB's".
    const WHAT: &'static str;

    /// What the PDF `pdf`, of the day `date` if it has one, says: `Some`
    /// empty for a document of another kind, `None` for one that cannot be
    /// read in full.
    fn read(pdf: &[u8], date: Option<&str>) -> Option<Vec<Self::Fact>>;

    /// Keeps the fact `fact` of the document `document`.
    async fn keep(tx: &mut SqliteConnection, document: i64, fact: Self::Fact) -> sqlx::Result<()>;
}

/// Reads the `documents` not read by `R` yet, keeping what each says. One
/// that cannot be read from the archive is left for the next time; one that
/// cannot be read in full says nothing, and is logged.
pub(super) async fn read<R: DocumentReader>(
    ledger: &Ledger,
    documents: &[&Placed],
) -> anyhow::Result<()> {
    let read: HashSet<i64> =
        sqlx::query_scalar("SELECT document_id FROM depot_document_read WHERE reader = ?")
            .bind(R::NAME)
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
        let facts = tokio::task::spawn_blocking(move || R::read(&pdf, date.as_deref())).await?;
        let facts = facts.unwrap_or_else(|| {
            tracing::error!(
                "{} is {} that could not be read in full",
                document.path,
                R::WHAT
            );
            Vec::new()
        });
        let mut tx = ledger.pool().begin().await?;
        sqlx::query("DELETE FROM depot_document_read WHERE document_id = ?")
            .bind(document.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO depot_document_read (document_id, reader) VALUES (?, ?)")
            .bind(document.id)
            .bind(R::NAME)
            .execute(&mut *tx)
            .await?;
        for fact in facts {
            R::keep(&mut tx, document.id, fact).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}
