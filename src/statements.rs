//! Uploading statements (US-17): a batch of PDFs in one request, each
//! recognized (US-18, US-21) and filed in the statement archive under the
//! account with its number, or kept in the list to file (US-19), with one
//! line per file saying which; a statement filed is imported (US-23). A
//! zip in the batch is each file in it (US-91).

use axum::{
    Json,
    body::Bytes,
    extract::{Multipart, State},
    response::{IntoResponse, Response},
};
use my_money_types::{GoneTransaction, Outcome, Place, Refusal, UPLOAD_FIELD, Upload, UploadLine};
use sha2::{Digest, Sha256};

use crate::archive::{self, Recorded, Source};
use crate::import::{self, Import, Interpreted};
use crate::language::Language;
use crate::ledger::{Changing, Ledger};
use crate::recognition::{self, Recognized};
use crate::unpack;

/// The most one batch may weigh: 50 statements of a few hundred kilobytes
/// each, and room to spare.
pub const BODY_LIMIT: usize = 256 * 1024 * 1024;

/// POST [`my_money_types::STATEMENTS_PATH`]: takes every file of the batch
/// in turn, each on its own: one that fails does not stop the others. A zip
/// is each file in it, with a line of its own (US-91).
pub async fn upload(
    State(ledger): State<Ledger>,
    language: Language,
    mut multipart: Multipart,
) -> Response {
    let mut lines = Vec::new();
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            // The request itself broke off: what came before is filed, and
            // the device hears nothing of it, so it sends the batch again,
            // which finds those already there.
            Err(error) => return (error.status(), error.body_text()).into_response(),
        };
        if field.name() != Some(UPLOAD_FIELD) {
            continue;
        }
        let name = field.file_name().unwrap_or_default().to_string();
        let bytes = match field.bytes().await {
            Ok(bytes) => bytes,
            Err(error) => return (error.status(), error.body_text()).into_response(),
        };
        let files = match tokio::task::spawn_blocking(move || unpack::files_in(&name, bytes)).await
        {
            Ok(files) => files,
            Err(error) => {
                tracing::error!("Unpacking an uploaded file failed: {error:#}");
                return axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        };
        for unpack::File { name, content, .. } in files {
            let (outcome, gone) = match content {
                Err(refusal) => (Outcome::Refused(refusal), Vec::new()),
                Ok(bytes) => match file_one(&ledger, language, &name, bytes).await {
                    Ok(filed) => filed,
                    Err(error) => {
                        tracing::error!("Filing the uploaded {name:?} failed: {error:#}");
                        (Outcome::Refused(Refusal::NotStored), Vec::new())
                    }
                },
            };
            lines.push(UploadLine {
                file: name,
                outcome,
                gone,
            });
        }
    }
    Json(Upload { lines }).into_response()
}

/// Files one uploaded file, `bytes` named `file`: a recognized statement
/// or bank document under the account with its number, or into the list to
/// file if no account has it; a bank document that names no account under
/// its bank (US-21); anything else into the list to file (US-19). Unless it
/// is kept already. With it, the transactions of a statement it replaced
/// that are gone carrying what the owner set on them (US-41), categories
/// named in `language`.
pub async fn file_one(
    ledger: &Ledger,
    language: Language,
    file: &str,
    bytes: Bytes,
) -> anyhow::Result<(Outcome, Vec<GoneTransaction>)> {
    if !is_pdf(&bytes) {
        return Ok((Outcome::Refused(Refusal::NotPdf), Vec::new()));
    }
    let sha256 = Sha256::digest(&bytes).to_vec();
    // The same bytes are the same document: not recognized again.
    if let Some(placed) = archive::with_hash(ledger, &sha256).await? {
        return Ok((already_there(placed), Vec::new()));
    }
    let (pdf, name) = (bytes.clone(), file.to_string());
    let recognized =
        tokio::task::spawn_blocking(move || recognition::recognize(&pdf, &name)).await?;

    // One file at a time: what is already there is looked up and the new one
    // filed without another upload between them.
    ledger
        .change(async |ledger| {
            let before = Interpreted::take(ledger, language).await?;
            let outcome = file_in(ledger, file, &bytes, &sha256, &recognized).await?;
            let gone = before.gone_since(ledger).await?;
            Ok((outcome, gone))
        })
        .await
}

