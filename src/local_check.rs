//! The checks on the owner's real statements and bank documents, run on the
//! notebook where they are, since they never go into the repo (US-18,
//! US-19, US-21, US-23–US-27). Each files every PDF, one by one, into a
//! ledger of its own in a temporary folder, holding the accounts converted
//! from the KMyMoney file, as the app would on upload. Nothing is sent to
//! the deployed app, and nothing of it is kept.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use axum::body::Bytes;
use my_money_types::{Kind, Outcome, Place};

use crate::history::{Account, History, LAST_DAY};
use crate::language::Language;
use crate::ledger::Ledger;
use crate::recognition::{self, Recognized};
use crate::statements::file_one;

/// What a check found: lines to look through, and the problems that make it
/// fail.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub lines: Vec<String>,
    pub problems: Vec<String>,
}

impl Report {
    /// The report as the command prints it: the lines, then the problems.
    pub fn text(&self) -> String {
        let mut text: String = self.lines.iter().map(|line| format!("{line}\n")).collect();
        if !self.problems.is_empty() {
            text += &format!("{} problems:\n", self.problems.len());
            for problem in &self.problems {
                text += &format!("  {problem}\n");
            }
        }
        text
    }
}

/// A ledger of its own over `accounts`, in a temporary folder that goes
/// with it.
struct Trial {
    ledger: Ledger,
    _data: tempfile::TempDir,
}

impl Trial {
    async fn of(accounts: Vec<Account>) -> anyhow::Result<Trial> {
        let data = tempfile::tempdir().context("making a temporary folder")?;
        let ledger = Ledger::open(data.path()).await?;
        let history = History {
            accounts,
            ..History::default()
        };
        crate::conversion::put(&ledger, &history).await?;
        Ok(Trial {
            ledger,
            _data: data,
        })
    }

    /// Files `pdf` as an upload would.
    async fn file(&self, pdf: &Path, bytes: &[u8]) -> anyhow::Result<Outcome> {
        let name = pdf
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let (outcome, _) = file_one(
            &self.ledger,
            Language::default(),
            &name,
            Bytes::copy_from_slice(bytes),
        )
        .await?;
        Ok(outcome)
    }

    async fn close(self) -> anyhow::Result<()> {
        self.ledger.close().await
    }
}

/// Every statement in `pdfs`, filed with `accounts`, must be filed under an
/// account, or be already there as another file of the same statement;
/// none is refused or left to file, and of each the opening balance is read
/// (US-19). Each an importer reads, of a period ending after the cutover,
/// is imported and its opening balance plus its transactions gives its
/// closing balance (US-23), or is replaced by a later issued one (US-27).
pub async fn statements(accounts: Vec<Account>, pdfs: &[PathBuf]) -> anyhow::Result<Report> {
    let trial = Trial::of(accounts).await?;
    let mut report = Report::default();
    let mut filed: BTreeMap<String, usize> = BTreeMap::new();
    let (mut already_there, mut imported) = (0, 0);
    for pdf in pdfs {
        let bytes = std::fs::read(pdf).with_context(|| format!("reading {}", pdf.display()))?;
        let shown = pdf.display();
        let statement = recognition::recognize_statement(&bytes);
        // What a new account made from it would start at (US-19).
        if statement.as_ref().is_some_and(|s| s.opening.is_none()) {
            report
                .problems
                .push(format!("{shown}: no opening balance read"));
        }
        let after_cutover = statement
            .as_ref()
            .is_some_and(|s| s.period.end.as_str() > LAST_DAY);
        let reading = crate::import::read(&bytes).filter(|_| after_cutover);
        if let Some(Ok(read)) = reading.as_ref().map(|reading| &reading.result) {
            let sum: i64 = read.transactions.iter().map(|t| t.amount).sum();
            if read.opening.amount + sum != read.closing.amount {
                report.problems.push(format!(
                    "{shown}: its opening balance {} and its transactions {sum} do not give its closing balance {}",
                    read.opening.amount, read.closing.amount
                ));
            }
        }
        let mut count = |account: &Option<String>| {
            *filed
                .entry(account.clone().unwrap_or_else(|| "(no account)".into()))
                .or_default() += 1;
        };
        match trial.file(pdf, &bytes).await? {
            Outcome::Filed(filing) => {
                if reading.is_some() {
                    report
                        .problems
                        .push(format!("{shown}: only filed, not imported"));
                }
                count(&filing.account);
            }
            Outcome::Imported {
                filing,
                transactions,
            } => {
                imported += 1;
                report
                    .lines
                    .push(format!("{shown}: {transactions} transactions imported"));
                count(&filing.account);
            }
            Outcome::NotImported { filing, problem } => {
                report
                    .problems
                    .push(format!("{shown}: not imported, {problem:?}"));
                count(&filing.account);
            }
            Outcome::Replaced { filing, by } => {
                report
                    .lines
                    .push(format!("{shown}: replaced by statement {}", by.id));
                count(&filing.account);
            }
            Outcome::AlreadyThere { file, .. } => {
                already_there += 1;
                report
                    .lines
                    .push(format!("{shown}: already there as {file}"));
            }
            Outcome::Refused(refusal) => {
                report
                    .problems
                    .push(format!("{shown}: refused, {refusal:?}"));
            }
            Outcome::ToFile(read) => report.problems.push(match read {
                None if !recognition::is_readable(&bytes) => {
                    format!("{shown}: the PDF reader cannot read it, left to file")
                }
                None => format!("{shown}: not recognized, left to file"),
                Some(read) => format!(
                    "{shown}: left to file, read as {} {} {:?}",
                    read.bank, read.number, read.kind
                ),
            }),
        }
    }
    for (account, count) in &filed {
        report
            .lines
            .push(format!("{count:4} filed under {account}"));
    }
    report.lines.push(format!(
        "{} statements: {already_there} already there, {imported} imported",
        pdfs.len()
    ));
    trial.close().await?;
    Ok(report)
}

