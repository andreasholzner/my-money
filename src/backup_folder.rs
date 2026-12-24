//! The backup folder on the notebook (US-10, ADR-0005): what the backup
//! binary pulls from the app's backup routes (US-8), for borg to back up.
//! It is laid out as the app's data directory, so a restore copies it onto
//! a volume as it is, with the beancount file (US-9) beside:
//!
//! ```text
//! ledger.db          the ledger's snapshot
//! ledger.beancount   the ledger as a beancount file, for fava
//! archive/…          every statement and bank document
//! ```
//!
//! A run builds the new backup in a folder of its own beside the backup
//! folder, `.<name>.incoming`, and swaps the two in one step only once it
//! has arrived complete: until then the previous backup is untouched, and
//! after it the folder holds exactly the new one. A document the previous
//! backup holds at the same path with the same size is taken from there
//! rather than downloaded again, as documents do not change once filed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use serde::Deserialize;

use crate::backup::{BEANCOUNT_PATH, CONFIRMED_PATH, DOCUMENTS_PATH, LEDGER_PATH};
use crate::beancount::ARCHIVE_FOLDER;
use crate::ledger::DB_FILENAME;

/// The beancount file's name in the backup folder.
const BEANCOUNT_FILENAME: &str = "ledger.beancount";

/// One run's settings, from the backup binary's configuration file:
///
/// ```toml
/// app     = "https://my-money.fly.dev"
/// api_key = "…"                          # from the settings screen (US-8)
/// folder  = "/run/media/me/backup/my-money"
/// ```
///
/// A relative folder is taken from the file's folder, `~/` from the home
/// folder. No `Debug`: it holds the API key.
pub struct Config {
    /// The app's address, such as `https://my-money.fly.dev`.
    pub app: String,
    pub api_key: String,
    /// The backup folder.
    pub folder: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    app: String,
    api_key: String,
    folder: String,
}

/// The configuration file's path unless the command names another:
/// `$XDG_CONFIG_HOME/my-money/backup.toml`, or under `~/.config`.
pub fn default_config_path() -> anyhow::Result<PathBuf> {
    let config_home = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(config_home) => PathBuf::from(config_home),
        None => PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join(".config"),
    };
    Ok(config_home.join("my-money").join("backup.toml"))
}

impl Config {
    /// Reads the file at `path`.
    pub fn read(path: &Path) -> anyhow::Result<Config> {
        let context = || format!("reading the configuration {}", path.display());
        let text = std::fs::read_to_string(path).with_context(context)?;
        let folder = path.parent().unwrap_or(Path::new(""));
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Config::parse(&text, folder, home.as_deref()).with_context(context)
    }

    /// The configuration `text` says, of a file in `folder`.
    pub fn parse(text: &str, folder: &Path, home: Option<&Path>) -> anyhow::Result<Config> {
        let file: ConfigFile = toml::from_str(text)?;
        let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"];
        let on_this_machine = local.iter().any(|prefix| {
            file.app.strip_prefix(prefix).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with(':') || rest.starts_with('/')
            })
        });
        if !file.app.starts_with("https://") && !on_this_machine {
            bail!(
                "app = {:?} must start with https://, so the API key is sent encrypted",
                file.app
            );
        }
        let api_key = file.api_key.trim();
        if api_key.is_empty() {
            bail!("api_key is blank; make one on the app's settings screen");
        }
        let folder = match file.folder.strip_prefix("~/") {
            Some(rest) => home
                .with_context(|| {
                    format!(
                        "{:?} starts in the home folder, but HOME is not set",
                        file.folder
                    )
                })?
                .join(rest),
            None => folder.join(&file.folder),
        };
        Ok(Config {
            app: file.app,
            api_key: api_key.to_string(),
            folder,
        })
    }
}

/// What a run did with the documents.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pulled {
    /// Documents downloaded, as the previous backup did not hold them.
    pub fetched: usize,
    /// Documents taken from the previous backup.
    pub kept: usize,
}

/// A document as the backup lists it.
#[derive(Deserialize)]
struct Listed {
    path: String,
    size: u64,
}

