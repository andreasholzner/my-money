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
use my_money_types::{Kind, Outcome, Place, Refusal};

use crate::history::{Account, History, LAST_DAY};
use crate::language::Language;
use crate::ledger::Ledger;
use crate::recognition;
use crate::statements::file_one;
use crate::unpack;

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

    /// Files `bytes` named `name` as an upload would.
    async fn file(&self, name: &str, bytes: Bytes) -> anyhow::Result<Outcome> {
        let (outcome, _) = file_one(&self.ledger, Language::default(), name, bytes).await?;
        Ok(outcome)
    }

    /// Makes the depot proposed for the statement `bytes` just filed, if
    /// it waits in the list only for it, as the owner would confirm it
    /// (US-92): the depot's name, and the account it is filed under now.
    async fn make_proposed_depot(
        &self,
        bytes: &[u8],
    ) -> anyhow::Result<Option<(String, Option<String>)>> {
        use sha2::{Digest, Sha256};
        let sha256 = Sha256::digest(bytes).to_vec();
        let waiting = crate::archive::to_file(&self.ledger).await?;
        let Some(id) = waiting
            .iter()
            .find(|placed| placed.document.sha256 == sha256)
            .map(|placed| placed.document.id)
        else {
            return Ok(None);
        };
        let Some(depot) = crate::to_file::make_proposed_depot(&self.ledger, id).await? else {
            return Ok(None);
        };
        let account = crate::archive::placed(&self.ledger, id)
            .await?
            .and_then(|placed| {
                placed
                    .filed()
                    .and_then(|(filing, _)| filing.account.clone())
            });
        Ok(Some((depot, account)))
    }

    async fn close(self) -> anyhow::Result<()> {
        self.ledger.close().await
    }
}

