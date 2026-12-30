//! The depot imports (US-82, US-94, US-55, US-93, US-56): each bank's
//! documents of its depots read once from the archive and booked on the
//! depots, at the end of each change, once the statements are imported,
//! with what they say the depots do not hold. One bank's import is a
//! [`DepotImport`]: it reads its documents and books what they say; this
//! module runs each in turn, Minveo's, DNB's, ING DiBa's and Union
//! Investment's, and keeps the rest: which documents are read, and that
//! each is read once, the one transaction a bank books in, its depot
//! mismatches worked out anew, and the prices its documents print.
//!
//! What a document says is kept, and `depot_document_read` records that
//! its reader read it, so it is not read again until a new version of that
//! reader reads every document anew.

use std::collections::HashSet;

use my_money_types::DepotMismatch;
use sqlx::SqliteConnection;

use super::depot::Minveo;
use super::depot_mismatch::{self, Difference, Statement};
use super::dnb_ask::Dnb;
use super::ing_depot::Ing;
use super::union_depot::Union;
use crate::archive::{self, Placed};
use crate::ledger::Ledger;
use crate::price::Printed;
use crate::recognition::Bank;

/// One bank's depot import: what reads its documents of a depot and keeps
/// what they say, and books what they say on the depots.
pub(super) trait DepotImport: 'static {
    /// What a document says, as the import reads it.
    type Fact: Send + 'static;
    /// The reader and its version, as recorded with each document read.
    const NAME: &'static str;
    /// The documents it reads, as the log names one: "a fund document of
    /// DNB's".
    const WHAT: &'static str;
    /// The bank whose documents it reads, and whose depot mismatches it
    /// lists.
    const BANK: Bank;

    /// Whether it reads the document `placed`: by default, every document
    /// filed under its bank.
    fn reads(placed: &Placed) -> bool {
        placed.document.bank.as_deref() == Some(Self::BANK.name())
    }

    /// What the PDF `pdf`, of the day `date` if it has one, says: `Some`
    /// empty for a document of another kind, `None` for one that cannot be
    /// read in full.
    fn read(pdf: &[u8], date: Option<&str>) -> Option<Vec<Self::Fact>>;

    /// Keeps the fact `fact` of the document `document`.
    async fn keep(tx: &mut SqliteConnection, document: i64, fact: Self::Fact) -> sqlx::Result<()>;

    /// Books on the depots what the documents `filed` say, in place of
    /// what it booked before; and gives the prices they print and what
    /// they say the depots do not hold.
    async fn book(tx: &mut SqliteConnection, filed: &[Filed]) -> anyhow::Result<Booked>;

    /// The depot mismatches worked out when they are listed, of what is
    /// booked after the import, as transfers and holdings are: none by
    /// default.
    async fn checks(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>> {
        let _ = ledger;
        Ok(Vec::new())
    }
}

/// A document a depot import reads, and the account it is filed under.
pub(super) struct Filed {
    pub document: i64,
    pub account: Option<i64>,
}

/// What a depot import gives for what it booked.
#[derive(Default)]
pub(super) struct Booked {
    /// The prices the documents print.
    pub printed: Vec<Printed>,
    /// What the statements list as held on their days, to be checked
    /// against the depots.
    pub statements: Vec<Statement>,
    /// What the documents say a depot holds that it does not, worked out
    /// already.
    pub differences: Vec<Difference>,
}

/// The depot imports, run one after the other.
trait DepotImports {
    async fn run(ledger: &Ledger) -> anyhow::Result<Vec<Printed>>;
    async fn checks(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>>;
}

macro_rules! depot_imports {
    ($($import:ident),+) => {
        impl<$($import: DepotImport),+> DepotImports for ($($import,)+) {
            async fn run(ledger: &Ledger) -> anyhow::Result<Vec<Printed>> {
                let mut printed = Vec::new();
                $(printed.extend(run::<$import>(ledger).await?);)+
                Ok(printed)
            }

            async fn checks(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>> {
                let mut found = Vec::new();
                $(found.extend($import::checks(ledger).await?);)+
                Ok(found)
            }
        }
    };
}
depot_imports!(A, B, C, D);
#[cfg(test)]
depot_imports!(A);

/// The depot imports, in the order they run.
type Every = (Minveo, Dnb, Ing, Union);

/// Runs every depot import, at the end of each change, once the statements
/// are imported; and keeps the prices their documents print, in place of
/// those before.
pub(super) async fn catch_up(ledger: &Ledger) -> anyhow::Result<()> {
    let printed = Every::run(ledger).await?;
    crate::price::replace_printed(ledger, &printed).await?;
    Ok(())
}

/// What the documents of the depots say that the ledger does not hold, by
/// document, then day: the depot mismatches kept at the last change, and
/// those each depot import works out now.
pub(super) async fn mismatches(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>> {
    mismatches_of::<Every>(ledger).await
}

/// [`mismatches`], of the depot imports `I`; of the documents filed only.
async fn mismatches_of<I: DepotImports>(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>> {
    let mut found = depot_mismatch::kept(ledger).await?;
    found.extend(I::checks(ledger).await?);
    let filed: HashSet<i64> = archive::filed(ledger)
        .await?
        .iter()
        .map(|placed| placed.document.id)
        .collect();
    found.retain(|mismatch| filed.contains(&mismatch.document));
    found.sort_by(|a, b| a.document.cmp(&b.document).then(a.day.cmp(&b.day)));
    Ok(found)
}

/// Runs the depot import `I`: reads its documents not read yet, then, in
/// one transaction, books what they say and lists the depot mismatches
/// they show in place of its bank's before; and gives the prices they
/// print.
async fn run<I: DepotImport>(ledger: &Ledger) -> anyhow::Result<Vec<Printed>> {
    let placed = archive::filed(ledger).await?;
    let documents: Vec<&Placed> = placed.iter().filter(|placed| I::reads(placed)).collect();
    read::<I>(ledger, &documents).await?;
    let filed: Vec<Filed> = documents
        .iter()
        .map(|placed| Filed {
            document: placed.document.id,
            account: placed.account(),
        })
        .collect();
    let mut tx = ledger.pool().begin().await?;
    depot_mismatch::clear(&mut tx, I::BANK).await?;
    let booked = I::book(&mut tx, &filed).await?;
    for statement in &booked.statements {
        depot_mismatch::list_held(&mut tx, statement).await?;
    }
    for difference in &booked.differences {
        depot_mismatch::list(&mut tx, difference).await?;
    }
    tx.commit().await?;
    Ok(booked.printed)
}

/// Reads the `documents` not read by `I` yet, keeping what each says. One
/// that cannot be read from the archive is left for the next time; one that
/// cannot be read in full says nothing, and is logged.
async fn read<I: DepotImport>(ledger: &Ledger, documents: &[&Placed]) -> anyhow::Result<()> {
    let read: HashSet<i64> =
        sqlx::query_scalar("SELECT document_id FROM depot_document_read WHERE reader = ?")
            .bind(I::NAME)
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
        let facts = tokio::task::spawn_blocking(move || I::read(&pdf, date.as_deref())).await?;
        let facts = facts.unwrap_or_else(|| {
            tracing::error!(
                "{} is {} that could not be read in full",
                document.path,
                I::WHAT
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
            .bind(I::NAME)
            .execute(&mut *tx)
            .await?;
        for fact in facts {
            I::keep(&mut tx, document.id, fact).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