/// Pulls the whole backup from the app into the backup folder, and tells
/// the app once it is in place (US-12). On any failure the previous backup
/// stays as it was and the app is told nothing.
pub fn pull(config: &Config) -> anyhow::Result<Pulled> {
    let folder = &config.folder;
    let (parent, name) = match (folder.parent(), folder.file_name()) {
        (Some(parent), Some(name)) => (parent, name),
        _ => bail!("{} cannot be the backup folder", folder.display()),
    };
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    if !parent.is_dir() {
        bail!(
            "{} does not exist; is the backup disk mounted?",
            parent.display()
        );
    }
    let beside = |suffix: &str| {
        let mut beside = std::ffi::OsString::from(".");
        beside.push(name);
        beside.push(suffix);
        parent.join(beside)
    };
    let previous = beside(".previous");
    put_back(folder, &previous)?;
    let incoming = Incoming(beside(".incoming"));
    // What an interrupted run left.
    incoming.remove()?;
    std::fs::create_dir(&incoming.0)
        .with_context(|| format!("creating {}", incoming.0.display()))?;

    let app = BackupRoutes::new(config);
    app.download(LEDGER_PATH, &incoming.0.join(DB_FILENAME), None)
        .context("pulling the ledger's snapshot")?;
    app.download(BEANCOUNT_PATH, &incoming.0.join(BEANCOUNT_FILENAME), None)
        .context("pulling the beancount file")?;
    let pulled = pull_documents(&app, folder, &incoming.0)?;

    swap_in(&incoming.0, folder, &previous)?;
    app.confirm().context("telling the app of the backup")?;
    // The previous backup, now in `incoming`.
    incoming.remove()?;
    Ok(pulled)
}

/// Only the ledger's snapshot, into the file `to`: what a deploy rehearses
/// its migrations on (see [`crate::rehearsal`]).
pub fn pull_ledger(config: &Config, to: &Path) -> anyhow::Result<()> {
    BackupRoutes::new(config)
        .download(LEDGER_PATH, to, None)
        .context("pulling the ledger's snapshot")
}

/// Every document the app lists, into `incoming`'s archive: from the
/// previous backup in `folder` if it holds it whole, else downloaded.
fn pull_documents(app: &BackupRoutes, folder: &Path, incoming: &Path) -> anyhow::Result<Pulled> {
    let listed: Vec<Listed> = app
        .get(DOCUMENTS_PATH)
        .and_then(|response| {
            let mut response = response;
            Ok(response.body_mut().read_json()?)
        })
        .context("listing the documents")?;
    let mut pulled = Pulled::default();
    std::fs::create_dir(incoming.join(ARCHIVE_FOLDER))?;
    for document in &listed {
        let relative = relative_path(&document.path)?;
        let previous = folder.join(ARCHIVE_FOLDER).join(&relative);
        let to = incoming.join(ARCHIVE_FOLDER).join(&relative);
        std::fs::create_dir_all(to.parent().expect("a document's path has a folder"))?;
        let held = std::fs::symlink_metadata(&previous)
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() == document.size);
        if held && link_or_copy(&previous, &to).is_ok() {
            pulled.kept += 1;
        } else {
            app.download(&document_url(&document.path), &to, Some(document.size))
                .with_context(|| format!("pulling the document {}", document.path))?;
            pulled.fetched += 1;
        }
    }
    Ok(pulled)
}

/// A document's path as the app lists it, as a path in the archive: names
/// only, none empty, `.` or `..`, so it stays in the backup folder.
fn relative_path(path: &str) -> anyhow::Result<PathBuf> {
    let mut relative = PathBuf::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains('\0') {
            bail!("the app lists a document at {path:?}, outside the archive");
        }
        relative.push(part);
    }
    Ok(relative)
}

/// The previous backup's `from` in the new one at `to`, leaving `from` as it
/// is: a hard link, which costs no room, or a copy where the disk has none.
fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(from, to) {
        Ok(()) => Ok(()),
        Err(_) => std::fs::copy(from, to).map(|_| ()),
    }
}

