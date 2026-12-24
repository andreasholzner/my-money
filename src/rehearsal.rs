//! The rehearsal before a deploy (`scripts/deploy.sh`): this build's
//! migrations run on a copy of the deployed ledger, pulled as the backup's
//! snapshot (US-8), so a migration that fails on the ledger's data fails
//! here, and the deploy is refused, rather than on the machine, where the
//! release then cannot boot. The tests build their ledgers from nothing and
//! never meet a migration with rows already in its tables.
//!
//! The copy is kept in a temporary folder of its own, readable only by the
//! owner (it holds the second factor and the sessions), and removed
//! afterwards.

use std::path::Path;

use anyhow::{Context, bail};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use crate::backup_folder::{self, Config};
use crate::ledger::{DB_FILENAME, Ledger};

/// The last migration the copy had and the last it has after this build's.
#[derive(Debug, PartialEq, Eq)]
pub struct Rehearsed {
    pub before: Option<i64>,
    pub after: Option<i64>,
}

impl std::fmt::Display for Rehearsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let at = |version: Option<i64>| version.map_or("none".to_string(), |v| v.to_string());
        if self.before == self.after {
            write!(
                f,
                "The deployed ledger is at migration {}: no migration to rehearse.",
                at(self.after)
            )
        } else {
            write!(
                f,
                "Migrations after {} up to {} ran on a copy of the deployed ledger.",
                at(self.before),
                at(self.after)
            )
        }
    }
}

/// Pulls the deployed ledger's snapshot from the app `config` names and
/// rehearses this build's migrations on it.
pub fn rehearse(config: &Config) -> anyhow::Result<Rehearsed> {
    let copy = tempfile::tempdir().context("making a folder for the ledger's copy")?;
    backup_folder::pull_ledger(config, &copy.path().join(DB_FILENAME))?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(migrate(copy.path()))
}

/// Opens the ledger in `data_dir` as the server does on boot, which runs
/// this build's pending migrations, and checks the ledger it leaves: whole,
/// and every reference pointing at a row that is there.
pub async fn migrate(data_dir: &Path) -> anyhow::Result<Rehearsed> {
    let db_path = data_dir.join(DB_FILENAME);
    let before = last_migration(&db_path).await?;
    let ledger = Ledger::open(data_dir)
        .await
        .context("migrating the copy of the deployed ledger")?;
    ledger.close().await?;

    let mut db = SqliteConnectOptions::new()
        .filename(&db_path)
        .connect()
        .await?;
    let integrity: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_all(&mut db)
        .await?;
    if integrity != ["ok"] {
        bail!(
            "the migrated copy fails the integrity check: {}",
            integrity.join("; ")
        );
    }
    let dangling: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT \"table\" || ' → ' || parent FROM pragma_foreign_key_check",
    )
    .fetch_all(&mut db)
    .await?;
    if !dangling.is_empty() {
        bail!(
            "the migrated copy has references to rows that are not there: {}",
            dangling.join(", ")
        );
    }
    db.close().await?;
    Ok(Rehearsed {
        before,
        after: last_migration(&db_path).await?,
    })
}

/// The last migration applied to the ledger at `db_path`, if any.
async fn last_migration(db_path: &Path) -> anyhow::Result<Option<i64>> {
    let mut db = SqliteConnectOptions::new()
        .filename(db_path)
        .read_only(true)
        .connect()
        .await
        .with_context(|| format!("opening {}", db_path.display()))?;
    let known: bool = sqlx::query_scalar(
        "SELECT count(*) > 0 FROM sqlite_schema WHERE name = '_sqlx_migrations'",
    )
    .fetch_one(&mut db)
    .await?;
    let last = if known {
        sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations WHERE success")
            .fetch_one(&mut db)
            .await?
    } else {
        None
    };
    db.close().await?;
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::{accounts, app, history, sample, upload};

    /// The ledger of an app with a statement imported, copied into a folder
    /// of its own as the snapshot arrives, and the app's last migration.
    async fn deployed_copy() -> (tempfile::TempDir, Option<i64>) {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let copy = tempfile::tempdir().unwrap();
        let db_path = copy.path().join(DB_FILENAME);
        sqlx::query("VACUUM INTO ?")
            .bind(db_path.to_str().unwrap())
            .execute(app.ledger.pool())
            .await
            .unwrap();
        app.ledger.close().await.unwrap();
        let last = last_migration(&db_path).await.unwrap();
        (copy, last)
    }

    async fn on_copy(copy: &tempfile::TempDir, sql: &str) {
        let mut db = SqliteConnectOptions::new()
            .filename(copy.path().join(DB_FILENAME))
            .connect()
            .await
            .unwrap();
        sqlx::raw_sql(sql).execute(&mut db).await.unwrap();
        db.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_ledger_already_migrated_has_nothing_to_rehearse() {
        let (copy, last) = deployed_copy().await;

        let rehearsed = migrate(copy.path()).await.unwrap();

        assert!(last.is_some());
        assert_eq!(
            rehearsed,
            Rehearsed {
                before: last,
                after: last
            }
        );
    }

    #[tokio::test]
    async fn a_ledger_holding_a_migration_this_build_lacks_is_refused() {
        // As when deploying an older commit than the one running: the
        // server would refuse to boot.
        let (copy, _) = deployed_copy().await;
        on_copy(
            &copy,
            "INSERT INTO _sqlx_migrations
                 (version, description, success, checksum, execution_time)
             VALUES (99999, 'from a later commit', 1, x'00', 0)",
        )
        .await;

        let failed = migrate(copy.path()).await.unwrap_err();

        assert!(format!("{failed:#}").contains("99999"), "{failed:#}");
    }

    #[tokio::test]
    async fn a_migrated_ledger_with_a_reference_to_nothing_is_refused() {
        let (copy, _) = deployed_copy().await;
        on_copy(
            &copy,
            "PRAGMA foreign_keys = OFF;
             UPDATE leg SET document_id = 99999 WHERE id = (SELECT min(id) FROM leg);",
        )
        .await;

        let failed = migrate(copy.path()).await.unwrap_err();

        assert!(
            format!("{failed:#}").contains("leg → document"),
            "{failed:#}"
        );
    }
}
