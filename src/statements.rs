//! Uploading statements (US-17): a batch of PDFs in one request, each
//! recognized (US-18, US-21) and filed in the statement archive under the
//! account with its number, or kept in the list to file (US-19), with one
//! line per file saying which; a statement filed is imported (US-23).

use axum::{
    Json,
    body::Bytes,
    extract::{Multipart, State},
    response::{IntoResponse, Response},
};
use my_money_types::{Outcome, Place, Refusal, UPLOAD_FIELD, Upload, UploadLine};
use sha2::{Digest, Sha256};

use crate::archive::{self, Document, NewDocument};
use crate::import::{self, Import};
use crate::ledger::{Changing, Ledger};
use crate::recognition::{self, Recognized, Statement};

/// The most one batch may weigh: 50 statements of a few hundred kilobytes
/// each, and room to spare.
pub const BODY_LIMIT: usize = 256 * 1024 * 1024;

/// POST [`my_money_types::STATEMENTS_PATH`]: takes every file of the batch
/// in turn, each on its own: one that fails does not stop the others.
pub async fn upload(State(ledger): State<Ledger>, mut multipart: Multipart) -> Response {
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
        let file = field.file_name().unwrap_or_default().to_string();
        let bytes = match field.bytes().await {
            Ok(bytes) => bytes,
            Err(error) => return (error.status(), error.body_text()).into_response(),
        };
        let outcome = match file_one(&ledger, &file, bytes).await {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::error!("Filing the uploaded {file:?} failed: {error:#}");
                Outcome::Refused(Refusal::NotStored)
            }
        };
        lines.push(UploadLine { file, outcome });
    }
    Json(Upload { lines }).into_response()
}

/// Files one uploaded file, `bytes` named `file`: a recognized statement
/// or bank document under the account with its number, or into the list to
/// file if no account has it; a bank document that names no account under
/// its bank (US-21); anything else into the list to file (US-19). Unless it
/// is kept already.
pub async fn file_one(ledger: &Ledger, file: &str, bytes: Bytes) -> anyhow::Result<Outcome> {
    if !is_pdf(&bytes) {
        return Ok(Outcome::Refused(Refusal::NotPdf));
    }
    let sha256 = Sha256::digest(&bytes).to_vec();
    if let Some(outcome) = already_there(ledger, &sha256, None).await? {
        return Ok(outcome);
    }
    let pdf = bytes.clone();
    let recognized = tokio::task::spawn_blocking(move || recognition::recognize(&pdf)).await?;

    // One file at a time: what is already there is looked up and the new one
    // filed without another upload between them.
    ledger
        .change(async |ledger| file_in(ledger, file, &bytes, &sha256, &recognized).await)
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
    let statement = match recognized {
        Some(Recognized::Statement(statement)) => Some(statement),
        _ => None,
    };
    if let Some(outcome) = already_there(ledger, sha256, statement).await? {
        return Ok(outcome);
    }
    let path = match recognized {
        Some(Recognized::Statement(statement)) => {
            archive::statement_path(statement.bank.name(), &statement.iban, &statement.period)
        }
        Some(Recognized::BankDocument(document)) => archive::bank_document_path(
            document.bank.name(),
            document
                .account
                .as_ref()
                .map(|account| account.number.as_str()),
            &document.date,
            document.document_type,
        ),
        None => archive::to_file_path(sha256),
    };
    // A document filed by hand may be at that place already.
    let path = archive::free_path(ledger, &path, None).await?;
    let new = match recognized {
        Some(Recognized::Statement(statement)) => NewDocument {
            uploaded_name: file,
            sha256,
            filing: Some("read"),
            kind: Some("statement"),
            bank: Some(statement.bank.name()),
            number: Some(&statement.number),
            iban: Some(&statement.iban),
            period: Some(&statement.period),
            issued: Some(&statement.issued),
            recognizer: Some(statement.bank.recognizer()),
            ..NewDocument::default()
        },
        Some(Recognized::BankDocument(document)) => NewDocument {
            uploaded_name: file,
            sha256,
            filing: Some("read"),
            kind: Some("bank_document"),
            bank: Some(document.bank.name()),
            number: document.account.as_ref().map(|a| a.number.as_str()),
            iban: document.account.as_ref().and_then(|a| a.iban.as_deref()),
            date: Some(&document.date),
            document_type: Some(document.document_type),
            recognizer: Some(document.bank.recognizer()),
            ..NewDocument::default()
        },
        None => NewDocument {
            uploaded_name: file,
            sha256,
            ..NewDocument::default()
        },
    };
    archive::store(ledger, &path, bytes, &new).await?;
    let stored = sqlx::query_as::<_, Document>("SELECT * FROM document WHERE sha256 = ?")
        .bind(sha256)
        .fetch_one(ledger.pool())
        .await?;
    Ok(
        match stored.place(&crate::account_number::accounts(ledger).await?) {
            // A statement is imported as soon as it is filed (US-23).
            Place::Filed(filing) => match import::import_filed(ledger, &stored).await? {
                Some(Import::Imported(transactions)) => Outcome::Imported {
                    filing,
                    transactions,
                },
                Some(Import::NotImported(problem)) => Outcome::NotImported { filing, problem },
                Some(Import::Replaced(by)) => Outcome::Replaced { filing, by },
                Some(Import::NoImporter) | None => Outcome::Filed(filing),
            },
            Place::ToFile(read) => Outcome::ToFile(read),
        },
    )
}

/// Whether `bytes` are a PDF: its header within the first 1024 bytes, as
/// PDF readers look for it. DNB's online bank puts a bit of HTML before it
/// in many of its documents (US-21).
fn is_pdf(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|window| window == b"%PDF-")
}

