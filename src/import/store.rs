//! Importing statements into the ledger (US-23): a recognized statement of
//! the time after the cutover, filed under an account, is read by its
//! importer as soon as it is filed, and its transactions booked from 2025
//! on are added to that account. What the importer read is recorded with
//! the statement, also when it could not read it in full: then nothing of
//! it is imported.
//!
//! The ledger keeps to the archive by [`catch_up`]: a statement no longer
//! under the account it was imported for takes its transactions with it,
//! and is read again for its account now; one not read yet is read. So the
//! statements in the archive when the importer came are read once, and
//! again after the conversion replaced all transactions (US-13).

use std::collections::HashMap;

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{
    ImportProblem, Money, NotImported, Place, StatementImport, StatementNotImported,
};

use super::{IMPORTERS, Reading, StatementRead};
use crate::archive::{self, Account, Document};
use crate::history::LAST_DAY;
use crate::ledger::Ledger;

/// What became of a statement read for import.
#[derive(Debug, Clone, PartialEq)]
pub enum Import {
    /// No importer reads its kind of statement yet: only filed.
    NoImporter,
    /// Read in full: this many transactions added.
    Imported(u64),
    /// Not read in full: nothing added.
    NotImported(ImportProblem),
}

/// The account a statement is to be imported to, if it is one: a statement
/// the app recognized, of a period ending after the cutover, filed under an
/// account. One filed by hand is only filed.
fn account_due<'a>(document: &Document, accounts: &'a [Account]) -> Option<&'a Account> {
    if !document.is_read_statement() {
        return None;
    }
    if document
        .period_end
        .as_deref()
        .is_none_or(|end| end <= LAST_DAY)
    {
        return None;
    }
    document.filed_under(accounts)?.1
}

/// Imports the statement `document`, just filed, if it is due: the caller
/// holds the filing lock. `None` if it is not due.
pub async fn import_filed(ledger: &Ledger, document: &Document) -> anyhow::Result<Option<Import>> {
    let accounts = archive::accounts(ledger).await?;
    match account_due(document, &accounts) {
        Some(account) => Ok(Some(import(ledger, document, account.id).await?)),
        None => Ok(None),
    }
}

/// Brings the imported transactions in line with the archive (see the
/// module's documentation), taking the filing lock.
pub async fn catch_up(ledger: &Ledger) -> anyhow::Result<()> {
    let _filing = ledger.filing().lock().await;
    catch_up_locked(ledger).await
}

/// What was read of a statement, as far as catching up needs it.
#[derive(sqlx::FromRow)]
struct ReadFor {
    document_id: i64,
    account_id: i64,
    importer: Option<String>,
    no_importer_among: Option<String>,
}

/// [`catch_up`], for a caller that holds the filing lock already: once it
/// has changed where statements are filed, before letting go of it. A
/// statement that cannot be read from the archive is left for the next
/// time, without stopping the others.
pub(crate) async fn catch_up_locked(ledger: &Ledger) -> anyhow::Result<()> {
    let accounts = archive::accounts(ledger).await?;
    let documents = archive::filed(ledger).await?;
    let mut due: HashMap<i64, (&Document, i64)> = documents
        .iter()
        .filter_map(|document| {
            account_due(document, &accounts).map(|account| (document.id, (document, account.id)))
        })
        .collect();
    let read: Vec<ReadFor> = sqlx::query_as(
        "SELECT document_id, account_id, importer, no_importer_among FROM statement_import",
    )
    .fetch_all(ledger.pool())
    .await?;
    for read in read {
        let Some(&(_, account)) = due.get(&read.document_id) else {
            forget(ledger, read.document_id).await?;
            continue;
        };
        // Read with no importer for it, but there are others now.
        if read.importer.is_none() && read.no_importer_among.as_deref() != Some(IMPORTERS.as_str())
        {
            forget(ledger, read.document_id).await?;
            continue;
        }
        // Under another account now: read again for it.
        if read.account_id != account {
            forget(ledger, read.document_id).await?;
            continue;
        }
        due.remove(&read.document_id);
    }
    let mut todo: Vec<_> = due.into_values().collect();
    todo.sort_by_key(|(document, _)| document.id);
    for (document, account) in todo {
        match import(ledger, document, account).await {
            Ok(import) => tracing::info!("Read {} from the archive: {import:?}", document.path),
            Err(error) => {
                tracing::error!(
                    "Reading {} from the archive failed: {error:#}",
                    document.path
                )
            }
        }
    }
    Ok(())
}