/// [`file_one`]'s filing of the document `bytes`, `recognized` as it is,
/// within a change.
async fn file_in(
    ledger: &Changing<'_>,
    file: &str,
    bytes: &[u8],
    sha256: &[u8],
    recognized: &Option<Recognized>,
) -> anyhow::Result<Outcome> {
    let upload = Source::Upload {
        file,
        bytes,
        sha256,
    };
    let stored = match archive::record(ledger, upload, recognized.as_ref()).await? {
        Recorded::AlreadyThere(placed) => return Ok(already_there(placed)),
        Recorded::Recorded { placed, .. } => placed,
    };
    Ok(match stored.as_place() {
        // A statement is imported as soon as it is filed (US-23).
        Place::Filed(filing) => match import::import_filed(ledger, &stored.document).await? {
            Some(Import::Imported(transactions)) => Outcome::Imported {
                filing,
                transactions,
            },
            Some(Import::NotImported(problem)) => Outcome::NotImported { filing, problem },
            Some(Import::Replaced(by)) => Outcome::Replaced { filing, by },
            Some(Import::NoImporter) | None => Outcome::Filed(filing),
        },
        Place::ToFile(read) => Outcome::ToFile(read),
    })
}

/// What became of an upload kept already as `placed`.
fn already_there(placed: archive::Placed) -> Outcome {
    Outcome::AlreadyThere {
        place: placed.as_place(),
        file: placed.document.uploaded_name,
    }
}

