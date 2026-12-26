//! The notebook's configuration file (US-13, US-29): where `my-money-convert`
//! finds the KMyMoney file, the category mapping, the owner's folders of
//! statements and bank documents, and the app. The API key is not in it:
//! it comes from `MY_MONEY_API_KEY`, so the file can be shown around.
//!
//! ```toml
//! app        = "https://my-money.fly.dev"
//! kmymoney   = "data/Penger.kmy"
//! mapping    = "data/categories.toml"
//! statements = ["~/Bank/DNB/Kontoutskrift", "~/Bank/N26", "~/Bank/DKB"]
//! documents  = ["~/Bank/DNB", "~/Bank/N26", "~/Bank/DKB"]
//! ```
//!
//! A relative path is taken from the folder the file is in; `~/` is the
//! home folder.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::Deserialize;

/// Where the command looks for the file unless told otherwise.
pub const DEFAULT_PATH: &str = "my-money.toml";

/// The settings of the commands on the notebook.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// The app's address, such as `https://my-money.fly.dev`, for the
    /// commands that send to it.
    pub app: Option<String>,
    pub kmymoney: PathBuf,
    pub mapping: PathBuf,
    /// The folders of the statements: every PDF in them and below is one.
    pub statements: Vec<PathBuf>,
    /// The folders of all bank documents, statements among them; the
    /// statements' folders unless given.
    pub documents: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    app: Option<String>,
    kmymoney: String,
    mapping: String,
    #[serde(default)]
    statements: Vec<String>,
    documents: Option<Vec<String>>,
}

impl Config {
    /// Reads the file at `path`.
    pub fn read(path: &Path) -> anyhow::Result<Config> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading the configuration {}", path.display()))?;
        let folder = path.parent().unwrap_or(Path::new(""));
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Config::parse(&text, folder, home.as_deref())
            .with_context(|| format!("reading the configuration {}", path.display()))
    }

    /// The configuration `text` says, of a file in `folder`.
    pub fn parse(text: &str, folder: &Path, home: Option<&Path>) -> anyhow::Result<Config> {
        let file: File = toml::from_str(text)?;
        let path = |text: &str| -> anyhow::Result<PathBuf> {
            if let Some(rest) = text.strip_prefix("~/") {
                let Some(home) = home else {
                    bail!("{text:?} starts in the home folder, but HOME is not set");
                };
                return Ok(home.join(rest));
            }
            Ok(folder.join(text))
        };
        let paths = |texts: &[String]| {
            texts
                .iter()
                .map(|t| path(t))
                .collect::<anyhow::Result<Vec<_>>>()
        };
        let statements = paths(&file.statements)?;
        Ok(Config {
            app: file.app,
            kmymoney: path(&file.kmymoney)?,
            mapping: path(&file.mapping)?,
            documents: match &file.documents {
                Some(documents) => paths(documents)?,
                None => statements.clone(),
            },
            statements,
        })
    }

    /// The app's address, which a command that sends to it needs.
    pub fn app(&self) -> anyhow::Result<&str> {
        self.app
            .as_deref()
            .context("the configuration names no app; add app = \"https://…\"")
    }
}

/// Every PDF in `folders` and the folders in them, in order.
pub fn pdfs_in(folders: &[PathBuf]) -> anyhow::Result<Vec<PathBuf>> {
    with_extensions_in(folders, &["pdf"])
}

/// Every PDF and every zip of them (US-91) in `folders` and the folders in
/// them, in order.
pub fn uploads_in(folders: &[PathBuf]) -> anyhow::Result<Vec<PathBuf>> {
    with_extensions_in(folders, &["pdf", "zip"])
}

/// Every file with one of `extensions` in `folders` and the folders in
/// them, in order.
fn with_extensions_in(folders: &[PathBuf], extensions: &[&str]) -> anyhow::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut to_read = folders.to_vec();
    while let Some(folder) = to_read.pop() {
        for entry in
            std::fs::read_dir(&folder).with_context(|| format!("reading {}", folder.display()))?
        {
            let path = entry?.path();
            if path.is_dir() {
                to_read.push(path);
            } else if path.extension().is_some_and(|extension| {
                extensions
                    .iter()
                    .any(|wanted| extension.eq_ignore_ascii_case(wanted))
            }) {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_taken_from_the_files_folder_or_the_home_folder() {
        let text = r#"
            app = "https://my-money.fly.dev"
            kmymoney = "data/Penger.kmy"
            mapping = "/etc/categories.toml"
            statements = ["~/Bank/DNB", "N26"]
        "#;

        let config =
            Config::parse(text, Path::new("/notebook"), Some(Path::new("/home/me"))).unwrap();

        assert_eq!(
            config,
            Config {
                app: Some("https://my-money.fly.dev".into()),
                kmymoney: "/notebook/data/Penger.kmy".into(),
                mapping: "/etc/categories.toml".into(),
                statements: vec!["/home/me/Bank/DNB".into(), "/notebook/N26".into()],
                documents: vec!["/home/me/Bank/DNB".into(), "/notebook/N26".into()],
            }
        );
    }

    #[test]
    fn a_misspelt_setting_is_refused_rather_than_left_out() {
        let text = "kmymoney = \"a\"\nmapping = \"b\"\nstatement = [\"c\"]";

        let refused = Config::parse(text, Path::new(""), None).unwrap_err();

        assert!(format!("{refused:#}").contains("statement"), "{refused:#}");
    }

    #[test]
    fn the_documents_folders_give_their_zips_too_the_statements_only_their_pdfs() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("2025")).unwrap();
        for name in ["a.pdf", "2025/Mappe.ZIP", "notes.txt"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }
        let folders = [folder.path().to_path_buf()];
        let named = |paths: Vec<PathBuf>| -> Vec<String> {
            paths
                .iter()
                .map(|path| {
                    path.strip_prefix(folder.path())
                        .unwrap()
                        .display()
                        .to_string()
                })
                .collect()
        };

        assert_eq!(named(pdfs_in(&folders).unwrap()), ["a.pdf"]);
        assert_eq!(
            named(uploads_in(&folders).unwrap()),
            ["2025/Mappe.ZIP", "a.pdf"]
        );
    }
}
