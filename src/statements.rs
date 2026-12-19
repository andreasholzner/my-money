//! Uploading statements (US-17): a batch of PDFs in one request, each
//! recognized (US-18) and filed in the statement archive under the account
//! with its number, or kept in the list to file (US-19), with one line per
//! file saying which.

use axum::{
    Json,
    body::Bytes,
    extract::{Multipart, State},
    response::{IntoResponse, Response},
};
use my_money_types::{Outcome, Place, Refusal, UPLOAD_FIELD, Upload, UploadLine};
use sha2::{Digest, Sha256};

use crate::archive::{self, Document, NewDocument};
use crate::ledger::Ledger;
use crate::recognition::{self, Statement};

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
/// under the account with its number, or into the list to file if no
/// account has it; anything else into the list to file (US-19). Unless it is
/// kept already.
async fn file_one(ledger: &Ledger, file: &str, bytes: Bytes) -> anyhow::Result<Outcome> {
    if !bytes.starts_with(b"%PDF-") {
        return Ok(Outcome::Refused(Refusal::NotPdf));
    }
    let sha256 = Sha256::digest(&bytes).to_vec();
    if let Some(outcome) = already_there(ledger, &sha256, None).await? {
        return Ok(outcome);
    }
    let pdf = bytes.clone();
    let statement = tokio::task::spawn_blocking(move || recognition::recognize(&pdf)).await?;

    // One file at a time: what is already there is looked up and the new one
    // filed without another upload between them.
    let _filing = ledger.filing().lock().await;
    if let Some(outcome) = already_there(ledger, &sha256, statement.as_ref()).await? {
        return Ok(outcome);
    }
    let path = match &statement {
        Some(statement) => {
            archive::statement_path(statement.bank.name(), &statement.iban, &statement.period)
        }
        None => archive::to_file_path(&sha256),
    };
    // A document filed by hand may be at that place already.
    let path = archive::free_path(ledger, &path).await?;
    let new = match &statement {
        Some(statement) => NewDocument {
            uploaded_name: file,
            sha256: &sha256,
            filing: Some("read"),
            kind: Some("statement"),
            bank: Some(statement.bank.name()),
            number: Some(&statement.number),
            iban: Some(&statement.iban),
            period: Some(&statement.period),
        },
        None => NewDocument {
            uploaded_name: file,
            sha256: &sha256,
            ..NewDocument::default()
        },
    };
    archive::store(ledger, &path, &bytes, &new).await?;
    let stored = sqlx::query_as::<_, Document>("SELECT * FROM document WHERE sha256 = ?")
        .bind(&sha256)
        .fetch_one(ledger.pool())
        .await?;
    Ok(match stored.place(&archive::accounts(ledger).await?) {
        Place::Filed(filing) => Outcome::Filed(filing),
        Place::ToFile(read) => Outcome::ToFile(read),
    })
}