/// Whether `bytes` are a PDF: its header within the first 1024 bytes, as
/// PDF readers look for it. DNB's online bank puts a bit of HTML before it
/// in many of its documents (US-21).
pub(crate) fn is_pdf(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|window| window == b"%PDF-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::{upload, *};
    use my_money_types::{
        DocumentType, Filing, Kind, Outcome, Period, Place, ReadDocument, Refusal, UploadLine,
    };

    fn period(start: &str, end: &str) -> Period {
        Period {
            start: Some(start.into()),
            end: end.into(),
        }
    }

    fn filing(bank: &str, account: &str, start: &str, end: &str) -> Filing {
        Filing {
            bank: bank.into(),
            account: Some(account.into()),
            kind: Kind::Statement(period(start, end)),
        }
    }

    fn dnb_current() -> Filing {
        filing("DNB", "DNB brukskonto", "2025-01-01", "2025-01-31")
    }

    #[tokio::test]
    async fn a_recognized_statement_is_filed_under_the_account_with_its_number() {
        let app = app(&history(accounts())).await;

        let lines = upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert_eq!(
            lines,
            vec![UploadLine {
                file: "januar.pdf".into(),
                // And imported (US-23).
                outcome: Outcome::Imported {
                    filing: dnb_current(),
                    transactions: 18
                },
                gone: Vec::new(),
            }]
        );
        assert_eq!(archive(&app).await.len(), 1);
        app.ledger.close().await.unwrap();
    }

    fn line(file: &str, outcome: Outcome) -> UploadLine {
        UploadLine {
            file: file.into(),
            outcome,
            gone: Vec::new(),
        }
    }

    #[tokio::test]
    async fn what_the_app_cannot_file_is_kept_to_file_and_only_what_is_no_pdf_refused() {
        // The DKB account without its number, as before the owner adds it.
        let mut without_dkb = accounts();
        without_dkb[3].number = None;
        let app = app(&history(without_dkb)).await;

        let lines = upload(
            &app,
            &[
                ("notes.txt", b"not a PDF"),
                ("brev.pdf", &bank_document()),
                ("dkb.pdf", &sample("dkb-new")),
                ("januar.pdf", &sample("dnb-current")),
            ],
        )
        .await;

        assert_eq!(
            lines,
            vec![
                line("notes.txt", Outcome::Refused(Refusal::NotPdf)),
                line("brev.pdf", Outcome::ToFile(None)),
                line(
                    "dkb.pdf",
                    Outcome::ToFile(Some(ReadDocument {
                        bank: "DKB".into(),
                        number: "1012345678".into(),
                        kind: Kind::Statement(period("2023-07-05", "2023-10-04")),
                    }))
                ),
                line(
                    "januar.pdf",
                    Outcome::Imported {
                        filing: dnb_current(),
                        transactions: 18
                    }
                ),
            ]
        );
        // Each kept whole; nothing of the refused file is left behind.
        assert_eq!(
            archive(&app).await,
            vec![
                "DKB/DE22120300001012345678/2023-07-05_2023-10-04.pdf".into(),
                archive_of_dnb_current(),
                format!(
                    "to-file/{}.pdf",
                    hex::encode(&Sha256::digest(bank_document())[..8])
                ),
            ]
        );
        let leftovers: Vec<_> = std::fs::read_dir(app.data.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| !name.starts_with("ledger.db") && name != "archive" && name != "spa")
            .collect();
        assert_eq!(leftovers, Vec::<String>::new());
        app.ledger.close().await.unwrap();
    }

    fn archive_of_dnb_current() -> String {
        "DNB/NO1212345678903/2025-01-01_2025-01-31.pdf".into()
    }

    #[tokio::test]
    async fn the_same_file_again_is_already_there_even_once_its_account_lost_its_number_and_it_waits_to_be_filed()
     {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let mut without_number = accounts();
        without_number[0].number = None;
        crate::conversion::put(&app.ledger, &history(without_number))
            .await
            .unwrap();

        let lines = upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert_eq!(
            lines[0].outcome,
            Outcome::AlreadyThere {
                place: Place::ToFile(Some(ReadDocument {
                    bank: "DNB".into(),
                    number: "1234.56.78903".into(),
                    kind: Kind::Statement(period("2025-01-01", "2025-01-31")),
                })),
                file: "januar.pdf".into(),
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_number_matches_without_spaces_and_dots_and_inside_its_iban() {
        let app = app(&history(accounts())).await;

        let lines = upload(
            &app,
            &[
                ("spare.pdf", &sample("dnb-savings")),
                ("n26.pdf", &sample("n26")),
                ("dkb.pdf", &sample("dkb-new")),
            ],
        )
        .await;

        let accounts: Vec<_> = lines
            .iter()
            .map(|line| match &line.outcome {
                Outcome::Filed(filing) | Outcome::Imported { filing, .. } => {
                    filing.account.as_deref().unwrap()
                }
                other => panic!("{} is not filed: {other:?}", line.file),
            })
            .collect();
        assert_eq!(accounts, ["DNB Sparekonto Pluss", "N26 Konto", "DKB-Cash"]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn converting_again_keeps_the_archive_under_the_accounts_with_their_numbers() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        // Renamed in KMyMoney and converted again: every account is new.
        let mut renamed = accounts();
        renamed[0].name = "DNB Pluss brukskonto".into();
        crate::conversion::put(&app.ledger, &history(renamed))
            .await
            .unwrap();

        assert_eq!(archive(&app).await, vec![archive_of_dnb_current()]);
        let lines = upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        assert_eq!(
            lines[0].outcome,
            Outcome::AlreadyThere {
                place: Place::Filed(Filing {
                    account: Some("DNB Pluss brukskonto".into()),
                    ..dnb_current()
                }),
                file: "januar.pdf".into(),
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_batch_of_50_statements_goes_through_in_one_upload() {
        let app = app(&history(accounts())).await;
        // The current account's statements of 50 months, each its own period,
        // from the 29th of the month before to the 28th.
        let months: Vec<(String, Vec<u8>)> = (0..50)
            .map(|month| {
                let (year, month) = (2025 + month / 12, month % 12 + 1);
                let (before_year, before) = match month {
                    1 => (year - 1, 12),
                    _ => (year, month - 1),
                };
                let statement = changed_all(
                    "dnb-current",
                    &[
                        (
                            "Ny saldo per 31.01.2025",
                            &format!("Ny saldo per 28.{month:02}.{year}"),
                        ),
                        (
                            "Saldo forrige utskrift 31.12.2024",
                            &format!("Saldo forrige utskrift 28.{before:02}.{before_year}"),
                        ),
                    ],
                );
                (format!("{year}-{month:02}.pdf"), statement)
            })
            .collect();
        let files: Vec<(&str, &[u8])> = months
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();

        let lines = upload(&app, &files).await;

        assert_eq!(lines.len(), 50);
        assert!(
            lines
                .iter()
                .all(|line| matches!(line.outcome, Outcome::Imported { .. })),
            "{lines:?}"
        );
        assert_eq!(archive(&app).await.len(), 50);
        app.ledger.close().await.unwrap();
    }

    #[test]
    fn a_pdf_may_have_something_before_its_header_as_dnbs_online_bank_puts_there() {
        let mut dnb = b"\n\t<table><tr><td><a href=\"#\">Skriv ut</a></td></tr></table>\n".to_vec();
        dnb.extend_from_slice(&document_sample("dnb-interest-change"));
        assert!(is_pdf(&dnb));
        assert!(is_pdf(b"%PDF-1.4"));
        assert!(!is_pdf(&[&[b' '; 1024][..], b"%PDF-1.4"].concat()));
        assert!(!is_pdf(b"not a PDF"));
    }

    #[tokio::test]
    async fn a_batch_may_weigh_far_more_than_a_form() {
        let app = app(&history(accounts())).await;
        // 50 statements of DNB's, at about 165 kB each.
        let heavy = vec![b'x'; 50 * 165 * 1024];

        let lines = upload(&app, &[("tung.bin", &heavy)]).await;

        assert_eq!(
            lines,
            vec![line("tung.bin", Outcome::Refused(Refusal::NotPdf))]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn minveos_folder_of_documents_files_its_statement_under_the_cash_account_its_notice_under_the_depot()
     {
        // As Minveo's year's documents are downloaded, in a zip (US-85).
        let mut accounts = accounts();
        accounts.push(crate::test_app::account(
            "Minveo Depot",
            "Minveo",
            Some("001234567006"),
        ));
        accounts.push(crate::history::Account {
            depot: true,
            ..crate::test_app::account("Minveo Wertpapiere", "Minveo", Some("001234567006"))
        });
        let app = app(&history(accounts)).await;
        let zip = crate::test_app::zip_of(&[
            (
                "Vermoegensuebersicht_zum_28_02_2021-001234567006.pdf",
                &sample("minveo"),
            ),
            (
                "Ausschuettung_BEISPIEL_vom_18_02_2021.pdf",
                &document_sample("minveo-distribution"),
            ),
        ]);

        let lines = upload(&app, &[("2021 Dokumentenmappe.zip", &zip)]).await;

        let outcomes: Vec<_> = lines.iter().map(|line| &line.outcome).collect();
        assert_eq!(
            outcomes,
            vec![
                // Imported over the whole history (US-82).
                &Outcome::Imported {
                    filing: Filing {
                        bank: "Minveo".into(),
                        account: Some("Minveo Depot".into()),
                        kind: Kind::Statement(Period {
                            start: Some("2021-02-01".into()),
                            end: "2021-02-28".into(),
                        }),
                    },
                    transactions: 12,
                },
                &Outcome::Filed(Filing {
                    bank: "Minveo".into(),
                    account: Some("Minveo Wertpapiere".into()),
                    kind: bank_document_of("2021-02-18", DocumentType::TransactionNotice),
                }),
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn each_file_in_a_zip_is_taken_as_if_uploaded_by_its_path_in_the_zip_and_the_zip_not_kept()
     {
        let app = app(&history(accounts())).await;
        let nested = crate::test_app::zip_of(&[("b.pdf", &sample("n26"))]);
        let first = crate::test_app::zip_of(&[
            ("Post/", b""),
            // Dated by its own name, not its folder's (US-79, US-91).
            (
                "Post/2016-12-15 Dividende.pdf",
                &document_sample("ing-letter"),
            ),
            ("Auszüge/januar.pdf", &sample("dnb-current")),
            ("liesmich.txt", b"hallo"),
            ("alt.zip", &nested),
        ]);
        // Overlapping the first: its PDFs are kept once.
        let second = crate::test_app::zip_of(&[
            ("januar.pdf", &sample("dnb-current")),
            ("n26.pdf", &sample("n26")),
        ]);

        let lines = upload(
            &app,
            &[("Dokumentenmappe.zip", &first), ("Mappe 2.zip", &second)],
        )
        .await;

        let outcomes: Vec<_> = lines
            .iter()
            .map(|line| (line.file.as_str(), &line.outcome))
            .collect();
        assert_eq!(
            outcomes,
            vec![
                (
                    "Post/2016-12-15 Dividende.pdf",
                    &Outcome::Filed(Filing {
                        bank: "ING Diba".into(),
                        account: None,
                        kind: bank_document_of("2016-12-15", DocumentType::Letter),
                    })
                ),
                (
                    "Auszüge/januar.pdf",
                    &Outcome::Imported {
                        filing: dnb_current(),
                        transactions: 18
                    }
                ),
                ("liesmich.txt", &Outcome::Refused(Refusal::NotPdfInZip)),
                ("alt.zip", &Outcome::Refused(Refusal::ZipInZip)),
                (
                    "januar.pdf",
                    &Outcome::AlreadyThere {
                        place: Place::Filed(dnb_current()),
                        file: "Auszüge/januar.pdf".into(),
                    }
                ),
                ("n26.pdf", &lines[5].outcome),
            ]
        );
        assert!(
            matches!(lines[5].outcome, Outcome::Imported { .. }),
            "{:?}",
            lines[5]
        );
        assert_eq!(
            archive(&app).await,
            vec![
                archive_of_dnb_current(),
                "ING Diba/2016-12-15_letter.pdf".into(),
                "N26/DE11100110012600000001/2025-01-01_2025-01-31.pdf".into(),
            ]
        );
        app.ledger.close().await.unwrap();
    }

    fn bank_document_of(date: &str, document_type: DocumentType) -> Kind {
        Kind::bank_document(date, Some(document_type))
    }

    #[tokio::test]
    async fn a_bank_document_is_filed_under_the_account_it_names_or_else_under_its_bank() {
        let app = app(&history(accounts())).await;

        let lines = upload(
            &app,
            &[
                ("rente.pdf", &document_sample("dnb-interest-change")),
                ("gebyrer.pdf", &document_sample("n26-fee-statement")),
                ("entgelte.pdf", &document_sample("dkb-fee-statement")),
                // Of every account: of none.
                ("årsoppgave.pdf", &document_sample("dnb-tax-summary")),
                ("preise.pdf", &document_sample("n26-terms")),
            ],
        )
        .await;

        let filed = |bank: &str, account: Option<&str>, kind: Kind| {
            Outcome::Filed(Filing {
                bank: bank.into(),
                account: account.map(Into::into),
                kind,
            })
        };
        assert_eq!(
            lines.into_iter().map(|l| l.outcome).collect::<Vec<_>>(),
            vec![
                filed(
                    "DNB",
                    Some("DNB Sparekonto Pluss"),
                    bank_document_of("2025-06-25", DocumentType::InterestChange)
                ),
                filed(
                    "N26",
                    Some("N26 Konto"),
                    bank_document_of("2025-03-17", DocumentType::FeeStatement)
                ),
                filed(
                    "DKB",
                    Some("DKB-Cash"),
                    bank_document_of("2025-01-01", DocumentType::FeeStatement)
                ),
                filed(
                    "DNB",
                    None,
                    bank_document_of("2024-12-31", DocumentType::TaxSummary)
                ),
                filed(
                    "N26",
                    None,
                    bank_document_of("2022-05-25", DocumentType::TermsAndConditions)
                ),
            ]
        );
        assert_eq!(
            archive(&app).await,
            vec![
                "DKB/DE22120300001012345678/2025-01-01_fee_statement.pdf".to_string(),
                "DNB/12346011112/2025-06-25_interest_change.pdf".into(),
                "DNB/2024-12-31_tax_summary.pdf".into(),
                "N26/2022-05-25_terms_and_conditions.pdf".into(),
                "N26/DE11100110012600000001/2025-03-17_fee_statement.pdf".into(),
            ]
        );
        app.ledger.close().await.unwrap();
    }
}