/// The address of the document at `path`, each part percent-encoded.
fn document_url(path: &str) -> String {
    let mut url = DOCUMENTS_PATH.to_string();
    for part in path.split('/') {
        url.push('/');
        for byte in part.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                url.push(byte as char);
            } else {
                url.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    url
}

/// Puts the complete new backup in `incoming` in place of `folder`; the
/// previous one is then in `incoming`. In one step where the disk can swap
/// two folders; else in two renames by way of `previous`, which
/// [`put_back`] undoes if a run stops between them. The first run has no
/// previous backup.
fn swap_in(incoming: &Path, folder: &Path, previous: &Path) -> anyhow::Result<()> {
    let context = || {
        format!(
            "putting the new backup from {} in place of {}; the backup folder must be a \
             folder of its own on the disk, not the disk's mount point",
            incoming.display(),
            folder.display()
        )
    };
    if std::fs::symlink_metadata(folder).is_err() {
        std::fs::rename(incoming, folder).with_context(context)?;
    } else {
        let exchanged = rustix::fs::renameat_with(
            rustix::fs::CWD,
            incoming,
            rustix::fs::CWD,
            folder,
            rustix::fs::RenameFlags::EXCHANGE,
        );
        match exchanged {
            Ok(()) => {}
            // vfat, exFAT and the like cannot swap.
            Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOTSUP) => {
                std::fs::rename(folder, previous).with_context(context)?;
                std::fs::rename(incoming, folder).with_context(context)?;
                std::fs::rename(previous, incoming).with_context(context)?;
            }
            Err(error) => return Err(std::io::Error::from(error)).with_context(context),
        }
    }
    // The swap itself on the disk, before the app is told of it.
    if let Some(parent) = folder.parent() {
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        std::fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

/// The previous backup back in `folder` if a run stopped halfway through
/// [`swap_in`]'s two renames.
fn put_back(folder: &Path, previous: &Path) -> anyhow::Result<()> {
    if std::fs::symlink_metadata(previous).is_ok() {
        if std::fs::symlink_metadata(folder).is_err() {
            std::fs::rename(previous, folder)
                .with_context(|| format!("putting back {}", previous.display()))?;
        } else {
            std::fs::remove_dir_all(previous)
                .with_context(|| format!("removing {}", previous.display()))?;
        }
    }
    Ok(())
}

/// The folder a run builds the new backup in, beside the backup folder.
struct Incoming(PathBuf);

impl Incoming {
    fn remove(&self) -> anyhow::Result<()> {
        match std::fs::remove_dir_all(&self.0) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error).with_context(|| format!("removing {}", self.0.display()))
            }
            _ => Ok(()),
        }
    }
}

impl Drop for Incoming {
    /// A failed run leaves nothing beside the backup folder.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The app's backup routes, opened with the API key.
struct BackupRoutes<'a> {
    agent: ureq::Agent,
    url: &'a str,
    api_key: &'a str,
}