/// What became of a file whose content hashes to `sha256`, if it is kept
/// already: the same bytes are the same document, whatever it is filed as
/// now, and a `statement` of the same account and period is the same
/// statement (US-18), filed or in the list to file (US-19).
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
            place: document.place(&archive::accounts(ledger).await?),
        }),
        None => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::{upload, *};
    use my_money_types::{
        Filing, Kind, Outcome, Period, Place, ReadStatement, Refusal, UploadLine,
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
                outcome: Outcome::Filed(dnb_current()),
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
                    Outcome::ToFile(Some(ReadStatement {
                        bank: "DKB".into(),
                        number: "1012345678".into(),
                        period: period("2023-07-05", "2023-10-04"),
                    }))
                ),
                line("januar.pdf", Outcome::Filed(dnb_current())),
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
                place: Place::ToFile(Some(ReadStatement {
                    bank: "DNB".into(),
                    number: "1234.56.78903".into(),
                    period: period("2025-01-01", "2025-01-31"),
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
                Outcome::Filed(filing) => filing.account.as_deref().unwrap(),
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
        // The current account's statements of 50 months, each its own period.
        let months: Vec<(String, Vec<u8>)> = (0..50)
            .map(|month| {
                let (year, month) = (2025 + month / 12, month % 12 + 1);
                let statement = changed(
                    "dnb-current",
                    "Ny saldo per 31.01.2025",
                    &format!("Ny saldo per 28.{month:02}.{year}"),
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
                .all(|line| matches!(line.outcome, Outcome::Filed(_))),
            "{lines:?}"
        );
        assert_eq!(archive(&app).await.len(), 50);
        app.ledger.close().await.unwrap();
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

    /// Every PDF in `folder` and below.
    fn pdfs_in(folder: &std::path::Path, pdfs: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pdfs_in(&path, pdfs);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            {
                pdfs.push(path);
            }
        }
    }

    /// US-18 on the owner's real statements, which never go into the repo:
    /// run on the notebook, with the folders of DNB's, N26's and DKB's
    /// statements in `MY_MONEY_STATEMENTS` (separated by `:`), and the
    /// accounts converted from the KMyMoney file and the category mapping in
    /// `MY_MONEY_KMYMONEY` and `MY_MONEY_MAPPING`:
    ///
    /// ```text
    /// MY_MONEY_STATEMENTS=… MY_MONEY_KMYMONEY=… MY_MONEY_MAPPING=… \
    ///     cargo test --lib real_statements -- --ignored --nocapture
    /// ```
    ///
    /// Every statement is filed under an account, or is already there as
    /// another file of the same statement; none is refused or left to file,
    /// and of each the opening balance is read (US-19). How to run it is in
    /// `docs/deployment.md`, "The check on the real statements".
    #[tokio::test]
    #[ignore = "needs the owner's real statements and KMyMoney file"]
    async fn real_statements_are_each_filed_under_an_account() {
        let var =
            |name: &str| std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set"));
        let file =
            crate::kmymoney::File::read(std::path::Path::new(&var("MY_MONEY_KMYMONEY"))).unwrap();
        let mapping = crate::mapping::Mapping::parse(
            &std::fs::read_to_string(var("MY_MONEY_MAPPING")).unwrap(),
        )
        .unwrap();
        let converted = crate::convert::convert(&file, &mapping).unwrap().history;
        let app = app(&history(converted.accounts)).await;
        let mut pdfs = Vec::new();
        for folder in std::env::split_paths(&var("MY_MONEY_STATEMENTS")) {
            pdfs_in(&folder, &mut pdfs);
        }
        pdfs.sort();

        let mut refused = Vec::new();
        let mut filed: std::collections::BTreeMap<String, usize> = Default::default();
        let mut already_there = 0;
        let mut no_opening = Vec::new();
        for pdf in &pdfs {
            let name = pdf.file_name().unwrap().to_string_lossy().to_string();
            let bytes = std::fs::read(pdf).unwrap();
            // What a new account made from it would start at (US-19).
            if recognition::recognize(&bytes).is_some_and(|s| s.opening.is_none()) {
                no_opening.push(pdf.display().to_string());
            }
            let line = upload(&app, &[(&name, &bytes)]).await;
            match &line[0].outcome {
                Outcome::Filed(filing) => {
                    *filed.entry(filing.account.clone().unwrap()).or_default() += 1;
                }
                Outcome::AlreadyThere { file, .. } => {
                    already_there += 1;
                    println!("{name}: already there as {file}");
                }
                Outcome::Refused(refusal) => {
                    refused.push(format!("{}: {refusal:?}", pdf.display()))
                }
                Outcome::ToFile(read) => {
                    refused.push(format!("{}: to file, read as {read:?}", pdf.display()))
                }
            }
        }
        for (account, count) in &filed {
            println!("{count:4} filed under {account}");
        }
        println!(
            "{already_there:4} already there; {} not filed",
            refused.len()
        );
        assert_eq!(refused, Vec::<String>::new());
        assert_eq!(no_opening, Vec::<String>::new());
        assert_eq!(filed.values().sum::<usize>() + already_there, pdfs.len());
        app.ledger.close().await.unwrap();
    }
}