/// Lists every PDF in `pdfs`, filed with `accounts`, that is not a statement
/// the app recognizes: a bank document with its filing, or one left to file,
/// for the owner to look through (US-21). None may be refused, and no
/// statement taken for a bank document.
pub async fn documents(accounts: Vec<Account>, pdfs: &[PathBuf]) -> anyhow::Result<Report> {
    let trial = Trial::of(accounts).await?;
    let mut report = Report::default();
    let (mut statements, mut documents, mut left) = (0, 0, 0);
    for pdf in pdfs {
        let bytes = std::fs::read(pdf).with_context(|| format!("reading {}", pdf.display()))?;
        let shown = pdf.display();
        let place = match trial.file(pdf, &bytes).await? {
            Outcome::Filed(filing)
            | Outcome::Imported { filing, .. }
            | Outcome::NotImported { filing, .. }
            | Outcome::Replaced { filing, .. } => Place::Filed(filing),
            Outcome::ToFile(read) => Place::ToFile(read),
            Outcome::AlreadyThere { file, .. } => {
                report
                    .lines
                    .push(format!("{shown}: already there as {file}"));
                continue;
            }
            Outcome::Refused(refusal) => {
                report
                    .problems
                    .push(format!("{shown}: refused, {refusal:?}"));
                continue;
            }
        };
        match (&place, recognition::recognize(&bytes)) {
            (_, Some(Recognized::Statement(_))) => {
                statements += 1;
                continue;
            }
            (Place::Filed(filing), _) if matches!(filing.kind, Kind::Statement(_)) => {
                report
                    .problems
                    .push(format!("{shown}: filed as a statement it is not"));
            }
            (Place::Filed(_), _) => documents += 1,
            (Place::ToFile(_), _) => left += 1,
        }
        let unreadable = matches!(place, Place::ToFile(None)) && !recognition::is_readable(&bytes);
        let note = if unreadable {
            " (the PDF reader cannot read it)"
        } else {
            ""
        };
        report
            .lines
            .push(format!("{shown}: {}{note}", described(&place)));
    }
    report.lines.push(format!(
        "{documents} bank documents filed, {left} left to file, {statements} statements"
    ));
    trial.close().await?;
    Ok(report)
}

/// Where a document went: its bank, account, type and date.
fn described(place: &Place) -> String {
    match place {
        Place::Filed(filing) => {
            let (when, what) = match &filing.kind {
                Kind::Statement(period) => (
                    format!("{:?}–{}", period.start, period.end),
                    "statement".to_string(),
                ),
                Kind::BankDocument {
                    date,
                    document_type,
                } => (
                    date.clone(),
                    document_type.map_or("-".into(), |t| t.code().to_string()),
                ),
            };
            let account = filing.account.as_deref().unwrap_or("(the bank's own)");
            format!("{} · {account} · {what} · {when}", filing.bank)
        }
        Place::ToFile(None) => "LEFT TO FILE".to_string(),
        Place::ToFile(Some(read)) => format!(
            "LEFT TO FILE, read as {} {} {:?}",
            read.bank, read.number, read.kind
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::accounts;

    fn samples(names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|name| format!("{}/testdata/{name}.pdf", env!("CARGO_MANIFEST_DIR")).into())
            .collect()
    }

    #[tokio::test]
    async fn statements_of_known_accounts_that_add_up_pass() {
        let pdfs = samples(&[
            "statements/dnb-current",
            "statements/n26",
            "statements/dkb-new",
        ]);

        let report = statements(accounts(), &pdfs).await.unwrap();

        assert_eq!(report.problems, Vec::<String>::new());
        assert!(
            report
                .lines
                .contains(&"   1 filed under DNB brukskonto".to_string())
        );
    }

    #[tokio::test]
    async fn a_statement_of_no_account_or_a_bank_document_among_the_statements_fails() {
        let pdfs = samples(&["statements/dnb-current", "documents/letter"]);
        let without_dnb: Vec<Account> = accounts()
            .into_iter()
            .filter(|a| a.name != "DNB brukskonto")
            .collect();

        let report = statements(without_dnb, &pdfs).await.unwrap();

        assert_eq!(report.problems.len(), 2, "{:?}", report.problems);
        assert!(report.problems[0].contains("left to file, read as DNB 1234.56.78903"));
        assert!(report.problems[1].contains("not recognized, left to file"));
    }

    #[tokio::test]
    async fn bank_documents_are_listed_with_their_filing_and_statements_only_counted() {
        let pdfs = samples(&["documents/dnb-tax-summary", "statements/dnb-current"]);

        let report = documents(accounts(), &pdfs).await.unwrap();

        assert_eq!(report.problems, Vec::<String>::new());
        assert_eq!(report.lines.len(), 2, "{:?}", report.lines);
        assert!(
            report.lines[0].contains("dnb-tax-summary.pdf: DNB · "),
            "{}",
            report.lines[0]
        );
        assert_eq!(
            report.lines[1],
            "1 bank documents filed, 0 left to file, 1 statements"
        );
    }

    #[tokio::test]
    async fn a_pdf_the_reader_cannot_read_is_named_as_such() {
        let folder = tempfile::tempdir().unwrap();
        let broken = folder.path().join("broken.pdf");
        std::fs::write(&broken, crate::test_app::changed("dnb-current", "BT", "/ ")).unwrap();

        let report = statements(accounts(), &[broken]).await.unwrap();

        assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
        assert!(
            report.problems[0].ends_with("broken.pdf: the PDF reader cannot read it, left to file")
        );
    }
}
