//! The ledger (SQLite) and the statement archive (files) in the data
//! directory, which on Fly.io is the persistent volume (ADR-0007).

use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::{
    ConnectOptions, Connection, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::clock::Clock;
use crate::exchange_rate::ExchangeRates;
use crate::online_price::OnlinePrices;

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
    /// Held through each [`Ledger::change`] (ADR-0009): so that two uploads
    /// at once cannot both file the same statement (US-17), and no change
    /// comes between one and bringing the archive, the import and the
    /// categorization in step.
    changing: std::sync::Arc<tokio::sync::Mutex<()>>,
    /// Where the exchange rates come from when one is not kept (US-45).
    exchange_rates: ExchangeRates,
    /// Where the prices of securities come from when one is not kept
    /// (US-59).
    online_prices: OnlinePrices,
    /// What day it is: the system's, in a test build the fixed
    /// [`crate::clock::TEST_DAY`].
    clock: Clock,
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
            changing: Default::default(),
            exchange_rates: ExchangeRates::without_source(),
            online_prices: OnlinePrices::without_source(),
            #[cfg(not(test))]
            clock: Clock::system(),
            #[cfg(test)]
            clock: Clock::fixed(crate::clock::TEST_DAY),
        })
    }

    /// The ledger, fetching the exchange rates it does not keep through
    /// `exchange_rates`; without, it has only those it keeps. Set before
    /// the ledger is cloned.
    pub fn with_exchange_rates(self, exchange_rates: ExchangeRates) -> Ledger {
        Ledger {
            exchange_rates,
            ..self
        }
    }

    pub fn exchange_rates(&self) -> &ExchangeRates {
        &self.exchange_rates
    }

    /// The ledger, fetching the prices of securities it does not keep
    /// through `online_prices` (US-59); without, it has only those it
    /// keeps. Set before the ledger is cloned.
    pub fn with_online_prices(self, online_prices: OnlinePrices) -> Ledger {
        Ledger {
            online_prices,
            ..self
        }
    }

    pub fn online_prices(&self) -> &OnlinePrices {
        &self.online_prices
    }

    /// Today, for every rule that depends on it; a moment is the
    /// system's.
    pub fn today(&self) -> time::Date {
        self.clock.today()
    }

    /// Makes `day` today for this ledger and its clones.
    #[cfg(test)]
    pub fn set_today(&self, day: time::Date) {
        self.clock.set(day);
    }

    /// A session of exchange rates for one look at a screen or one change
    /// (US-45).
    pub fn rates(&self) -> crate::exchange_rate::Session<'_> {
        crate::exchange_rate::Session::new(self)
    }

    pub fn created_at(&self) -> OffsetDateTime {
        self.created_at
    }

    pub fn archive_dir(&self) -> &Path {
        &self.archive_dir
    }

    /// Makes a change to the ledger (ADR-0009, ADR-0011): one at a time,
    /// and once `change` succeeded, every document is put where it belongs
    /// under the accounts as they are now, the import is brought in step,
    /// and then the categorization, before the next change may start. What
    /// `change` gives is given back; if it fails, nothing more is done, and
    /// the next change brings the archive, the import and the
    /// categorization in step. A change with nothing in it does only that.
    pub async fn change<T>(
        &self,
        change: impl AsyncFnOnce(&Changing<'_>) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let changing = Changing {
            ledger: self,
            _one_at_a_time: self.changing.lock().await,
        };
        let changed = change(&changing).await?;
        crate::archive::put_in_place(&changing).await?;
        crate::import::catch_up(&changing).await?;
        crate::categorize::catch_up(&changing).await?;
        Ok(changed)
    }

    /// Reads the ledger with no change coming between (see
    /// [`Ledger::change`]): what `read` reads in several steps is of one
    /// state of it, though it holds up the changes meanwhile.
    pub async fn read_still<T>(
        &self,
        read: impl AsyncFnOnce(&Ledger) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let _one_at_a_time = self.changing.lock().await;
        read(self).await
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

/// The ledger while a [`Ledger::change`] is made: what needs no other change
/// to come between takes it rather than the [`Ledger`].
pub struct Changing<'a> {
    ledger: &'a Ledger,
    _one_at_a_time: tokio::sync::MutexGuard<'a, ()>,
}

impl std::ops::Deref for Changing<'_> {
    type Target = Ledger;

    fn deref(&self) -> &Ledger {
        self.ledger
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