/// Every statement in `pdfs`, filed with `accounts`, must be filed under an
/// account, or be already there as another file of the same statement; one
/// that waits only for the depot it names makes it as proposed (US-92), as
/// the owner would, and is filed then (US-85);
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
        match trial
            .file(&name_of(pdf), Bytes::copy_from_slice(&bytes))
            .await?
        {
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
            Outcome::ToFile(Some(_))
                if let Some((depot, account)) = trial.make_proposed_depot(&bytes).await? =>
            {
                report
                    .lines
                    .push(format!("{shown}: the depot {depot} made as proposed"));
                count(&account);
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

/// The name of the file at `path`, as an upload names it.
fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Lists every PDF in `files`, filed with `accounts`, that is not a statement
/// the app recognizes: a bank document with its filing, or one left to file,
/// for the owner to look through (US-21). A zip among them is each file in
/// it, shown by the zip's path and its own (US-91). None may be refused, and
/// no statement taken for a bank document; a file in a zip that the app does
/// not read is only listed. The statements that name a depot are filed
/// first, making it as proposed (US-85).
pub async fn documents(accounts: Vec<Account>, files: &[PathBuf]) -> anyhow::Result<Report> {
    let trial = Trial::of(accounts).await?;
    let mut listing = Listing::default();
    let unpacked = |path: &PathBuf| -> anyhow::Result<Vec<unpack::File>> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        Ok(unpack::files_in(&name_of(path), bytes.into()))
    };
    // First the statements naming a depot, which make it as proposed, so
    // its documents are filed under it whatever comes first (US-85).
    let mut filed_first = std::collections::HashSet::new();
    for path in files {
        for file in unpacked(path)? {
            let Ok(bytes) = file.content else { continue };
            if recognition::recognize_statement(&bytes).is_some_and(|s| s.depot.is_some()) {
                trial.file(&file.name, bytes.clone()).await?;
                trial.make_proposed_depot(&bytes).await?;
                filed_first.insert(bytes);
            }
        }
    }
    for path in files {
        for file in unpacked(path)? {
            let shown = if file.in_zip {
                format!("{}/{}", path.display(), file.name)
            } else {
                path.display().to_string()
            };
            match file.content {
                Ok(bytes) if filed_first.contains(&bytes) => listing.statements += 1,
                Ok(bytes) => {
                    let outcome = trial.file(&file.name, bytes.clone()).await?;
                    listing.list(&shown, file.in_zip, outcome, &bytes);
                }
                Err(refusal) => listing.list(&shown, file.in_zip, Outcome::Refused(refusal), &[]),
            }
        }
    }
    let Listing {
        mut report,
        statements,
        documents,
        left,
    } = listing;
    report.lines.push(format!(
        "{documents} bank documents filed, {left} left to file, {statements} statements"
    ));
    trial.close().await?;
    Ok(report)
}

/// [`documents`]' report as it goes, with how many statements it counted,
/// documents filed and documents left to file.
#[derive(Default)]
struct Listing {
    report: Report,
    statements: usize,
    documents: usize,
    left: usize,
}

impl Listing {
    /// Lists the file shown as `shown`, `bytes` filed with `outcome`, or its
    /// problem. A file `in_zip` that the app does not read is only listed;
    /// one it could not store is a problem.
    fn list(&mut self, shown: &str, in_zip: bool, outcome: Outcome, bytes: &[u8]) {
        let report = &mut self.report;
        let place = match outcome {
            Outcome::Filed(filing)
            | Outcome::Imported { filing, .. }
            | Outcome::NotImported { filing, .. }
            | Outcome::Replaced { filing, .. } => Place::Filed(filing),
            Outcome::ToFile(read) => Place::ToFile(read),
            Outcome::AlreadyThere { file, .. } => {
                report
                    .lines
                    .push(format!("{shown}: already there as {file}"));
                return;
            }
            Outcome::Refused(refusal) if in_zip && refusal != Refusal::NotStored => {
                report.lines.push(format!("{shown}: not read, {refusal:?}"));
                return;
            }
            Outcome::Refused(refusal) => {
                report
                    .problems
                    .push(format!("{shown}: refused, {refusal:?}"));
                return;
            }
        };
        match (&place, recognition::recognize_statement(bytes)) {
            (_, Some(_)) => {
                self.statements += 1;
                return;
            }
            (Place::Filed(filing), _) if matches!(filing.kind, Kind::Statement(_)) => {
                report
                    .problems
                    .push(format!("{shown}: filed as a statement it is not"));
            }
            (Place::Filed(_), _) => self.documents += 1,
            (Place::ToFile(_), _) => self.left += 1,
        }
        let unreadable = matches!(place, Place::ToFile(None)) && !recognition::is_readable(bytes);
        let note = if unreadable {
            " (the PDF reader cannot read it)"
        } else {
            ""
        };
        report
            .lines
            .push(format!("{shown}: {}{note}", described(&place)));
    }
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
    async fn a_statement_waiting_only_for_the_depot_it_names_makes_it_as_proposed() {
        // KMyMoney's Minveo account, the cash account, and no depot (US-85).
        let mut with_minveo = accounts();
        with_minveo.push(crate::test_app::account(
            "Minveo Depot",
            "Minveo",
            Some("001234567006"),
        ));
        let pdfs = samples(&["statements/minveo"]);

        let report = statements(with_minveo, &pdfs).await.unwrap();

        assert_eq!(report.problems, Vec::<String>::new());
        assert!(
            report.lines.iter().any(|line| line
                .ends_with("minveo.pdf: the depot Minveo Depot 001234567006 made as proposed")),
            "{:?}",
            report.lines
        );
        assert!(
            report
                .lines
                .contains(&"   1 filed under Minveo Depot".to_string()),
            "{:?}",
            report.lines
        );
    }

    #[tokio::test]
    async fn the_documents_of_a_depot_are_listed_under_the_depot_its_statements_propose() {
        let mut with_minveo = accounts();
        with_minveo.push(crate::test_app::account(
            "Minveo Depot",
            "Minveo",
            Some("001234567006"),
        ));
        // The notice before the statement that makes its depot.
        let pdfs = samples(&["documents/minveo-trade", "statements/minveo"]);

        let report = documents(with_minveo, &pdfs).await.unwrap();

        assert_eq!(report.problems, Vec::<String>::new());
        assert!(
            report.lines[0].contains("minveo-trade.pdf: Minveo · Minveo Depot 001234567006 · "),
            "{:?}",
            report.lines
        );
        assert_eq!(
            report.lines.last().map(String::as_str),
            Some("1 bank documents filed, 0 left to file, 1 statements")
        );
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
    async fn a_zip_among_the_documents_is_each_file_in_it_by_the_zips_path_and_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let zip = folder.path().join("Mappe.zip");
        std::fs::write(
            &zip,
            crate::test_app::zip_of(&[
                ("Post/", b""),
                (
                    "Post/2016-12-15 Dividende.pdf",
                    &crate::test_app::document_sample("ing-letter"),
                ),
                ("januar.pdf", &crate::test_app::sample("dnb-current")),
                ("liesmich.txt", b"hallo"),
            ]),
        )
        .unwrap();
        let broken = folder.path().join("kaputt.zip");
        std::fs::write(&broken, b"PK\x03\x04 and then nothing").unwrap();

        let report = documents(accounts(), &[zip.clone(), broken.clone()])
            .await
            .unwrap();

        let shown = zip.display();
        assert_eq!(
            report.lines,
            vec![
                format!(
                    "{shown}/Post/2016-12-15 Dividende.pdf: ING Diba · (the bank's own) · letter · 2016-12-15"
                ),
                format!("{shown}/liesmich.txt: not read, NotPdfInZip"),
                "1 bank documents filed, 0 left to file, 1 statements".into(),
            ]
        );
        // A zip in the folder that cannot be read is a problem, as a broken
        // PDF is.
        assert_eq!(
            report.problems,
            vec![format!("{}: refused, BrokenZip", broken.display())]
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