/// What became of a file whose content hashes to `sha256`, if it is kept
/// already: the same bytes are the same document, whatever it is filed as
/// now, and a `statement` of the same account and period is the same
/// statement (US-18), filed or in the list to file (US-19). A bank document
/// is the same only as the same bytes (US-21).
async fn already_there(
    ledger: &Ledger,
    sha256: &[u8],
    statement: Option<&Statement>,
) -> anyhow::Result<Option<Outcome>> {
    let (iban, start, end) = match statement {
        Some(statement) => (
            Some(statement.iban.as_str()),
            statement.period.start.as_deref(),
            Some(statement.period.end.as_str()),
        ),
        None => (None, None, None),
    };
    let already = sqlx::query_as::<_, Document>(
        "SELECT * FROM document WHERE sha256 = ? \
            OR (iban = ? AND ifnull(period_start, '') = ifnull(?, '') AND period_end = ?) \
         ORDER BY sha256 = ? DESC LIMIT 1",
    )
    .bind(sha256)
    .bind(iban)
    .bind(start)
    .bind(end)
    .bind(sha256)
    .fetch_optional(ledger.pool())
    .await?;
    Ok(match already {
        Some(document) => Some(Outcome::AlreadyThere {
            file: document.uploaded_name.clone(),
            place: document.place(&crate::account_number::accounts(ledger).await?),
        }),
        None => None,
    })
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
            }]
        );
        assert_eq!(archive(&app).await.len(), 1);
        app.ledger.close().await.unwrap();
    }

    fn line(file: &str, outcome: Outcome) -> UploadLine {
        UploadLine {
            file: file.into(),
            outcome,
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
    async fn a_statement_already_there_is_named_and_not_stored_again() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        // The same statement as a file of its own, downloaded again: other
        // bytes, the same account and period.
        let again = changed("dnb-current", "Blaa Rock Cafe", "Blaa Rock Kafe");

        let lines = upload(
            &app,
            &[
                ("januar kopi.pdf", &sample("dnb-current")),
                ("januar igjen.pdf", &again),
            ],
        )
        .await;

        let already_there = |file: &str| UploadLine {
            file: file.into(),
            outcome: Outcome::AlreadyThere {
                place: Place::Filed(dnb_current()),
                file: "januar.pdf".into(),
            },
        };
        assert_eq!(
            lines,
            vec![
                already_there("januar kopi.pdf"),
                already_there("januar igjen.pdf")
            ]
        );
        assert_eq!(archive(&app).await, vec![archive_of_dnb_current()]);
        app.ledger.close().await.unwrap();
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
    async fn a_statement_of_the_same_account_with_another_period_is_filed_on_its_own() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("dkb gammel.pdf", &sample("dkb-old"))]).await;
        // DKB's statement 1/2023 again, as it would be with another period.
        let longer = changed("dkb-old", "bis 24.01.2023", "bis 26.01.2023");

        let lines = upload(&app, &[("dkb lenger.pdf", &longer)]).await;

        assert_eq!(
            lines[0].outcome,
            Outcome::Filed(filing("DKB", "DKB-Cash", "2022-12-31", "2023-01-26"))
        );
        assert_eq!(archive(&app).await.len(), 2);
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

    #[tokio::test]
    async fn a_bank_document_naming_an_account_the_ledger_does_not_have_waits_to_be_filed() {
        let app = app(&history(accounts())).await;

        let lines = upload(
            &app,
            &[
                ("fastrente.pdf", &document_sample("dnb-letter")),
                // A statement of a credit card: not yet recognized (US-79).
                ("visa.pdf", &document_sample("dkb-credit-card")),
            ],
        )
        .await;

        assert_eq!(
            lines,
            vec![
                line(
                    "fastrente.pdf",
                    Outcome::ToFile(Some(ReadDocument {
                        bank: "DNB".into(),
                        number: "1234.70.22223".into(),
                        kind: bank_document_of("2024-07-10", DocumentType::Letter),
                    }))
                ),
                line("visa.pdf", Outcome::ToFile(None)),
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_bank_document_is_already_there_only_as_the_same_bytes() {
        let app = app(&history(accounts())).await;
        upload(
            &app,
            &[("rente.pdf", &document_sample("dnb-interest-change"))],
        )
        .await;
        let mut other = document_sample("dnb-interest-change");
        let at = other.windows(4).position(|w| w == b"2,50").unwrap();
        other[at..at + 4].copy_from_slice(b"2,60");

        let lines = upload(
            &app,
            &[
                ("rente kopi.pdf", &document_sample("dnb-interest-change")),
                // Of the same bank, account, type and day, but another one.
                ("rente 2.pdf", &other),
            ],
        )
        .await;

        let kind = bank_document_of("2025-06-25", DocumentType::InterestChange);
        let filing = Filing {
            bank: "DNB".into(),
            account: Some("DNB Sparekonto Pluss".into()),
            kind,
        };
        assert_eq!(
            lines,
            vec![
                line(
                    "rente kopi.pdf",
                    Outcome::AlreadyThere {
                        place: Place::Filed(filing.clone()),
                        file: "rente.pdf".into(),
                    }
                ),
                line("rente 2.pdf", Outcome::Filed(filing)),
            ]
        );
        assert_eq!(
            archive(&app).await,
            vec![
                "DNB/12346011112/2025-06-25_interest_change-2.pdf".to_string(),
                "DNB/12346011112/2025-06-25_interest_change.pdf".into(),
            ]
        );
        app.ledger.close().await.unwrap();
    }
}
