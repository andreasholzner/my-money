//! The documents to file (US-19): what the app could not file by itself,
//! kept whole and listed, to open as PDF and file by hand, or delete.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use my_money_types::{
    AccountChoice, AccountNumber, DocumentToFile, DocumentType, FileAs, FilingProblem, Kind,
    Period, ToFile,
};

use crate::archive;
use crate::ledger::{Changing, Ledger};
use crate::recognition;

/// GET [`my_money_types::TO_FILE_PATH`].
pub async fn list(State(ledger): State<Ledger>) -> Response {
    match read_list(&ledger).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => {
            tracing::error!("Reading the documents to file failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// GET [`my_money_types::DOCUMENT_PDF_ROUTE`]: the document's PDF, to show
/// in the browser (US-19, US-20).
pub async fn pdf(State(ledger): State<Ledger>, Path(id): Path<i64>) -> Response {
    let opened = async {
        let Some(archive::Placed { document, .. }) = archive::placed(&ledger, id).await? else {
            return anyhow::Ok(None);
        };
        let file = tokio::fs::File::open(ledger.archive_dir().join(&document.path)).await?;
        let mut response = crate::backup::stream(file, "application/pdf").await?;
        // Shown in the browser; saved, or opened by the phone's own viewer,
        // under its name in the archive rather than the address's last part.
        let name = document.path.rsplit('/').next().unwrap_or_default();
        let name: String = name
            .chars()
            .filter(|c| c.is_ascii_graphic() && *c != '"' && *c != '\\')
            .collect();
        response.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&format!("inline; filename=\"{name}\""))?,
        );
        Ok(Some(response))
    };
    match opened.await {
        Ok(Some(response)) => response,
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Opening the document {id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// DELETE [`my_money_types::DOCUMENT_ROUTE`]: removes a document of the
/// list to file, one uploaded by mistake, file and all; `409` for one that
/// is filed.
pub async fn delete(State(ledger): State<Ledger>, Path(id): Path<i64>) -> Response {
    let deleted = ledger.change(async |ledger| {
        let Some(placed) = archive::placed(ledger, id).await? else {
            return anyhow::Ok(StatusCode::NOT_FOUND);
        };
        if !placed.is_to_file() {
            return Ok(StatusCode::CONFLICT);
        }
        let document = placed.document;
        archive::remove_file(ledger, &document.path, || async {
            sqlx::query("DELETE FROM document WHERE id = ?")
                .bind(id)
                .execute(ledger.pool())
                .await?;
            Ok(())
        })
        .await?;
        Ok(StatusCode::NO_CONTENT)
    });
    match deleted.await {
        Ok(status) => status.into_response(),
        Err(error) => {
            tracing::error!("Deleting the document {id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// DELETE [`my_money_types::FILING_ROUTE`]: sends a filed document back to
/// the list to file (US-22), its file and all, remembering how it was filed;
/// `409` for a statement the app recognized, whose filing is read from it,
/// and for one in the list already.
pub async fn unfile(State(ledger): State<Ledger>, Path(id): Path<i64>) -> Response {
    let sent_back = ledger.change(async |ledger| {
        let Some(placed) = archive::placed(ledger, id).await? else {
            return anyhow::Ok(StatusCode::NOT_FOUND);
        };
        let archive::Where::Filed {
            filing: was,
            account,
        } = placed.place
        else {
            return Ok(StatusCode::CONFLICT);
        };
        let document = placed.document;
        if document.is_read_statement() {
            return Ok(StatusCode::CONFLICT);
        }
        let path = archive::free_path(
            ledger,
            &archive::to_file_path(&document.sha256),
            Some(&document.path),
        )
        .await?;
        archive::move_file(ledger, &document.path, &path, || async {
            sqlx::query(
                "UPDATE document SET filing = NULL, bank = ?, account_id = ?, account_name = ?, \
                                     number = NULL, iban = NULL, path = ? \
                 WHERE id = ?",
            )
            .bind(&was.bank)
            .bind(account)
            .bind(&was.account)
            .bind(&path)
            .bind(id)
            .execute(ledger.pool())
            .await?;
            Ok(())
        })
        .await?;
        Ok(StatusCode::NO_CONTENT)
    });
    match sent_back.await {
        Ok(status) => status.into_response(),
        Err(error) => {
            tracing::error!("Sending the document {id} back to the list failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Why a document was not filed.
enum NotFiled {
    NoSuchDocument,
    /// It is filed already: not in the list.
    Filed,
    Problem(FilingProblem),
}

impl From<FilingProblem> for NotFiled {
    fn from(problem: FilingProblem) -> NotFiled {
        NotFiled::Problem(problem)
    }
}

/// POST [`my_money_types::FILING_ROUTE`]: files a document of the list as
/// the owner says.
pub async fn file(
    State(ledger): State<Ledger>,
    Path(id): Path<i64>,
    Json(how): Json<FileAs>,
) -> Response {
    match file_as(&ledger, id, how).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(NotFiled::NoSuchDocument)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(NotFiled::Filed)) => StatusCode::CONFLICT.into_response(),
        Ok(Err(NotFiled::Problem(problem))) => {
            (StatusCode::UNPROCESSABLE_ENTITY, Json(problem)).into_response()
        }
        Err(error) => {
            tracing::error!("Filing the document {id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Files the document `id` as the owner says. A statement filed under an
/// account that takes its number is then imported like any (US-23), as the
/// change ends.
async fn file_as(ledger: &Ledger, id: i64, how: FileAs) -> anyhow::Result<Result<(), NotFiled>> {
    ledger
        .change(async |ledger| file_as_in(ledger, id, how).await)
        .await
}

async fn file_as_in(
    ledger: &Changing<'_>,
    id: i64,
    how: FileAs,
) -> anyhow::Result<Result<(), NotFiled>> {
    let Some(placed) = archive::placed(ledger, id).await? else {
        return Ok(Err(NotFiled::NoSuchDocument));
    };
    let accounts = crate::account_number::accounts(ledger).await?;
    // A filed document is refiled by hand (US-22), but never a statement
    // the app recognized: its filing is read from it.
    let filed = !placed.is_to_file();
    let document = placed.document;
    if filed && document.is_read_statement() {
        return Ok(Err(NotFiled::Filed));
    }
    match how {
        FileAs::ByHand {
            bank,
            account,
            kind,
        } if !document.is_read_statement() => {
            by_hand(
                ledger,
                &document,
                &accounts,
                &bank,
                account.as_deref(),
                kind,
            )
            .await
        }
        FileAs::UnderAccount { account } if !filed && document.is_read_statement() => {
            under_account(ledger, &document, &accounts, &account).await
        }
        FileAs::NewAccount { name } if !filed && document.is_read_statement() => {
            new_account(ledger, &document, &accounts, name.trim()).await
        }
        _ => Ok(Err(FilingProblem::Invalid.into())),
    }
}

/// Files a statement whose number belongs to no account under a new account
/// named `name`, with the statement's bank, currency, number and IBAN, which
/// starts at the opening balance of its first statement, on the day before
/// that one's period: its statements are then filed, and imported, like any
/// account's.
async fn new_account(
    ledger: &Ledger,
    document: &archive::Document,
    accounts: &[crate::account_number::Account],
    name: &str,
) -> anyhow::Result<Result<(), NotFiled>> {
    if name.is_empty() {
        return Ok(Err(FilingProblem::Invalid.into()));
    }
    if accounts.iter().any(|account| account.name == name) {
        return Ok(Err(FilingProblem::NameTaken.into()));
    }
    // Its first statement: an account's statements wait in the list
    // together, and the account starts where the earliest of them does.
    let first: archive::Document = sqlx::query_as(
        "SELECT * FROM document WHERE filing = 'read' AND iban = ? \
         ORDER BY period_start IS NOT NULL, period_start, period_end LIMIT 1",
    )
    .bind(&document.iban)
    .fetch_one(ledger.pool())
    .await?;
    // Read again: the ledger keeps only how a statement is filed.
    let pdf = tokio::fs::read(ledger.archive_dir().join(&first.path)).await?;
    let read = tokio::task::spawn_blocking(move || recognition::recognize_statement(&pdf)).await?;
    let Some(opening) = read.and_then(|statement| statement.opening) else {
        return Ok(Err(FilingProblem::NoOpeningBalance.into()));
    };
    let mut tx = ledger.pool().begin().await?;
    let account: i64 = sqlx::query_scalar(
        "INSERT INTO account (name, currency, bank, closed, depot, loan, number, iban) \
         VALUES (?, ?, ?, 0, 0, 0, ?, ?) RETURNING id",
    )
    .bind(name)
    .bind(&opening.currency)
    .bind(&document.bank)
    .bind(&document.number)
    .bind(&document.iban)
    .fetch_one(&mut *tx)
    .await?;
    // An account's first statement starts from nothing, and has no start.
    if let Some(start) = &first.period_start
        && opening.amount != 0
    {
        let format = time::macros::format_description!("[year]-[month]-[day]");
        let day_before = time::Date::parse(start, &format)?
            .previous_day()
            .ok_or_else(|| anyhow::anyhow!("{start} has no day before"))?
            .format(&format)?;
        let txn: i64 = sqlx::query_scalar("INSERT INTO txn (date) VALUES (?) RETURNING id")
            .bind(day_before)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO leg (txn_id, account_id, amount) VALUES (?, ?, ?)")
            .bind(txn)
            .bind(account)
            .bind(opening.amount)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Ok(()))
}

/// Files a statement whose number belongs to no account under the account
/// named `name`, which has none and takes the statement's: its statements,
/// this one and those to come, are filed under it by themselves.
async fn under_account(
    ledger: &Changing<'_>,
    document: &archive::Document,
    accounts: &[crate::account_number::Account],
    name: &str,
) -> anyhow::Result<Result<(), NotFiled>> {
    let Some(account) = accounts
        .iter()
        .find(|account| account.name == name && !account.depot && !account.numbered())
    else {
        return Ok(Err(FilingProblem::Invalid.into()));
    };
    // Given as the account page gives it: a number another account has is
    // refused there as here.
    let number = AccountNumber {
        number: document.number.clone(),
        iban: document.iban.clone(),
    };
    Ok(crate::account_number::give(ledger, account.id, number)
        .await?
        .map_err(|_| FilingProblem::Invalid.into()))
}

/// Files a document the app did not recognize, or a bank document it did
/// whose number no account has (US-21), as the owner says: under `bank`, the
/// account named `account` or none, as `kind`; or refiles one filed by hand
/// or a recognized bank document (US-22), which is filed by hand from then
/// on. Only filed: a statement filed by hand is never imported. Its file
/// moves to its new place, or stays where it is if that is its place still.
async fn by_hand(
    ledger: &Ledger,
    document: &archive::Document,
    accounts: &[crate::account_number::Account],
    bank: &str,
    account: Option<&str>,
    kind: Kind,
) -> anyhow::Result<Result<(), NotFiled>> {
    let bank = bank.trim();
    let account = match account {
        None => None,
        Some(name) => match accounts.iter().find(|a| a.name == name) {
            Some(account) => Some(account),
            None => return Ok(Err(FilingProblem::Invalid.into())),
        },
    };
    let dates_fit = match &kind {
        Kind::Statement(Period { start, end }) => {
            is_date(end)
                && start
                    .as_deref()
                    .is_none_or(|s| is_date(s) && s <= end.as_str())
        }
        Kind::BankDocument { date, .. } => is_date(date),
    };
    if bank.is_empty() || !dates_fit {
        return Ok(Err(FilingProblem::Invalid.into()));
    }
    let path = archive::free_path(
        ledger,
        &archive::by_hand_path(bank, account, &kind),
        Some(&document.path),
    )
    .await?;
    let (kind_name, start, end, date, document_type) = match &kind {
        Kind::Statement(period) => (
            "statement",
            period.start.as_deref(),
            Some(period.end.as_str()),
            None,
            None,
        ),
        Kind::BankDocument {
            date,
            document_type,
        } => (
            "bank_document",
            None,
            None,
            Some(date.as_str()),
            document_type.map(DocumentType::code),
        ),
    };
    // What the app read of it is no longer what it is filed by.
    archive::move_file(ledger, &document.path, &path, || async {
        sqlx::query(
            "UPDATE document SET filing = 'by_hand', kind = ?, bank = ?, account_id = ?, \
                                 account_name = ?, \
                                 period_start = ?, period_end = ?, date = ?, document_type = ?, \
                                 number = NULL, iban = NULL, path = ? \
             WHERE id = ?",
        )
        .bind(kind_name)
        .bind(bank)
        .bind(account.map(|a| a.id))
        .bind(account.map(|a| a.name.as_str()))
        .bind(start)
        .bind(end)
        .bind(date)
        .bind(document_type)
        .bind(&path)
        .bind(document.id)
        .execute(ledger.pool())
        .await?;
        Ok(())
    })
    .await?;
    Ok(Ok(()))
}

/// Whether `text` is a real date, `YYYY-MM-DD`.
fn is_date(text: &str) -> bool {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    time::Date::parse(text, &format).is_ok()
}

/// The documents waiting, oldest upload first, with the banks of the
/// ledger's accounts and documents, those sent back to the list too (US-22), and every account but the
/// depots, by name.
async fn read_list(ledger: &Ledger) -> anyhow::Result<ToFile> {
    let documents = archive::to_file(ledger)
        .await?
        .into_iter()
        .filter_map(|placed| match placed.place {
            archive::Where::ToFile { read, was } => Some(DocumentToFile {
                id: placed.document.id,
                file: placed.document.uploaded_name,
                uploaded_at: placed.document.uploaded_at,
                read,
                was,
            }),
            archive::Where::Filed { .. } => None,
        })
        .collect();
    let mut banks: Vec<String> = sqlx::query_scalar(
        "SELECT bank FROM account WHERE bank IS NOT NULL \
         UNION SELECT bank FROM document WHERE bank IS NOT NULL",
    )
    .fetch_all(ledger.pool())
    .await?;
    banks.sort_by_key(|bank| bank.to_lowercase());
    banks.dedup();
    let mut accounts: Vec<AccountChoice> = crate::account_number::accounts(ledger)
        .await?
        .into_iter()
        .filter(|account| !account.depot)
        .map(|account| AccountChoice {
            numbered: account.numbered(),
            name: account.name,
            bank: account.bank,
        })
        .collect();
    accounts.sort_by_key(|account| account.name.to_lowercase());
    Ok(ToFile {
        documents,
        banks,
        accounts,
    })
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use crate::test_app::*;
    use axum::http::{StatusCode, header};
    use my_money_types::{
        AccountChoice, DocumentType, Filing, FilingProblem, Kind, Outcome, Period, Place,
        ReadDocument, TO_FILE_PATH, ToFile,
    };

    /// The accounts without DKB's number, so its statements wait to be
    /// filed.
    fn without_dkb() -> Vec<crate::history::Account> {
        let mut accounts = accounts();
        accounts[3].number = None;
        accounts[3].iban = None;
        accounts
    }

    fn dkb_read() -> ReadDocument {
        ReadDocument {
            bank: "DKB".into(),
            number: "1012345678".into(),
            kind: Kind::Statement(Period {
                start: Some("2023-07-05".into()),
                end: "2023-10-04".into(),
            }),
        }
    }

    async fn to_file(app: &App) -> ToFile {
        get_json(app, TO_FILE_PATH).await
    }

    #[tokio::test]
    async fn the_list_has_what_waits_to_be_filed_and_the_banks_and_accounts_to_file_under() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("januar.pdf", &sample("dnb-current")),
                ("dkb.pdf", &sample("dkb-new")),
            ],
        )
        .await;

        let list = to_file(&app).await;

        let documents: Vec<_> = list
            .documents
            .iter()
            .map(|d| (d.file.as_str(), d.read.clone(), d.was.clone()))
            .collect();
        assert_eq!(
            documents,
            vec![
                ("brev.pdf", None, None),
                ("dkb.pdf", Some(dkb_read()), None)
            ]
        );
        assert_eq!(list.banks, vec!["DKB", "DNB", "N26"]);
        assert_eq!(
            list.accounts.first(),
            Some(&AccountChoice {
                name: "Bargeld".into(),
                bank: Some("DNB".into()),
                numbered: false,
            })
        );
        assert_eq!(list.accounts.len(), 5);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_in_the_list_is_already_there_when_uploaded_again() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("dkb.pdf", &sample("dkb-new")),
            ],
        )
        .await;
        let again = changed("dkb-new", "Musterstadt", "Musterstedt");

        let lines = upload(
            &app,
            &[("kopi.pdf", &bank_document()), ("igjen.pdf", &again)],
        )
        .await;

        assert_eq!(
            lines.iter().map(|l| l.outcome.clone()).collect::<Vec<_>>(),
            vec![
                Outcome::AlreadyThere {
                    place: Place::ToFile(None),
                    file: "brev.pdf".into()
                },
                Outcome::AlreadyThere {
                    place: Place::ToFile(Some(dkb_read())),
                    file: "dkb.pdf".into()
                },
            ]
        );
        assert_eq!(to_file(&app).await.documents.len(), 2);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_opens_as_its_pdf() {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let id = to_file(&app).await.documents[0].id;

        let response = request(&app, "GET", &my_money_types::document_pdf_path(id), None).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/pdf");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(body.to_vec(), bank_document());
        let none = request(
            &app,
            "GET",
            &my_money_types::document_pdf_path(id + 1),
            None,
        )
        .await;
        assert_eq!(none.status(), StatusCode::NOT_FOUND);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_in_the_list_can_be_deleted_but_not_one_filed() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("januar.pdf", &sample("dnb-current")),
            ],
        )
        .await;
        let document_id = id_of(&app, &bank_document()).await;
        let filed_id = id_of(&app, &sample("dnb-current")).await;

        let deleted = request(
            &app,
            "DELETE",
            &my_money_types::document_path(document_id),
            None,
        )
        .await;
        let refused = request(
            &app,
            "DELETE",
            &my_money_types::document_path(filed_id),
            None,
        )
        .await;

        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(
            archive(&app).await,
            vec!["DNB/NO1212345678903/2025-01-01_2025-01-31.pdf"]
        );
        // Gone for good: uploaded again, it is new to the app.
        let lines = upload(&app, &[("brev.pdf", &bank_document())]).await;
        assert_eq!(lines[0].outcome, Outcome::ToFile(None));
        app.ledger.close().await.unwrap();
    }

    async fn file(app: &App, id: i64, how: serde_json::Value) -> (StatusCode, String) {
        let response = request(app, "POST", &my_money_types::filing_path(id), Some(&how)).await;
        (response.status(), text(response).await)
    }

    #[tokio::test]
    async fn a_document_filed_by_hand_goes_to_its_place_in_the_archive_and_leaves_the_list() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("brev 2.pdf", &another_bank_document(2)),
                ("utskrift.pdf", &another_bank_document(3)),
            ],
        )
        .await;
        let ids: Vec<i64> = to_file(&app).await.documents.iter().map(|d| d.id).collect();

        let as_bank_document = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        assert_eq!(
            file(&app, ids[0], as_bank_document.clone()).await.0,
            StatusCode::NO_CONTENT
        );
        // Another of the same day: a name of its own.
        assert_eq!(
            file(&app, ids[1], as_bank_document).await.0,
            StatusCode::NO_CONTENT
        );
        // A new bank's statement, under no account.
        let statement = serde_json::json!({
            "how": "by_hand",
            "bank": "1822direkt",
            "account": null,
            "kind": {"statement": {"start": "2010-01-01", "end": "2010-03-31"}},
        });
        assert_eq!(
            file(&app, ids[2], statement).await.0,
            StatusCode::NO_CONTENT
        );

        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(
            archive(&app).await,
            vec![
                "1822direkt/2010-01-01_2010-03-31.pdf",
                "DNB/12345678903/2025-02-20-2.pdf",
                "DNB/12345678903/2025-02-20.pdf",
            ]
        );
        // The new bank is one of the ledger's now.
        assert!(
            to_file(&app)
                .await
                .banks
                .contains(&"1822direkt".to_string())
        );
        // Uploaded again, the bank document is where it was filed.
        let lines = upload(&app, &[("brev.pdf", &bank_document())]).await;
        assert_eq!(
            lines[0].outcome,
            Outcome::AlreadyThere {
                place: Place::Filed(Filing {
                    bank: "DNB".into(),
                    account: Some("DNB brukskonto".into()),
                    kind: Kind::bank_document("2025-02-20", None),
                }),
                file: "brev.pdf".into(),
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_recognized_bank_document_of_an_account_the_ledger_lacks_is_filed_by_hand_with_its_type()
     {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("fastrente.pdf", &document_sample("dnb-letter"))]).await;
        let list = to_file(&app).await;
        let id = list.documents[0].id;
        assert_eq!(
            list.documents[0].read,
            Some(ReadDocument {
                bank: "DNB".into(),
                number: "1234.70.22223".into(),
                kind: Kind::bank_document("2024-07-10", Some(DocumentType::Letter)),
            })
        );

        // Not a statement: no account takes its number.
        let under_account = serde_json::json!({"how": "under_account", "account": "Bargeld"});
        assert_eq!(
            file(&app, id, under_account).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": null,
            "kind": {"bank_document": {"date": "2024-07-10", "document_type": "letter"}},
        });
        assert_eq!(file(&app, id, by_hand).await.0, StatusCode::NO_CONTENT);

        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(archive(&app).await, vec!["DNB/2024-07-10_letter.pdf"]);
        let lines = upload(&app, &[("fastrente.pdf", &document_sample("dnb-letter"))]).await;
        assert_eq!(
            lines[0].outcome,
            Outcome::AlreadyThere {
                place: Place::Filed(Filing {
                    bank: "DNB".into(),
                    account: None,
                    kind: Kind::bank_document("2024-07-10", Some(DocumentType::Letter)),
                }),
                file: "fastrente.pdf".into(),
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_filing_that_does_not_fit_the_document_is_refused_and_changes_nothing() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("dkb.pdf", &sample("dkb-new")),
                ("januar.pdf", &sample("dnb-current")),
            ],
        )
        .await;
        let document_id = id_of(&app, &bank_document()).await;
        let dkb_id = id_of(&app, &sample("dkb-new")).await;
        let filed_id = id_of(&app, &sample("dnb-current")).await;
        let by_hand = |bank: &str, account: Option<&str>, kind: serde_json::Value| serde_json::json!({"how": "by_hand", "bank": bank, "account": account, "kind": kind});
        let day = serde_json::json!({"bank_document": {"date": "2025-02-20"}});
        let invalid = (
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::to_string(&FilingProblem::Invalid).unwrap(),
        );

        for how in [
            by_hand(" ", None, day.clone()),
            by_hand("DNB", Some("Kein Konto"), day.clone()),
            by_hand(
                "DNB",
                None,
                serde_json::json!({"bank_document": {"date": "2025-02-30"}}),
            ),
            by_hand(
                "DNB",
                None,
                serde_json::json!({"statement": {"start": "2025-03-01", "end": "2025-02-01"}}),
            ),
        ] {
            assert_eq!(file(&app, document_id, how).await, invalid);
        }
        // What the app read of a statement is not filed by hand.
        assert_eq!(
            file(&app, dkb_id, by_hand("DKB", None, day.clone())).await,
            invalid
        );
        assert_eq!(
            file(&app, filed_id, by_hand("DNB", None, day)).await.0,
            StatusCode::CONFLICT
        );
        assert_eq!(to_file(&app).await.documents.len(), 2);
        app.ledger.close().await.unwrap();
    }

    /// The account named `name`, as its page shows it.
    async fn account(app: &App, name: &str) -> my_money_types::AccountSummary {
        let overview: my_money_types::Overview = get_json(app, my_money_types::OVERVIEW_PATH).await;
        let id = overview
            .accounts()
            .find(|account| account.name == name)
            .unwrap_or_else(|| panic!("no account {name}"))
            .id;
        let page: my_money_types::TransactionPage =
            get_json(app, &my_money_types::transactions_path(id)).await;
        page.account
    }

    #[tokio::test]
    async fn an_existing_account_takes_the_statements_number_and_its_statements_follow() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("dkb.pdf", &sample("dkb-new")),
                ("dkb gammel.pdf", &sample("dkb-old")),
            ],
        )
        .await;
        let id = id_of(&app, &sample("dkb-new")).await;
        let under = |name: &str| serde_json::json!({"how": "under_account", "account": name});

        // Not one that has a number already, nor one the ledger lacks.
        let invalid = (
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::to_string(&FilingProblem::Invalid).unwrap(),
        );
        assert_eq!(file(&app, id, under("DNB brukskonto")).await, invalid);
        assert_eq!(file(&app, id, under("Kein Konto")).await, invalid);
        assert_eq!(
            file(&app, id, under("DKB-Cash")).await.0,
            StatusCode::NO_CONTENT
        );

        // Both statements of the account are filed under it now.
        assert!(to_file(&app).await.documents.is_empty());
        let dkb = account(&app, "DKB-Cash").await;
        assert_eq!(dkb.number.as_deref(), Some("1012345678"));
        assert_eq!(dkb.iban.as_deref(), Some("DE22120300001012345678"));
        // Its next statement matches by itself.
        let next = changed("dkb-new", "04.10.2023 um", "04.11.2023 um");
        let lines = upload(&app, &[("neu.pdf", &next)]).await;
        assert!(
            matches!(&lines[0].outcome, Outcome::Filed(f) if f.account.as_deref() == Some("DKB-Cash")),
            "{lines:?}"
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_account_taking_a_statements_number_takes_what_was_filed_by_hand_under_it_into_its_folder()
     {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let letter = id_of(&app, &bank_document()).await;
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "DKB",
            "account": "DKB-Cash",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        assert_eq!(file(&app, letter, by_hand).await.0, StatusCode::NO_CONTENT);
        // An account without a number has no folder: it lies in its bank's.
        assert_eq!(archive(&app).await, vec!["DKB/2025-02-20.pdf"]);
        upload(&app, &[("dkb.pdf", &sample("dkb-new"))]).await;
        let statement = id_of(&app, &sample("dkb-new")).await;

        let under = serde_json::json!({"how": "under_account", "account": "DKB-Cash"});
        assert_eq!(file(&app, statement, under).await.0, StatusCode::NO_CONTENT);

        assert_eq!(
            archive(&app).await,
            vec![
                "DKB/DE22120300001012345678/2023-07-05_2023-10-04.pdf",
                "DKB/DE22120300001012345678/2025-02-20.pdf",
            ]
        );
        // Put where it belongs, it stays there.
        let before = archive(&app).await;
        app.ledger.change(async |_| Ok(())).await.unwrap();
        assert_eq!(archive(&app).await, before);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_renamed_account_keeps_what_was_filed_by_hand_under_it_where_it_is() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let letter = id_of(&app, &bank_document()).await;
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        assert_eq!(file(&app, letter, by_hand).await.0, StatusCode::NO_CONTENT);

        // Accounts are renamed by no screen yet.
        sqlx::query("UPDATE account SET name = 'Brukskonto' WHERE name = 'DNB brukskonto'")
            .execute(app.ledger.pool())
            .await
            .unwrap();
        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(archive(&app).await, vec!["DNB/12345678903/2025-02-20.pdf"]);
        let filed: my_money_types::Archive = get_json(&app, my_money_types::ARCHIVE_PATH).await;
        let json = serde_json::to_string(&filed).unwrap();
        assert!(json.contains("\"Brukskonto\""), "{json}");
        assert!(!json.contains("DNB brukskonto"), "{json}");
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_new_account_made_from_a_statement_starts_at_the_opening_balance_of_its_first() {
        let app = app(&history(without_dkb())).await;
        // DKB's statement of 2023 in the old layout, with another opening
        // balance than the later one's.
        let first = changed("dkb-old", " 1.000,00 H", " 1.234,56 H");
        upload(
            &app,
            &[("dkb.pdf", &sample("dkb-new")), ("dkb gammel.pdf", &first)],
        )
        .await;
        // The later statement chosen: the account still starts at the first's.
        let id = id_of(&app, &sample("dkb-new")).await;
        let new = |name: &str| serde_json::json!({"how": "new_account", "name": name});

        assert_eq!(
            file(&app, id, new("DKB-Cash")).await,
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                serde_json::to_string(&FilingProblem::NameTaken).unwrap()
            )
        );
        assert_eq!(
            file(&app, id, new("  ")).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            file(&app, id, new(" DKB Girokonto ")).await.0,
            StatusCode::NO_CONTENT
        );

        assert!(to_file(&app).await.documents.is_empty());
        let made = account(&app, "DKB Girokonto").await;
        assert_eq!(
            (
                made.currency.as_str(),
                made.number.as_deref(),
                made.iban.as_deref(),
                made.balance
            ),
            (
                "EUR",
                Some("1012345678"),
                Some("DE22120300001012345678"),
                1_234_56
            )
        );
        let overview: my_money_types::Overview =
            get_json(&app, my_money_types::OVERVIEW_PATH).await;
        let group = overview
            .groups
            .iter()
            .find(|g| g.accounts.iter().any(|a| a.name == "DKB Girokonto"))
            .unwrap();
        assert_eq!(group.kind, my_money_types::GroupKind::Bank("DKB".into()));
        // The opening balance is on the day before the first statement's
        // period.
        let page: my_money_types::TransactionPage =
            get_json(&app, &my_money_types::transactions_path(made.id)).await;
        let rows: Vec<_> = page
            .rows
            .iter()
            .map(|r| (r.date.as_str(), r.amount))
            .collect();
        assert_eq!(rows, vec![("2022-12-30", 1_234_56)]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_new_account_from_its_first_statement_starts_at_nothing() {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("ny.pdf", &sample("dnb-first"))]).await;
        let id = id_of(&app, &sample("dnb-first")).await;

        let (status, _) = file(
            &app,
            id,
            serde_json::json!({"how": "new_account", "name": "Fastrente"}),
        )
        .await;

        assert_eq!(status, StatusCode::NO_CONTENT);
        let made = account(&app, "Fastrente").await;
        assert_eq!((made.currency.as_str(), made.balance), ("NOK", 0));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn converting_again_puts_what_was_filed_by_hand_under_an_account_gone_back_in_the_list() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("brev 2.pdf", &another_bank_document(2)),
            ],
        )
        .await;
        let ids: Vec<i64> = to_file(&app).await.documents.iter().map(|d| d.id).collect();
        let under = |account: Option<&str>| {
            serde_json::json!({
                "how": "by_hand",
                "bank": "DNB",
                "account": account,
                "kind": {"bank_document": {"date": "2025-02-20"}},
            })
        };
        file(&app, ids[0], under(Some("Bargeld"))).await;
        file(&app, ids[1], under(None)).await;

        // Converted again without the cash account.
        let mut without_cash = without_dkb();
        without_cash.remove(4);
        crate::conversion::put(&app.ledger, &history(without_cash))
            .await
            .unwrap();

        let list = to_file(&app).await;
        let documents: Vec<_> = list
            .documents
            .iter()
            .map(|d| (d.file.as_str(), d.was.clone()))
            .collect();
        assert_eq!(
            documents,
            vec![(
                "brev.pdf",
                Some(Filing {
                    bank: "DNB".into(),
                    account: Some("Bargeld".into()),
                    kind: Kind::bank_document("2025-02-20", None),
                })
            )]
        );
        // Filed again, it moves to its new place.
        assert_eq!(
            file(&app, ids[0], under(None)).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            archive(&app).await,
            vec!["DNB/2025-02-20-2.pdf", "DNB/2025-02-20.pdf"]
        );
        app.ledger.close().await.unwrap();
    }

    async fn things_to_do(app: &App) -> Vec<my_money_types::ThingToDo> {
        let things: my_money_types::ThingsToDo =
            get_json(app, my_money_types::THINGS_TO_DO_PATH).await;
        things.lines
    }

    #[tokio::test]
    async fn the_things_to_do_have_a_line_with_the_number_of_documents_to_file() {
        let app = app(&history(without_dkb())).await;
        let to_file_line = |lines: Vec<my_money_types::ThingToDo>| {
            lines
                .into_iter()
                .find(|line| line.kind() == my_money_types::TaskKind::ToFile)
        };
        assert_eq!(to_file_line(things_to_do(&app).await), None);

        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("dkb.pdf", &sample("dkb-new")),
                ("januar.pdf", &sample("dnb-current")),
            ],
        )
        .await;

        assert_eq!(
            to_file_line(things_to_do(&app).await),
            Some(my_money_types::ThingToDo::ToFile { documents: 2 })
        );
        app.ledger.close().await.unwrap();
    }

    /// The bytes the backup pulls of the archive's file at `path`.
    async fn backed_up(app: &App, path: &str) -> Vec<u8> {
        let response = request(app, "GET", &format!("/api/backup/documents/{path}"), None).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    #[tokio::test]
    async fn a_document_filed_by_hand_is_refiled_and_moves_to_its_new_place_unchanged() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let id = id_of(&app, &bank_document()).await;
        let letter = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        assert_eq!(
            file(&app, id, letter.clone()).await.0,
            StatusCode::NO_CONTENT
        );
        // Filed again as it is: it stays where it is.
        assert_eq!(file(&app, id, letter).await.0, StatusCode::NO_CONTENT);
        assert_eq!(archive(&app).await, vec!["DNB/12345678903/2025-02-20.pdf"]);

        let statement = serde_json::json!({
            "how": "by_hand",
            "bank": "N26",
            "account": "N26 Konto",
            "kind": {"statement": {"start": "2025-03-01", "end": "2025-03-31"}},
        });
        assert_eq!(file(&app, id, statement).await.0, StatusCode::NO_CONTENT);

        let opened: my_money_types::ArchivedDocument =
            get_json(&app, &my_money_types::document_path(id)).await;
        assert_eq!(
            opened.filing,
            Filing {
                bank: "N26".into(),
                account: Some("N26 Konto".into()),
                kind: Kind::Statement(Period {
                    start: Some("2025-03-01".into()),
                    end: "2025-03-31".into(),
                }),
            }
        );
        assert!(!opened.recognized);
        let moved = "N26/DE11100110012600000001/2025-03-01_2025-03-31.pdf";
        assert_eq!(archive(&app).await, vec![moved]);
        assert_eq!(backed_up(&app, moved).await, bank_document());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_recognized_bank_document_is_refiled_by_hand_but_a_recognized_statement_is_not() {
        let app = app(&history(accounts())).await;
        upload(
            &app,
            &[
                ("gebühren.pdf", &document_sample("n26-fee-statement")),
                ("n26.pdf", &sample("n26")),
            ],
        )
        .await;
        let fees = id_of(&app, &document_sample("n26-fee-statement")).await;
        let statement = id_of(&app, &sample("n26")).await;
        let opened: my_money_types::ArchivedDocument =
            get_json(&app, &my_money_types::document_path(fees)).await;
        assert!(opened.recognized && opened.refilable);
        let read: my_money_types::ArchivedDocument =
            get_json(&app, &my_money_types::document_path(statement)).await;
        assert!(read.recognized && !read.refilable);
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "N26",
            "account": null,
            "kind": {"bank_document": {"date": "2025-03-17", "document_type": "letter"}},
        });

        // A statement the app recognized is filed as it reads it.
        assert_eq!(
            file(&app, statement, by_hand.clone()).await.0,
            StatusCode::CONFLICT
        );
        // Only filed by hand: no account takes a bank document's number.
        assert_eq!(
            file(
                &app,
                fees,
                serde_json::json!({"how": "under_account", "account": "Bargeld"})
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(file(&app, fees, by_hand).await.0, StatusCode::NO_CONTENT);

        let opened: my_money_types::ArchivedDocument =
            get_json(&app, &my_money_types::document_path(fees)).await;
        assert!(!opened.recognized);
        assert_eq!(
            opened.filing,
            Filing {
                bank: "N26".into(),
                account: None,
                kind: Kind::bank_document("2025-03-17", Some(DocumentType::Letter)),
            }
        );
        assert_eq!(
            archive(&app).await,
            vec![
                "N26/2025-03-17_letter.pdf",
                "N26/DE11100110012600000001/2025-01-01_2025-01-31.pdf",
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_filed_document_is_sent_back_to_the_list_with_how_it_was_filed() {
        let app = app(&history(accounts())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("gebühren.pdf", &document_sample("n26-fee-statement")),
                ("n26.pdf", &sample("n26")),
            ],
        )
        .await;
        let letter = id_of(&app, &bank_document()).await;
        let fees = id_of(&app, &document_sample("n26-fee-statement")).await;
        let statement = id_of(&app, &sample("n26")).await;
        let letter_filing = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        file(&app, letter, letter_filing.clone()).await;
        let back =
            async |id: i64| request(&app, "DELETE", &my_money_types::filing_path(id), None).await;

        // Not a statement the app recognized.
        assert_eq!(back(statement).await.status(), StatusCode::CONFLICT);
        assert_eq!(back(letter).await.status(), StatusCode::NO_CONTENT);
        assert_eq!(back(fees).await.status(), StatusCode::NO_CONTENT);
        // Nor one in the list already, nor one that is not there at all.
        assert_eq!(back(letter).await.status(), StatusCode::CONFLICT);
        assert_eq!(back(letter + 100).await.status(), StatusCode::NOT_FOUND);

        let list = to_file(&app).await;
        let documents: Vec<_> = list
            .documents
            .iter()
            .map(|d| (d.file.as_str(), d.read.clone(), d.was.clone()))
            .collect();
        assert_eq!(
            documents,
            vec![
                (
                    "brev.pdf",
                    None,
                    Some(Filing {
                        bank: "DNB".into(),
                        account: Some("DNB brukskonto".into()),
                        kind: Kind::bank_document("2025-02-20", None),
                    })
                ),
                (
                    "gebühren.pdf",
                    None,
                    Some(Filing {
                        bank: "N26".into(),
                        account: Some("N26 Konto".into()),
                        kind: Kind::bank_document("2025-03-17", Some(DocumentType::FeeStatement)),
                    })
                ),
            ]
        );
        let opened = request(&app, "GET", &my_money_types::document_path(letter), None).await;
        assert_eq!(opened.status(), StatusCode::NOT_FOUND);
        let paths = archive(&app).await;
        assert_eq!(paths.len(), 3);
        assert_eq!(
            paths.iter().filter(|p| p.starts_with("to-file/")).count(),
            2,
            "{paths:?}"
        );
        // In the list, it is filed again, or deleted, as any other.
        assert_eq!(
            file(&app, letter, letter_filing).await.0,
            StatusCode::NO_CONTENT
        );
        let deleted = request(&app, "DELETE", &my_money_types::document_path(fees), None).await;
        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            archive(&app).await,
            vec![
                "DNB/12345678903/2025-02-20.pdf",
                "N26/DE11100110012600000001/2025-01-01_2025-01-31.pdf",
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_recognized_after_one_filed_by_hand_in_its_place_is_filed_beside_it() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let id = id_of(&app, &bank_document()).await;
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "N26",
            "account": "N26 Konto",
            "kind": {"statement": {"start": "2025-01-01", "end": "2025-01-31"}},
        });
        assert_eq!(file(&app, id, by_hand).await.0, StatusCode::NO_CONTENT);

        let lines = upload(&app, &[("n26.pdf", &sample("n26"))]).await;

        assert!(
            matches!(lines[0].outcome, Outcome::Imported { .. }),
            "{lines:?}"
        );
        assert_eq!(
            archive(&app).await,
            vec![
                "N26/DE11100110012600000001/2025-01-01_2025-01-31-2.pdf",
                "N26/DE11100110012600000001/2025-01-01_2025-01-31.pdf",
            ]
        );
        app.ledger.close().await.unwrap();
    }
}
