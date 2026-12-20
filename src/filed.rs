//! The statement archive as the owner browses it (US-20): every filed
//! document by bank, then by account, newest first; each opened with how it
//! is filed and whether the app recognized it.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{
    Archive, ArchiveAccount, ArchiveBank, ArchiveEntry, ArchivedDocument, Filing, Kind, Place,
};

use crate::archive::{self, Account, Document};
use crate::ledger::Ledger;

/// GET [`my_money_types::ARCHIVE_PATH`].
pub async fn list(State(ledger): State<Ledger>) -> Response {
    match read_archive(&ledger).await {
        Ok(archive) => Json(archive).into_response(),
        Err(error) => {
            tracing::error!("Reading the statement archive failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// GET [`my_money_types::DOCUMENT_ROUTE`]: a filed document, with how it is
/// filed; `404` for one in the list to file.
pub async fn document(State(ledger): State<Ledger>, Path(id): Path<i64>) -> Response {
    match read_document(&ledger, id).await {
        Ok(Some(document)) => Json(document).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Reading the document {id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The filed document `id`, with how it is filed; `None` if there is none
/// or it waits in the list to file.
async fn read_document(ledger: &Ledger, id: i64) -> anyhow::Result<Option<ArchivedDocument>> {
    let Some(document) = archive::document(ledger, id).await? else {
        return Ok(None);
    };
    let accounts = archive::accounts(ledger).await?;
    Ok(
        filed_under(&document, &accounts).map(|(filing, account)| ArchivedDocument {
            id,
            file: document.uploaded_name.clone(),
            uploaded_at: document.uploaded_at.clone(),
            filing,
            account_id: account.map(|account| account.id),
            recognized: document.is_read(),
        }),
    )
}

/// How `document` is filed, and the account it is under, if any; `None`
/// if it waits in the list to file. Under an account, it is at the
/// account's bank as the ledger names it, whatever name the app read from
/// the document: one bank, one name.
fn filed_under<'a>(
    document: &Document,
    accounts: &'a [Account],
) -> Option<(Filing, Option<&'a Account>)> {
    let Place::Filed(mut filing) = document.place(accounts) else {
        return None;
    };
    let account = filing
        .account
        .as_ref()
        .and_then(|name| accounts.iter().find(|account| &account.name == name));
    if let Some(bank) = account.and_then(|account| account.bank.clone()) {
        filing.bank = bank;
    }
    Some((filing, account))
}

/// A document's place in its list, newest first: by its last day, a
/// statement's end or a bank document's date, then by its first, for
/// statements ending alike.
fn newest_first_key(entry: &ArchiveEntry) -> Reverse<(String, String, i64)> {
    let (day, start) = match &entry.kind {
        Kind::Statement(period) => (period.end.clone(), period.start.clone().unwrap_or_default()),
        Kind::BankDocument { date, .. } => (date.clone(), date.clone()),
    };
    Reverse((day, start, entry.id))
}

/// Every filed document, by bank, then by account.
async fn read_archive(ledger: &Ledger) -> anyhow::Result<Archive> {
    let accounts = archive::accounts(ledger).await?;
    let documents = archive::filed(ledger).await?;
    // By bank's name as written, then by account's id (none for the
    // bank's own documents).
    let mut banks: BTreeMap<String, BTreeMap<Option<i64>, Vec<ArchiveEntry>>> = BTreeMap::new();
    for document in &documents {
        let Some((filing, account)) = filed_under(document, &accounts) else {
            continue;
        };
        banks
            .entry(filing.bank)
            .or_default()
            .entry(account.map(|account| account.id))
            .or_default()
            .push(ArchiveEntry {
                id: document.id,
                kind: filing.kind,
            });
    }
    let mut banks: Vec<ArchiveBank> = banks
        .into_iter()
        .map(|(name, groups)| {
            let mut bank = ArchiveBank {
                name,
                accounts: Vec::new(),
                documents: Vec::new(),
            };
            for (account, mut entries) in groups {
                entries.sort_by_key(newest_first_key);
                match account.and_then(|id| accounts.iter().find(|a| a.id == id)) {
                    Some(account) => bank.accounts.push(ArchiveAccount {
                        id: account.id,
                        name: account.name.clone(),
                        closed: account.closed,
                        documents: entries,
                    }),
                    None => bank.documents = entries,
                }
            }
            bank.accounts
                .sort_by_key(|account| account.name.to_lowercase());
            bank
        })
        .collect();
    banks.sort_by_key(|bank| bank.name.to_lowercase());
    Ok(Archive { banks })
}

#[cfg(test)]
mod tests {
    use crate::test_app::*;
    use axum::http::StatusCode;
    use my_money_types::{
        ARCHIVE_PATH, Archive, ArchivedDocument, Filing, Kind, Period, document_path,
    };

    /// The owner's accounts, the savings account closed, DKB's without its
    /// number: its statements wait to be filed.
    fn with_closed_savings() -> Vec<crate::history::Account> {
        let mut accounts = accounts();
        accounts[1].closed = true;
        accounts[3].number = None;
        accounts[3].iban = None;
        accounts
    }

    /// Files the document `id` by hand as a bank document of DNB's of
    /// `date`, under `account` or none.
    async fn file_by_hand(app: &App, id: i64, account: Option<&str>, date: &str) {
        let how = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": account,
            "kind": {"bank_document": {"date": date}},
        });
        let response = request(app, "POST", &my_money_types::filing_path(id), Some(&how)).await;
        assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);
    }

    fn statement(start: &str, end: &str) -> Kind {
        Kind::Statement(Period {
            start: Some(start.into()),
            end: end.into(),
        })
    }

    #[tokio::test]
    async fn the_archive_has_every_filed_document_by_bank_and_account_newest_first() {
        let app = app(&history(with_closed_savings())).await;
        upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("n26.pdf", &sample("n26")),
                ("sparing.pdf", &sample("dnb-savings")),
                ("brev.pdf", &bank_document()),
                ("brev 2.pdf", &another_bank_document(2)),
                // Its number belongs to no account: not in the archive.
                ("dkb.pdf", &sample("dkb-new")),
            ],
        )
        .await;
        file_by_hand(
            &app,
            id_of(&app, &bank_document()).await,
            Some("DNB brukskonto"),
            "2025-02-20",
        )
        .await;
        file_by_hand(
            &app,
            id_of(&app, &another_bank_document(2)).await,
            None,
            "2024-11-02",
        )
        .await;

        let archive: Archive = get_json(&app, ARCHIVE_PATH).await;

        let banks: Vec<_> = archive
            .banks
            .iter()
            .map(|bank| {
                let accounts: Vec<_> = bank
                    .accounts
                    .iter()
                    .map(|account| {
                        let kinds: Vec<_> =
                            account.documents.iter().map(|d| d.kind.clone()).collect();
                        (account.name.as_str(), account.closed, kinds)
                    })
                    .collect();
                let own: Vec<_> = bank.documents.iter().map(|d| d.kind.clone()).collect();
                (bank.name.as_str(), accounts, own)
            })
            .collect();
        assert_eq!(
            banks,
            vec![
                (
                    "DNB",
                    vec![
                        (
                            "DNB brukskonto",
                            false,
                            vec![
                                Kind::bank_document("2025-02-20", None),
                                statement("2025-01-01", "2025-01-31"),
                            ]
                        ),
                        (
                            "DNB Sparekonto Pluss",
                            true,
                            vec![statement("2025-01-01", "2025-12-31")]
                        ),
                    ],
                    vec![Kind::bank_document("2024-11-02", None)],
                ),
                (
                    "N26",
                    vec![(
                        "N26 Konto",
                        false,
                        vec![statement("2025-01-01", "2025-01-31")]
                    )],
                    vec![],
                ),
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_filed_document_opens_with_how_it_is_filed_and_whether_the_app_recognized_it() {
        let app = app(&history(with_closed_savings())).await;
        upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("brev.pdf", &bank_document()),
                ("dkb.pdf", &sample("dkb-new")),
            ],
        )
        .await;
        let letter = id_of(&app, &bank_document()).await;
        file_by_hand(&app, letter, Some("DNB brukskonto"), "2025-02-20").await;
        let overview: my_money_types::Overview =
            get_json(&app, my_money_types::OVERVIEW_PATH).await;
        let current = overview
            .accounts()
            .find(|account| account.name == "DNB brukskonto")
            .unwrap()
            .id;

        let read: ArchivedDocument = get_json(
            &app,
            &document_path(id_of(&app, &sample("dnb-current")).await),
        )
        .await;
        let by_hand: ArchivedDocument = get_json(&app, &document_path(letter)).await;

        assert_eq!(
            (read.file.as_str(), read.recognized, read.account_id),
            ("januar.pdf", true, Some(current))
        );
        assert_eq!(
            read.filing,
            Filing {
                bank: "DNB".into(),
                account: Some("DNB brukskonto".into()),
                kind: statement("2025-01-01", "2025-01-31"),
            }
        );
        assert_eq!(
            (
                by_hand.file.as_str(),
                by_hand.recognized,
                by_hand.account_id
            ),
            ("brev.pdf", false, Some(current))
        );
        assert_eq!(by_hand.filing.kind, Kind::bank_document("2025-02-20", None));
        // The archive leads to the same account.
        let archive: Archive = get_json(&app, ARCHIVE_PATH).await;
        assert_eq!(archive.banks[0].accounts[0].id, current);
        // One waiting to be filed is not in the archive, nor one that is
        // not there at all.
        let dkb = id_of(&app, &sample("dkb-new")).await;
        for id in [dkb, dkb + 100] {
            let response = request(&app, "GET", &document_path(id), None).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
        }
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_filed_documents_pdf_opens_in_the_browser_under_its_name_in_the_archive() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let id = id_of(&app, &sample("dnb-current")).await;

        let response = request(&app, "GET", &my_money_types::document_pdf_path(id), None).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[axum::http::header::CONTENT_DISPOSITION],
            r#"inline; filename="2025-01-01_2025-01-31.pdf""#
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_is_under_its_accounts_bank_as_the_ledger_names_it() {
        let mut accounts = accounts();
        accounts[0].bank = Some("DNB Bank ASA".into());
        let app = app(&history(accounts)).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let archive: Archive = get_json(&app, ARCHIVE_PATH).await;
        let opened: ArchivedDocument = get_json(
            &app,
            &document_path(id_of(&app, &sample("dnb-current")).await),
        )
        .await;

        assert_eq!(archive.banks[0].name, "DNB Bank ASA");
        assert_eq!(opened.filing.bank, "DNB Bank ASA");
        app.ledger.close().await.unwrap();
    }
}