/// Takes a statement's transactions out of the ledger, and what was read of
/// it: it is under no account any more, or is to be read again. What the
/// owner set on them goes with them; US-28 will show what is gone.
async fn forget(ledger: &Ledger, document: i64) -> anyhow::Result<()> {
    let mut tx = ledger.pool().begin().await?;
    let txns: Vec<i64> = sqlx::query_scalar("SELECT txn_id FROM leg WHERE document_id = ?")
        .bind(document)
        .fetch_all(&mut *tx)
        .await?;
    let txns = serde_json::to_string(&txns)?;
    sqlx::query("DELETE FROM split WHERE txn_id IN (SELECT value FROM json_each(?))")
        .bind(&txns)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM leg WHERE document_id = ?")
        .bind(document)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM txn WHERE id IN (SELECT value FROM json_each(?)) \
           AND NOT EXISTS (SELECT 1 FROM leg WHERE leg.txn_id = txn.id) \
           AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id)",
    )
    .bind(&txns)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM statement_import WHERE document_id = ?")
        .bind(document)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Reads the statement `document` from the archive and adds its
/// transactions booked after the cutover to `account`, recording what was
/// read, all at once.
async fn import(ledger: &Ledger, document: &Document, account: i64) -> anyhow::Result<Import> {
    let path = ledger.archive_dir().join(&document.path);
    let reading = tokio::task::spawn_blocking(move || -> std::io::Result<Option<Reading>> {
        Ok(super::read(&std::fs::read(path)?))
    })
    .await??;
    let (importer, read, problem) = match reading {
        None => (None, None, None),
        Some(Reading { importer, result }) => match result {
            Ok(read) => (Some(importer), Some(read), None),
            Err(problem) => (Some(importer), None, Some(problem)),
        },
    };
    let (problem_code, problem_line) = match &problem {
        None => (None, None),
        Some(ImportProblem::Layout) => (Some("layout"), None),
        Some(ImportProblem::Line(line)) => (Some("line"), Some(line.as_str())),
    };
    let mut tx = ledger.pool().begin().await?;
    sqlx::query(
        "INSERT INTO statement_import (document_id, account_id, importer, no_importer_among, \
                                       number, currency, opening, closing, problem, \
                                       problem_line) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(document.id)
    .bind(account)
    .bind(importer)
    .bind(importer.is_none().then_some(IMPORTERS.as_str()))
    .bind(read.as_ref().and_then(|read| read.number))
    .bind(read.as_ref().map(|read| read.opening.currency.as_str()))
    .bind(read.as_ref().map(|read| read.opening.amount))
    .bind(read.as_ref().map(|read| read.closing.amount))
    .bind(problem_code)
    .bind(problem_line)
    .execute(&mut *tx)
    .await?;
    let import = match (importer, read, problem) {
        (_, Some(read), _) => Import::Imported(add(&mut tx, &read, document.id, account).await?),
        (_, _, Some(problem)) => Import::NotImported(problem),
        _ => Import::NoImporter,
    };
    tx.commit().await?;
    Ok(import)
}

/// Adds the transactions of `read` booked after the cutover to `account`:
/// earlier ones are in the history from KMyMoney. Gives how many.
async fn add(
    tx: &mut sqlx::SqliteConnection,
    read: &StatementRead,
    document: i64,
    account: i64,
) -> sqlx::Result<u64> {
    let mut added = 0;
    for transaction in read
        .transactions
        .iter()
        .filter(|transaction| transaction.booking_date.as_str() > LAST_DAY)
    {
        let txn = sqlx::query("INSERT INTO txn (date, payee_id) VALUES (?, NULL)")
            .bind(&transaction.booking_date)
            .execute(&mut *tx)
            .await?
            .last_insert_rowid();
        let facts = &transaction.facts;
        sqlx::query(
            "INSERT INTO leg (txn_id, account_id, amount, statement_text, document_id, \
                              date_of_use, value_date, other_party, kind, bank_category, \
                              iban, bic, reference, original_amount, original_currency, \
                              exchange_rate, card_fee, archive_reference) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(txn)
        .bind(account)
        .bind(transaction.amount)
        .bind(&transaction.statement_text)
        .bind(document)
        .bind(&facts.date_of_use)
        .bind(&facts.value_date)
        .bind(&facts.other_party)
        .bind(&facts.kind)
        .bind(&facts.bank_category)
        .bind(&facts.iban)
        .bind(&facts.bic)
        .bind(&facts.reference)
        .bind(facts.original.as_ref().map(|money| money.amount))
        .bind(facts.original.as_ref().map(|money| money.currency.as_str()))
        .bind(&facts.exchange_rate)
        .bind(facts.card_fee)
        .bind(&facts.archive_reference)
        .execute(&mut *tx)
        .await?;
        added += 1;
    }
    Ok(added)
}

/// What was read of a statement, as recorded.
#[derive(sqlx::FromRow)]
struct Recorded {
    document_id: i64,
    importer: Option<String>,
    number: Option<i64>,
    currency: Option<String>,
    opening: Option<i64>,
    closing: Option<i64>,
    problem: Option<String>,
    problem_line: Option<String>,
    transactions: i64,
}

impl Recorded {
    /// Why it was not imported, if it was not.
    fn problem(&self) -> Option<ImportProblem> {
        match self.problem.as_deref()? {
            "layout" => Some(ImportProblem::Layout),
            _ => Some(ImportProblem::Line(
                self.problem_line.clone().unwrap_or_default(),
            )),
        }
    }

    /// What it shows in the archive; `None` if no importer read it.
    fn import(&self) -> Option<StatementImport> {
        let importer = self.importer.clone()?;
        if let Some(problem) = self.problem() {
            return Some(StatementImport::NotImported { problem, importer });
        }
        let currency = self.currency.clone()?;
        let money = |amount: Option<i64>| {
            amount.map(|amount| Money {
                currency: currency.clone(),
                amount,
            })
        };
        Some(StatementImport::Imported {
            number: self.number,
            opening: money(self.opening)?,
            closing: money(self.closing)?,
            transactions: self.transactions as u64,
            importer,
        })
    }
}

/// What was read of each statement, with how many of its transactions are
/// in the ledger.
const RECORDED: &str = "SELECT statement_import.*, \
        (SELECT count(*) FROM leg WHERE leg.document_id = statement_import.document_id) \
            AS transactions \
     FROM statement_import";

/// What an importer made of the statement `document`, if one read it.
pub async fn import_of(ledger: &Ledger, document: i64) -> sqlx::Result<Option<StatementImport>> {
    let recorded: Option<Recorded> = sqlx::query_as(&format!("{RECORDED} WHERE document_id = ?"))
        .bind(document)
        .fetch_optional(ledger.pool())
        .await?;
    Ok(recorded.and_then(|recorded| recorded.import()))
}

/// How many statements are filed but not imported.
pub async fn not_imported_count(ledger: &Ledger) -> sqlx::Result<u64> {
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM statement_import WHERE problem IS NOT NULL")
            .fetch_one(ledger.pool())
            .await?;
    Ok(count as u64)
}

/// GET [`my_money_types::NOT_IMPORTED_PATH`].
pub async fn not_imported(State(ledger): State<Ledger>) -> Response {
    match read_not_imported(&ledger).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => {
            tracing::error!("Listing the statements not imported failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The statements filed but not imported, by their period's end, then as
/// uploaded.
async fn read_not_imported(ledger: &Ledger) -> anyhow::Result<NotImported> {
    let recorded: Vec<Recorded> = sqlx::query_as(&format!("{RECORDED} WHERE problem IS NOT NULL"))
        .fetch_all(ledger.pool())
        .await?;
    let accounts = archive::accounts(ledger).await?;
    let mut statements = Vec::new();
    for recorded in recorded {
        let Some(document) = archive::document(ledger, recorded.document_id).await? else {
            continue;
        };
        let (Place::Filed(filing), Some(problem)) = (document.place(&accounts), recorded.problem())
        else {
            continue;
        };
        statements.push((
            document.period_end.clone().unwrap_or_default(),
            StatementNotImported {
                id: document.id,
                filing,
                problem,
            },
        ));
    }
    statements.sort_by(|a, b| (&a.0, a.1.id).cmp(&(&b.0, b.1.id)));
    Ok(NotImported {
        statements: statements.into_iter().map(|(_, s)| s).collect(),
    })
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use crate::test_app::*;
    use my_money_types::{
        AccountNumber, ArchivedDocument, Facts, Filing, ImportProblem, Kind, Money,
        NOT_IMPORTED_PATH, NotImported, Outcome, Overview, Period, StatementImport,
        THINGS_TO_DO_PATH, ThingToDo, ThingsToDo, TransactionPage, account_number_path,
        document_path, filing_path, transactions_path,
    };

    fn dnb_current() -> Filing {
        Filing {
            bank: "DNB".into(),
            account: Some("DNB brukskonto".into()),
            kind: Kind::Statement(Period {
                start: Some("2025-01-01".into()),
                end: "2025-01-31".into(),
            }),
        }
    }

    async fn account_id(app: &App, name: &str) -> i64 {
        let overview: Overview = get_json(app, my_money_types::OVERVIEW_PATH).await;
        overview
            .accounts()
            .find(|account| account.name == name)
            .unwrap_or_else(|| panic!("no account {name}"))
            .id
    }

    /// The first page of the account's transactions, newest first.
    async fn transactions(app: &App, name: &str) -> TransactionPage {
        get_json(app, &transactions_path(account_id(app, name).await)).await
    }

    async fn things_to_do(app: &App) -> Vec<ThingToDo> {
        let things: ThingsToDo = get_json(app, THINGS_TO_DO_PATH).await;
        things.lines
    }

    #[tokio::test]
    async fn a_statement_is_imported_as_it_is_filed_and_its_line_says_how_many_transactions() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert_eq!(
            lines[0].outcome,
            Outcome::Imported {
                filing: dnb_current(),
                transactions: 18
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_accounts_transactions_have_the_statements_dates_amounts_texts_and_facts() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let page = transactions(&app, "DNB brukskonto").await;

        assert_eq!(page.rows.len(), 18);
        assert_eq!(page.account.balance, 33_952_25 - 12_345_67);
        let newest = &page.rows[0];
        assert_eq!(
            (newest.date.as_str(), newest.amount, newest.balance),
            ("2025-01-31", -472_91, 33_952_25 - 12_345_67)
        );
        assert_eq!(
            newest.statement_text.as_deref(),
            Some("Giro nr. 329\nIshavskraft AS\nAvtalegiro\n323006101296777")
        );
        let card = page.rows.iter().find(|row| row.amount == -245_58).unwrap();
        assert_eq!(card.date, "2025-01-23");
        assert_eq!(
            card.facts,
            Facts {
                date_of_use: Some("2025-01-22".into()),
                value_date: Some("2025-01-23".into()),
                original: Some(Money {
                    currency: "EUR".into(),
                    amount: 20_22
                }),
                exchange_rate: Some("12.1454".into()),
                archive_reference: Some("785113779".into()),
                ..Facts::default()
            }
        );
        let refund = page.rows.iter().find(|row| row.amount == 898_00).unwrap();
        assert_eq!(refund.facts.reference.as_deref(), Some("22553607"));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_statement_keeps_its_number_balances_and_the_importer_that_read_it() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let opened: ArchivedDocument = get_json(
            &app,
            &document_path(id_of(&app, &sample("dnb-current")).await),
        )
        .await;

        let nok = |amount| Money {
            currency: "NOK".into(),
            amount,
        };
        assert_eq!(
            opened.import,
            Some(StatementImport::Imported {
                number: Some(1),
                opening: nok(12_345_67),
                closing: nok(33_952_25),
                transactions: 18,
                importer: "dnb-2".into(),
            })
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_the_importer_cannot_read_in_full_is_filed_not_imported_and_listed() {
        let app = app(&history(accounts())).await;
        let misprinted = changed("dnb-current", "03.01.25", "O3.01.25");

        let lines = upload(&app, &[("januar.pdf", &misprinted)]).await;

        let problem = ImportProblem::Line("01.01.25 O3.01.25 Visa 43,00 03.01.25 785113770".into());
        assert_eq!(
            lines[0].outcome,
            Outcome::NotImported {
                filing: dnb_current(),
                problem: problem.clone(),
            }
        );
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        assert!(
            things_to_do(&app)
                .await
                .contains(&ThingToDo::NotImported { statements: 1 })
        );
        let listed: NotImported = get_json(&app, NOT_IMPORTED_PATH).await;
        assert_eq!(listed.statements.len(), 1);
        assert_eq!(
            (
                listed.statements[0].id,
                &listed.statements[0].filing,
                &listed.statements[0].problem
            ),
            (id_of(&app, &misprinted).await, &dnb_current(), &problem)
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn without_statements_not_imported_there_is_no_such_line() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert!(
            !things_to_do(&app)
                .await
                .iter()
                .any(|line| matches!(line, ThingToDo::NotImported { .. }))
        );
        let listed: NotImported = get_json(&app, NOT_IMPORTED_PATH).await;
        assert_eq!(listed.statements, vec![]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn statements_ending_before_2025_are_only_filed() {
        let app = app(&history(accounts())).await;
        let december = changed(
            "dnb-current",
            "Ny saldo per 31.01.2025",
            "Ny saldo per 31.12.2024",
        );
        let december = {
            // Its period then starts a month earlier too.
            let from = b"Saldo forrige utskrift 31.12.2024";
            let at = december
                .windows(from.len())
                .position(|w| w == from)
                .unwrap();
            let mut bytes = december;
            bytes[at..at + from.len()].copy_from_slice(b"Saldo forrige utskrift 30.11.2024");
            bytes
        };

        let lines = upload(
            &app,
            &[("desember.pdf", &december), ("dkb.pdf", &sample("dkb-new"))],
        )
        .await;

        assert!(matches!(lines[0].outcome, Outcome::Filed(_)), "{lines:?}");
        assert!(matches!(lines[1].outcome, Outcome::Filed(_)), "{lines:?}");
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        assert_eq!(transactions(&app, "DKB-Cash").await.rows, vec![]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn of_a_statement_starting_before_2025_only_the_transactions_from_2025_are_imported() {
        let app = app(&history(accounts())).await;
        // The period starts in December, its first transaction booked then.
        let mut straddling = changed(
            "dnb-current",
            "Saldo forrige utskrift 31.12.2024",
            "Saldo forrige utskrift 30.11.2024",
        );
        let from = b"01.01.25  03.01.25";
        let at = straddling
            .windows(from.len())
            .position(|w| w == from)
            .unwrap();
        straddling[at..at + from.len()].copy_from_slice(b"01.12.24  03.12.24");

        let lines = upload(&app, &[("januar.pdf", &straddling)]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 17,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "DNB brukskonto").await;
        assert!(
            page.rows
                .iter()
                .all(|row| row.date.as_str() >= "2025-01-01")
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_savings_account_statement_over_a_year_is_imported_as_it_is_filed() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("sparing.pdf", &sample("dnb-savings"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 4,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "DNB Sparekonto Pluss").await;
        let rows: Vec<(&str, i64)> = page
            .rows
            .iter()
            .map(|row| (row.date.as_str(), row.amount))
            .collect();
        assert_eq!(
            rows,
            [
                ("2025-12-31", 52_250_00),
                ("2025-09-11", -1_250_000_00),
                ("2025-09-11", 1_200_000_00),
                ("2025-04-01", 50_000_00),
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_fixed_term_deposits_first_statement_is_imported_as_it_is_filed() {
        let mut accounts = accounts();
        accounts.push(account(
            "DNB Fastrenteinnskudd",
            "DNB",
            Some("1234.60.55556"),
        ));
        let app = app(&history(accounts)).await;

        let lines = upload(&app, &[("fastrente.pdf", &sample("dnb-fastrente"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 2,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "DNB Fastrenteinnskudd").await;
        assert_eq!(page.account.balance, 76_538_63);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_savings_account_statement_filed_while_no_importer_read_it_is_read_from_the_archive()
    {
        let app = app(&history(accounts())).await;
        upload(&app, &[("sparing.pdf", &sample("dnb-savings"))]).await;
        // As it was filed before DNB's importer read savings accounts.
        let document = id_of(&app, &sample("dnb-savings")).await;
        let account = account_id(&app, "DNB Sparekonto Pluss").await;
        super::forget(&app.ledger, document).await.unwrap();
        sqlx::query(
            "INSERT INTO statement_import (document_id, account_id, no_importer_among) \
             VALUES (?, ?, 'dnb-1')",
        )
        .bind(document)
        .bind(account)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        super::catch_up(&app.ledger).await.unwrap();

        assert_eq!(
            transactions(&app, "DNB Sparekonto Pluss").await.rows.len(),
            4
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_n26_statement_is_imported_as_it_is_filed() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("n26.pdf", &sample("n26"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 8,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "N26 Konto").await;
        assert_eq!(page.account.balance, 1_114_01 - 1_000_00);
        assert_eq!(page.rows[0].date, "2025-01-31");
        // What its importer picks out comes back with each transaction.
        let card = page
            .rows
            .iter()
            .find(|row| row.date == "2025-01-04")
            .unwrap();
        assert_eq!(
            (
                card.facts.other_party.as_deref(),
                card.facts.kind.as_deref(),
                card.facts.bank_category.as_deref()
            ),
            (
                Some("REWE Markt GmbH"),
                Some("Mastercard"),
                Some("Lebensmittel")
            )
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_n26_statement_filed_while_no_importer_read_it_is_read_from_the_archive() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("n26.pdf", &sample("n26"))]).await;
        // As it was filed before N26's importer was there.
        let document = id_of(&app, &sample("n26")).await;
        let account = account_id(&app, "N26 Konto").await;
        super::forget(&app.ledger, document).await.unwrap();
        sqlx::query(
            "INSERT INTO statement_import (document_id, account_id, no_importer_among) \
             VALUES (?, ?, 'dnb-2')",
        )
        .bind(document)
        .bind(account)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        super::catch_up(&app.ledger).await.unwrap();

        assert_eq!(transactions(&app, "N26 Konto").await.rows.len(), 8);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn of_a_dkb_statement_from_2024_into_2025_only_the_transactions_from_2025_are_imported() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("dkb.pdf", &sample("dkb-turn"))]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 1,
                    ..
                }
            ),
            "{lines:?}"
        );
        let page = transactions(&app, "DKB-Cash").await;
        let rows: Vec<(&str, i64)> = page
            .rows
            .iter()
            .map(|row| (row.date.as_str(), row.amount))
            .collect();
        assert_eq!(rows, [("2025-01-02", -23_45)]);
        assert_eq!(
            (
                page.rows[0].facts.kind.as_deref(),
                page.rows[0].facts.date_of_use.as_deref()
            ),
            (Some("Kartenzahlung"), Some("2024-12-30"))
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_dkb_statement_filed_while_no_importer_read_it_is_read_from_the_archive() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("dkb.pdf", &sample("dkb-turn"))]).await;
        // As it was filed before DKB's importer was there.
        let document = id_of(&app, &sample("dkb-turn")).await;
        let account = account_id(&app, "DKB-Cash").await;
        super::forget(&app.ledger, document).await.unwrap();
        sqlx::query(
            "INSERT INTO statement_import (document_id, account_id, no_importer_among) \
             VALUES (?, ?, 'dnb-2 n26-1')",
        )
        .bind(document)
        .bind(account)
        .execute(app.ledger.pool())
        .await
        .unwrap();

        super::catch_up(&app.ledger).await.unwrap();

        assert_eq!(transactions(&app, "DKB-Cash").await.rows.len(), 1);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_filed_by_hand_is_only_filed() {
        let app = app(&history(accounts())).await;
        // Not recognized: its bank's BIC misprinted.
        let unrecognized = changed("dnb-current", "DNBANOKKXXX", "DNBANOKKXXY");
        upload(&app, &[("januar.pdf", &unrecognized)]).await;
        let how = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"statement": {"start": "2025-01-01", "end": "2025-01-31"}},
        });

        let response = request(
            &app,
            "POST",
            &filing_path(id_of(&app, &unrecognized).await),
            Some(&how),
        )
        .await;

        assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn statements_in_the_archive_are_read_from_it_once() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        // Converting again replaces all transactions, the imported ones
        // too, as before this importer was there.
        crate::conversion::put(&app.ledger, &history(accounts()))
            .await
            .unwrap();
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);

        super::catch_up(&app.ledger).await.unwrap();
        super::catch_up(&app.ledger).await.unwrap();

        assert_eq!(transactions(&app, "DNB brukskonto").await.rows.len(), 18);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_corrected_number_takes_the_imported_transactions_with_the_statement() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let set = |number: &str| {
            serde_json::to_value(AccountNumber {
                number: Some(number.into()),
                iban: None,
            })
            .unwrap()
        };

        // The statement's number moves from one account to another.
        let current = account_id(&app, "DNB brukskonto").await;
        let response = request(
            &app,
            "PUT",
            &account_number_path(current),
            Some(&set("1234.56.00000")),
        )
        .await;
        assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        let cash = account_id(&app, "Bargeld").await;
        request(
            &app,
            "PUT",
            &account_number_path(cash),
            Some(&set("1234.56.78903")),
        )
        .await;

        assert_eq!(transactions(&app, "Bargeld").await.rows.len(), 18);
        assert_eq!(transactions(&app, "DNB brukskonto").await.rows, vec![]);
        app.ledger.close().await.unwrap();
    }
}