impl<'a> BackupRoutes<'a> {
    fn new(config: &'a Config) -> BackupRoutes<'a> {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(30)))
            // A stopped machine starts first, and the snapshot is made
            // before its first byte; then no read waits more than a minute.
            .timeout_recv_response(Some(Duration::from_secs(300)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build()
            .into();
        BackupRoutes {
            agent,
            url: config.app.trim_end_matches('/'),
            api_key: &config.api_key,
        }
    }

    /// The API key as the backup's routes take it (US-8).
    fn authorization(&self) -> String {
        format!("Bearer {}", self.api_key)
    }

    fn get(&self, path: &str) -> anyhow::Result<ureq::http::Response<ureq::Body>> {
        let response = self
            .agent
            .get(format!("{}{path}", self.url))
            .header("Authorization", self.authorization())
            .call()?;
        answered(response)
    }

    /// The body at `path` into the file `to`, if it arrives whole: as long
    /// as its `Content-Length` says, and as `size` if given.
    fn download(&self, path: &str, to: &Path, size: Option<u64>) -> anyhow::Result<()> {
        let mut response = self.get(path)?;
        let announced: Option<u64> = response
            .headers()
            .get("content-length")
            .and_then(|length| length.to_str().ok()?.parse().ok());
        let mut file =
            std::fs::File::create(to).with_context(|| format!("writing {}", to.display()))?;
        let written = std::io::copy(&mut response.body_mut().as_reader(), &mut file)?;
        file.flush()?;
        file.sync_all()?;
        for expected in [announced, size].into_iter().flatten() {
            if written != expected {
                bail!("{written} bytes arrived of {expected}");
            }
        }
        Ok(())
    }

    fn confirm(&self) -> anyhow::Result<()> {
        let response = self
            .agent
            .post(format!("{}{CONFIRMED_PATH}", self.url))
            .header("Authorization", self.authorization())
            .send_empty()?;
        answered(response).map(|_| ())
    }
}

/// `response` if it is a success, else what went wrong.
fn answered(
    mut response: ureq::http::Response<ureq::Body>,
) -> anyhow::Result<ureq::http::Response<ureq::Body>> {
    let status = response.status().as_u16();
    match status {
        200..=299 => Ok(response),
        401 => bail!(
            "the app refused the API key; make a new one in the settings and put it in the \
             configuration"
        ),
        _ => {
            let body = response
                .body_mut()
                .with_config()
                .limit(64 * 1024)
                .read_to_string()
                .unwrap_or_default();
            bail!("the app answered {status} {}", body.trim())
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{Router, http::StatusCode, routing::get};

    use super::*;
    use crate::test_app::{App, accounts, app, history, sample, upload};

    /// The app, listening on a port of its own, and its API key.
    struct Served {
        app: App,
        url: String,
        key: String,
    }

    async fn served() -> Served {
        served_with(Router::new()).await
    }

    /// [`served`], answering the routes of `in_front` with them in place
    /// of the app's.
    async fn served_with(in_front: Router) -> Served {
        let app = app(&history(accounts())).await;
        let auth = crate::auth::Auth::new(
            app.ledger.clone(),
            crate::config::Password::new("x".into()).unwrap(),
        );
        let key = auth.make_api_key().await.unwrap().as_str().to_string();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = in_front.fallback_service(app.router.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Served { app, url, key }
    }

    const CONFIG: &str = r#"
        app = "https://my-money.fly.dev"
        api_key = "0123abcd"
        folder = "~/Backup/my-money"
    "#;

    #[test]
    fn the_configuration_names_the_app_the_api_key_and_the_folder() {
        let config = Config::parse(CONFIG, Path::new("/etc"), Some(Path::new("/home/me"))).unwrap();

        assert_eq!(config.app, "https://my-money.fly.dev");
        assert_eq!(config.api_key, "0123abcd");
        assert_eq!(config.folder, Path::new("/home/me/Backup/my-money"));
        let relative = CONFIG.replace("~/Backup", "Backup");
        let config = Config::parse(&relative, Path::new("/etc"), None).unwrap();
        assert_eq!(config.folder, Path::new("/etc/Backup/my-money"));
    }

    #[test]
    fn a_misspelt_or_missing_setting_is_refused() {
        let misspelt = CONFIG.replace("api_key", "apikey");
        let Err(refused) = Config::parse(&misspelt, Path::new(""), None) else {
            panic!()
        };
        assert!(format!("{refused:#}").contains("apikey"), "{refused:#}");
        let blank = CONFIG.replace("0123abcd", " ");
        assert!(Config::parse(&blank, Path::new(""), None).is_err());
    }

    #[test]
    fn the_api_key_goes_to_the_app_only_over_https_unless_on_this_machine() {
        for refused in [
            "http://my-money.fly.dev",
            "ftp://my-money.fly.dev",
            "my-money.fly.dev",
        ] {
            let text = CONFIG.replace("https://my-money.fly.dev", refused);
            assert!(
                Config::parse(&text, Path::new(""), Some(Path::new("/home/me"))).is_err(),
                "{refused}"
            );
        }
        for allowed in ["http://127.0.0.1:3000", "http://localhost:3000/"] {
            let text = CONFIG.replace("https://my-money.fly.dev", allowed);
            assert!(
                Config::parse(&text, Path::new(""), Some(Path::new("/home/me"))).is_ok(),
                "{allowed}"
            );
        }
    }

    /// Pulls from `served` into `folder`, as the binary does.
    async fn pull_into(served: &Served, folder: &Path) -> anyhow::Result<Pulled> {
        let config = Config {
            app: served.url.clone(),
            api_key: served.key.clone(),
            folder: folder.to_owned(),
        };
        tokio::task::spawn_blocking(move || pull(&config))
            .await
            .unwrap()
    }

    /// Every file under `folder`, by its path relative to it, with its bytes.
    fn files_in(folder: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files = Vec::new();
        let mut to_read = vec![folder.to_owned()];
        while let Some(dir) = to_read.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    to_read.push(path);
                } else {
                    let relative = path.strip_prefix(folder).unwrap();
                    files.push((
                        relative.to_str().unwrap().to_string(),
                        std::fs::read(&path).unwrap(),
                    ));
                }
            }
        }
        files.sort();
        files
    }

    fn paths(files: &[(String, Vec<u8>)]) -> Vec<&str> {
        files.iter().map(|(path, _)| path.as_str()).collect()
    }

    #[tokio::test]
    async fn one_pull_brings_the_ledger_the_beancount_file_and_every_document() {
        let served = served().await;
        upload(&served.app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let disk = tempfile::tempdir().unwrap();
        let folder = disk.path().join("my-money");

        let pulled = pull_into(&served, &folder).await.unwrap();

        let files = files_in(&folder);
        let archive: Vec<_> = files_in(served.app.ledger.archive_dir());
        assert!(!archive.is_empty());
        let mut expected: Vec<String> = archive
            .iter()
            .map(|(path, _)| format!("archive/{path}"))
            .collect();
        expected.extend(["ledger.beancount".into(), "ledger.db".into()]);
        expected.sort();
        assert_eq!(paths(&files), expected);
        for (path, bytes) in &archive {
            let pulled = files.iter().find(|(p, _)| *p == format!("archive/{path}"));
            assert_eq!(pulled.unwrap().1, *bytes, "{path}");
        }
        let beancount = &files
            .iter()
            .find(|(p, _)| p == "ledger.beancount")
            .unwrap()
            .1;
        let exported = crate::beancount::export(&served.app.ledger).await.unwrap();
        assert_eq!(String::from_utf8_lossy(beancount), exported);
        let ledger = &files.iter().find(|(p, _)| p == "ledger.db").unwrap().1;
        assert!(ledger.starts_with(b"SQLite format 3\0"));
        assert_eq!(
            pulled,
            Pulled {
                fetched: archive.len(),
                kept: 0
            }
        );
        assert!(
            !std::fs::read_dir(disk.path())
                .unwrap()
                .any(|entry| entry.unwrap().file_name() != "my-money"),
            "nothing is left beside the folder"
        );
        served.app.ledger.close().await.unwrap();
    }

    /// Files a document straight into the app's archive.
    fn file(served: &Served, path: &str, bytes: &[u8]) {
        let path = served.app.ledger.archive_dir().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[tokio::test]
    async fn the_next_pull_holds_exactly_the_latest_backup_downloading_only_new_documents() {
        let served = served().await;
        file(&served, "dnb/2025-01.pdf", b"%PDF January");
        file(&served, "dnb/2025-02.pdf", b"%PDF February");
        file(
            &served,
            "n26/Kontoauszug M\u{e4}rz.pdf",
            "%PDF März".as_bytes(),
        );
        let disk = tempfile::tempdir().unwrap();
        let folder = disk.path().join("my-money");
        pull_into(&served, &folder).await.unwrap();
        std::fs::remove_file(served.app.ledger.archive_dir().join("dnb/2025-02.pdf")).unwrap();
        std::fs::remove_dir_all(served.app.ledger.archive_dir().join("n26")).unwrap();
        file(&served, "dnb/2025-03.pdf", b"%PDF March");

        let pulled = pull_into(&served, &folder).await.unwrap();

        assert_eq!(
            pulled,
            Pulled {
                fetched: 1,
                kept: 1
            }
        );
        let files = files_in(&folder);
        assert_eq!(
            paths(&files),
            [
                "archive/dnb/2025-01.pdf",
                "archive/dnb/2025-03.pdf",
                "ledger.beancount",
                "ledger.db"
            ]
        );
        assert_eq!(files[1].1, b"%PDF March");
        assert!(
            crate::backup::last_confirmed(&served.app.ledger)
                .await
                .unwrap()
                .is_some()
        );
        served.app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_that_arrives_cut_short_fails_the_run_and_leaves_the_previous_backup() {
        // The app lists 12 bytes, and the download brings 5 of them.
        let cut_short = Router::new().route(
            "/api/backup/documents/dnb/2025-02.pdf",
            get(|| async { "%PDF " }),
        );
        let served = served_with(cut_short).await;
        file(&served, "dnb/2025-01.pdf", b"%PDF January");
        let disk = tempfile::tempdir().unwrap();
        let folder = disk.path().join("my-money");
        pull_into(&served, &folder).await.unwrap();
        let confirmed = crate::backup::last_confirmed(&served.app.ledger)
            .await
            .unwrap();
        let previous = files_in(&folder);
        file(&served, "dnb/2025-02.pdf", b"%PDF Februar");
        file(&served, "dnb/2025-03.pdf", b"%PDF March");
        sqlx::query("DELETE FROM backup_confirmation")
            .execute(served.app.ledger.pool())
            .await
            .unwrap();

        let failed = pull_into(&served, &folder).await.unwrap_err();

        assert!(
            format!("{failed:#}").contains("dnb/2025-02.pdf"),
            "{failed:#}"
        );
        assert_eq!(files_in(&folder), previous);
        assert!(confirmed.is_some());
        assert_eq!(
            crate::backup::last_confirmed(&served.app.ledger)
                .await
                .unwrap(),
            None,
            "a failed run tells the app nothing"
        );
        assert_eq!(std::fs::read_dir(disk.path()).unwrap().count(), 1);
        served.app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_failing_ledger_snapshot_fails_the_run() {
        let broken = Router::new().route(
            LEDGER_PATH,
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        );
        let served = served_with(broken).await;
        let disk = tempfile::tempdir().unwrap();
        let folder = disk.path().join("my-money");

        let failed = pull_into(&served, &folder).await.unwrap_err();

        assert!(format!("{failed:#}").contains("500"), "{failed:#}");
        assert!(!folder.exists());
        assert_eq!(
            crate::backup::last_confirmed(&served.app.ledger)
                .await
                .unwrap(),
            None
        );
        served.app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_rehearsal_pulls_the_ledger_alone_and_leaves_the_backup_folder_be() {
        let served = served().await;
        let disk = tempfile::tempdir().unwrap();
        let config = Config {
            app: served.url.clone(),
            api_key: served.key.clone(),
            folder: disk.path().join("my-money"),
        };

        let rehearsed = tokio::task::spawn_blocking(move || crate::rehearsal::rehearse(&config))
            .await
            .unwrap()
            .unwrap();

        assert!(rehearsed.after.is_some());
        assert_eq!(rehearsed.before, rehearsed.after);
        assert!(!disk.path().join("my-money").exists());
        assert_eq!(
            crate::backup::last_confirmed(&served.app.ledger)
                .await
                .unwrap(),
            None
        );
        served.app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_wrong_api_key_is_named_as_such() {
        let mut served = served().await;
        served.key = "0".repeat(64);
        let disk = tempfile::tempdir().unwrap();

        let failed = pull_into(&served, &disk.path().join("my-money"))
            .await
            .unwrap_err();

        assert!(format!("{failed:#}").contains("API key"), "{failed:#}");
        served.app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn without_the_backup_disk_nothing_is_pulled() {
        let served = served().await;
        let disk = tempfile::tempdir().unwrap();

        let failed = pull_into(&served, &disk.path().join("unmounted/my-money"))
            .await
            .unwrap_err();

        assert!(format!("{failed:#}").contains("mounted"), "{failed:#}");
        assert!(!disk.path().join("unmounted").exists());
        served.app.ledger.close().await.unwrap();
    }

    /// Restores the backup in `folder` into the empty `data_dir`, as the
    /// restore procedure does onto a fresh volume: its ledger and its
    /// archive, and nothing else.
    fn restore(folder: &Path, data_dir: &Path) {
        std::fs::copy(folder.join(DB_FILENAME), data_dir.join(DB_FILENAME)).unwrap();
        let mut to_copy = vec![PathBuf::from(ARCHIVE_FOLDER)];
        while let Some(relative) = to_copy.pop() {
            std::fs::create_dir(data_dir.join(&relative)).unwrap();
            for entry in std::fs::read_dir(folder.join(&relative)).unwrap() {
                let entry = entry.unwrap();
                let relative = relative.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    to_copy.push(relative);
                } else {
                    std::fs::copy(entry.path(), data_dir.join(relative)).unwrap();
                }
            }
        }
    }

    #[tokio::test]
    async fn a_pulled_backup_restored_into_an_empty_data_directory_serves_the_same_ledger() {
        use crate::test_app::{bank_document, request, text};
        let served = served().await;
        upload(
            &served.app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("brev.pdf", &bank_document()),
            ],
        )
        .await;
        let disk = tempfile::tempdir().unwrap();
        let folder = disk.path().join("my-money");
        pull_into(&served, &folder).await.unwrap();

        assert_eq!(files_in(&folder.join(ARCHIVE_FOLDER)).len(), 2);
        let data = tempfile::tempdir().unwrap();
        restore(&folder, data.path());
        let ledger = crate::ledger::Ledger::open(data.path()).await.unwrap();
        let auth = crate::auth::Auth::new(
            ledger.clone(),
            crate::config::Password::new(crate::test_app::PASSWORD.into()).unwrap(),
        );
        let restored = App {
            router: crate::http::router(
                ledger.clone(),
                auth,
                crate::versions::Versions::unversioned(),
                data.path().join("spa"),
            ),
            // The same login opens it: the device's session is in the ledger.
            session: served.app.session.clone(),
            ledger,
            data,
        };

        for path in [
            my_money_types::OVERVIEW_PATH,
            my_money_types::ARCHIVE_PATH,
            my_money_types::TO_FILE_PATH,
            crate::backup::DOCUMENTS_PATH,
            crate::backup::BEANCOUNT_PATH,
        ] {
            let original = request(&served.app, "GET", path, None).await;
            let answered = request(&restored, "GET", path, None).await;
            assert_eq!(answered.status(), StatusCode::OK, "{path}");
            assert_eq!(text(answered).await, text(original).await, "{path}");
        }
        assert_eq!(
            files_in(restored.ledger.archive_dir()),
            files_in(served.app.ledger.archive_dir())
        );
        restored.ledger.close().await.unwrap();
        served.app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_run_stopped_halfway_through_the_swap_has_the_previous_backup_put_back() {
        // Where the disk cannot swap two folders in one step, the previous
        // backup is set aside for a moment: a run stopped then leaves it so.
        let broken = Router::new().route(
            LEDGER_PATH,
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        );
        let served = served_with(broken).await;
        let disk = tempfile::tempdir().unwrap();
        let folder = disk.path().join("my-money");
        let set_aside = disk.path().join(".my-money.previous");
        std::fs::create_dir_all(set_aside.join(ARCHIVE_FOLDER)).unwrap();
        std::fs::write(set_aside.join(DB_FILENAME), b"the previous ledger").unwrap();

        pull_into(&served, &folder).await.unwrap_err();

        assert_eq!(
            files_in(&folder),
            [(DB_FILENAME.to_string(), b"the previous ledger".to_vec())]
        );
        assert!(!set_aside.exists());
        served.app.ledger.close().await.unwrap();
    }
}
