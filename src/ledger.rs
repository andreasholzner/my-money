//! The ledger (SQLite) and the statement archive (files) in the data
//! directory, which on Fly.io is the persistent volume (ADR-0007).

use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::{
    ConnectOptions, Connection, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// The ledger's file in the data directory.
pub const DB_FILENAME: &str = "ledger.db";
/// The statement archive's folder in the data directory: statements and bank
/// documents, kept as files beside the ledger.
pub const ARCHIVE_SUBDIR: &str = "archive";

/// The open ledger, and where the statement archive lives. Clones share the
/// one connection pool.
#[derive(Clone)]
pub struct Ledger {
    pool: SqlitePool,
    db_path: PathBuf,
    archive_dir: PathBuf,
    created_at: OffsetDateTime,
    /// Held while a document is filed (US-17), so that two uploads at once
    /// cannot both file the same statement.
    filing: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl Ledger {
    /// Opens the ledger in `data_dir`, creating the directory, the ledger and
    /// the statement archive on the first start, and runs pending migrations.
    pub async fn open(data_dir: &Path) -> anyhow::Result<Ledger> {
        let archive_dir = data_dir.join(ARCHIVE_SUBDIR);
        std::fs::create_dir_all(&archive_dir)?;

        let db_path = data_dir.join(DB_FILENAME);
        let pool = SqlitePool::connect_with(options(&db_path).create_if_missing(true)).await?;
        sqlx::migrate!("./migrations").run(&pool).await?;

        let now = OffsetDateTime::now_utc()
            .replace_nanosecond(0)?
            .format(&Rfc3339)?;
        sqlx::query("INSERT OR IGNORE INTO ledger (id, created_at) VALUES (1, ?)")
            .bind(now)
            .execute(&pool)
            .await?;
        let created_at: String = sqlx::query_scalar("SELECT created_at FROM ledger")
            .fetch_one(&pool)
            .await?;
        let created_at = OffsetDateTime::parse(&created_at, &Rfc3339)?;

        Ok(Ledger {
            pool,
            db_path,
            archive_dir,
            created_at,
            filing: Default::default(),
        })
    }

    pub fn created_at(&self) -> OffsetDateTime {
        self.created_at
    }

    pub fn archive_dir(&self) -> &Path {
        &self.archive_dir
    }

    /// The lock held while a document is filed, and while the conversion
    /// replaces the accounts it is filed under.
    pub(crate) fn filing(&self) -> &tokio::sync::Mutex<()> {
        &self.filing
    }

    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Closes the ledger for good, on the way out of the process,
    /// checkpointing its WAL into the database file and removing it.
    ///
    /// SQLite does that when the last connection closes, but the pool's may
    /// close at the same moment, and each then sees another still open and
    /// leaves the WAL. So once the pool is closed and dropped, one connection
    /// more is opened and closed: alone, it is the last. That is retried until
    /// the WAL is gone, since a pool connection may still be finishing. Taken
    /// from trip-archive (its US-47).
    pub async fn close(self) -> anyhow::Result<()> {
        let Ledger { pool, db_path, .. } = self;
        pool.close().await;
        drop(pool);
        let wal = wal_path(&db_path);
        let deadline = tokio::time::Instant::now() + CLOSE_PATIENCE;
        loop {
            options(&db_path).connect().await?.close().await?;
            if !wal.exists() {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                tracing::warn!("The ledger's WAL outlived closing it; the next start recovers it");
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// How long [`Ledger::close`] waits for the pool's connections to finish
/// closing, at most.
const CLOSE_PATIENCE: Duration = Duration::from_secs(2);

/// The WAL SQLite keeps beside the database at `db_path`.
fn wal_path(db_path: &Path) -> PathBuf {
    let mut wal = db_path.as_os_str().to_owned();
    wal.push("-wal");
    wal.into()
}

fn options(db_path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(db_path)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reopening_the_data_directory_keeps_the_ledger_and_the_archive() {
        let data = tempfile::tempdir().unwrap();

        let first = Ledger::open(data.path()).await.unwrap();
        let created_at = first.created_at();
        first.close().await.unwrap();

        // A redeploy: a new process on the same volume.
        let again = Ledger::open(data.path()).await.unwrap();
        assert_eq!(again.created_at(), created_at);
        assert!(again.archive_dir().is_dir());
        assert!(again.archive_dir().starts_with(data.path()));
        again.close().await.unwrap();
    }

    #[tokio::test]
    async fn closing_the_ledger_folds_its_wal_into_the_database_file() {
        // When Fly.io stops the machine, everything written must be in the
        // database file itself, not in a WAL the next boot has to recover.
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        ledger.close().await.unwrap();

        let db_path = data.path().join(DB_FILENAME);
        assert!(db_path.exists());
        assert!(!wal_path(&db_path).exists());
    }
}
