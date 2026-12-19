//! Uploading statements (US-17): a batch of PDFs in one request, each
//! recognized (US-18) and filed in the statement archive under the account
//! with its number, or refused, with one line per file saying which.

use std::io::Write;

use axum::{
    Json,
    body::Bytes,
    extract::{Multipart, State},
    response::{IntoResponse, Response},
};
use my_money_types::{Filing, Outcome, Period, Refusal, UPLOAD_FIELD, Upload, UploadLine};
use sha2::{Digest, Sha256};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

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

/// Files one uploaded file, `bytes` named `file`, if it is a statement of an
/// account with its number and not in the archive yet.
async fn file_one(ledger: &Ledger, file: &str, bytes: Bytes) -> anyhow::Result<Outcome> {
    if !bytes.starts_with(b"%PDF-") {
        return Ok(Outcome::Refused(Refusal::NotPdf));
    }
    let sha256 = Sha256::digest(&bytes).to_vec();
    // The same bytes are the same document, whatever it is filed as now.
    let same_file = sqlx::query_as::<_, Document>("SELECT * FROM document WHERE sha256 = ?")
        .bind(&sha256)
        .fetch_optional(ledger.pool())
        .await?;
    if let Some(document) = same_file {
        return Ok(Outcome::AlreadyThere {
            file: document.uploaded_name.clone(),
            filing: document.filing(&accounts(ledger).await?),
        });
    }
    let pdf = bytes.clone();
    let Some(statement) = tokio::task::spawn_blocking(move || recognition::recognize(&pdf)).await?
    else {
        return Ok(Outcome::Refused(Refusal::NotRecognized));
    };
    let accounts = accounts(ledger).await?;
    let Some(account) = account_of(&accounts, &statement.number, &statement.iban) else {
        return Ok(Outcome::Refused(Refusal::NoAccount {
            bank: statement.bank.name().into(),
            number: statement.number,
        }));
    };

    // One file at a time: what is already there is looked up and the new one
    // filed without another upload between them.
    let _filing = ledger.filing().lock().await;
    let already = sqlx::query_as::<_, Document>(
        "SELECT * FROM document WHERE sha256 = ? \
            OR (iban = ? AND ifnull(period_start, '') = ifnull(?, '') AND period_end = ?) \
         ORDER BY sha256 = ? DESC LIMIT 1",
    )
    .bind(&sha256)
    .bind(&statement.iban)
    .bind(&statement.period.start)
    .bind(&statement.period.end)
    .bind(&sha256)
    .fetch_optional(ledger.pool())
    .await?;
    if let Some(document) = already {
        return Ok(Outcome::AlreadyThere {
            file: document.uploaded_name.clone(),
            filing: document.filing(&accounts),
        });
    }
    store(ledger, file, &bytes, &sha256, &statement).await?;
    Ok(Outcome::Filed(Filing {
        bank: statement.bank.name().into(),
        account: Some(account.name.clone()),
        number: statement.number,
        period: statement.period,
    }))
}

/// Puts the statement into the archive and records it there, both or
/// neither. The file is written whole beside the archive and only then moved
/// in, so it is never seen there cut short (US-8).
async fn store(
    ledger: &Ledger,
    file: &str,
    bytes: &[u8],
    sha256: &[u8],
    statement: &Statement,
) -> anyhow::Result<()> {
    let path = archive_path(statement);
    let target = ledger.archive_dir().join(&path);
    let folder = target.parent().expect("a path in the archive has a folder");
    let data_dir = ledger
        .archive_dir()
        .parent()
        .expect("the archive is in the data directory")
        .to_owned();
    let bytes = bytes.to_vec();
    let folder = folder.to_owned();
    let written = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        std::fs::create_dir_all(&folder)?;
        let mut written = tempfile::NamedTempFile::new_in(&data_dir)?;
        written.write_all(&bytes)?;
        written.as_file().sync_all()?;
        Ok(written)
    })
    .await??;

    let mut tx = ledger.pool().begin().await?;
    sqlx::query(
        "INSERT INTO document (path, sha256, uploaded_name, uploaded_at, kind, bank, number, \
                               iban, period_start, period_end) \
         VALUES (?, ?, ?, ?, 'statement', ?, ?, ?, ?, ?)",
    )
    .bind(&path)
    .bind(sha256)
    .bind(file)
    .bind(
        OffsetDateTime::now_utc()
            .replace_nanosecond(0)?
            .format(&Rfc3339)?,
    )
    .bind(statement.bank.name())
    .bind(&statement.number)
    .bind(&statement.iban)
    .bind(&statement.period.start)
    .bind(&statement.period.end)
    .execute(&mut *tx)
    .await?;
    let moved = target.clone();
    tokio::task::spawn_blocking(move || written.persist_noclobber(moved))
        .await?
        .map_err(|error| error.error)?;
    if let Err(error) = tx.commit().await {
        let _ = std::fs::remove_file(&target);
        return Err(error.into());
    }
    Ok(())
}

/// Where a statement goes in the archive: by bank and IBAN, named for its
/// period, or for its last day if it is the account's first.
fn archive_path(statement: &Statement) -> String {
    let Period { start, end } = &statement.period;
    let name = match start {
        Some(start) => format!("{start}_{end}.pdf"),
        None => format!("{end}.pdf"),
    };
    format!("{}/{}/{name}", statement.bank.name(), statement.iban)
}

/// A document in the archive, as recorded.
#[derive(sqlx::FromRow)]
struct Document {
    uploaded_name: String,
    bank: String,
    number: String,
    iban: String,
    period_start: Option<String>,
    period_end: String,
}

impl Document {
    /// Where it is filed: under the account with its number now, if any.
    fn filing(&self, accounts: &[Account]) -> Filing {
        Filing {
            bank: self.bank.clone(),
            account: account_of(accounts, &self.number, &self.iban).map(|a| a.name.clone()),
            number: self.number.clone(),
            period: Period {
                start: self.period_start.clone(),
                end: self.period_end.clone(),
            },
        }
    }
}

/// An account that has a number or an IBAN.
#[derive(sqlx::FromRow)]
struct Account {
    name: String,
    number: Option<String>,
    iban: Option<String>,
}

/// The ledger's accounts that have a number or an IBAN, in the order they
/// were made.
async fn accounts(ledger: &Ledger) -> sqlx::Result<Vec<Account>> {
    sqlx::query_as(
        "SELECT name, number, iban FROM account \
         WHERE number IS NOT NULL OR iban IS NOT NULL ORDER BY id",
    )
    .fetch_all(ledger.pool())
    .await
}

/// The account a statement printing `number` and `iban` belongs to.
fn account_of<'a>(accounts: &'a [Account], number: &str, iban: &str) -> Option<&'a Account> {
    accounts.iter().find(|account| {
        [&account.number, &account.iban]
            .into_iter()
            .flatten()
            .any(|own| has_number(own, number, iban))
    })
}

/// Whether an account's number, as KMyMoney has it, is that of a statement
/// printing `number` and `iban`: spaces and dots don't count, and an account
/// number matches the IBAN it is contained in (US-18).
fn has_number(account: &str, number: &str, iban: &str) -> bool {
    let plain = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_whitespace() && *c != '.')
            .collect::<String>()
            .to_uppercase()
    };
    let account = plain(account);
    if account.is_empty() {
        return false;
    }
    if account == plain(number) || account == plain(iban) {
        return true;
    }
    let iban = plain(iban);
    if !account.bytes().all(|b| b.is_ascii_digit()) || iban.len() < 5 {
        return false;
    }
    // The account number within the IBAN: a German one is the last ten
    // digits, after the bank's code; elsewhere, as in Norway, all after the
    // check digits.
    let contained = match &iban[..2] {
        "DE" if iban.len() == 22 => &iban[12..],
        _ => &iban[4..],
    };
    let significant = |digits: &str| digits.trim_start_matches('0').to_string();
    !significant(&account).is_empty() && significant(&account) == significant(contained)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Password;
    use crate::history::{Account, History};
    use crate::totp::{Secret, code_at, unix_now};
    use axum::{Router, body::Body, http::Request, http::StatusCode, http::header};
    use my_money_types::{Filing, Outcome, Period, Refusal, UploadLine};
    use tower::ServiceExt;

    const PASSWORD: &str = "correct horse battery staple";
    const BOUNDARY: &str = "----my-money-test-boundary";

    fn sample(name: &str) -> Vec<u8> {
        let path = format!(
            "{}/testdata/statements/{name}.pdf",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    fn account(name: &str, bank: &str, number: Option<&str>) -> Account {
        Account {
            name: name.into(),
            currency: "NOK".into(),
            bank: Some(bank.into()),
            closed: false,
            depot: false,
            loan: false,
            number: number.map(Into::into),
            iban: None,
        }
    }

    /// The owner's accounts as the samples know them: the DNB current
    /// account by its number, N26 by its IBAN alone, DKB by its account
    /// number, though its IBAN is a wrong one.
    fn accounts() -> Vec<Account> {
        vec![
            account("DNB brukskonto", "DNB", Some("1234.56.78903")),
            account("DNB Sparekonto Pluss", "DNB", Some("1234 60 11112")),
            Account {
                iban: Some("DE11 1001 1001 2600 0000 01".into()),
                ..account("N26 Konto", "N26", None)
            },
            Account {
                iban: Some("DE00120300009999999999".into()),
                ..account("DKB-Cash", "DKB", Some("1012345678"))
            },
            account("Bargeld", "DNB", None),
        ]
    }

    fn history(accounts: Vec<Account>) -> History {
        History {
            accounts,
            ..History::default()
        }
    }

    struct App {
        router: Router,
        session: String,
        ledger: Ledger,
        data: tempfile::TempDir,
    }

    /// The app over a ledger holding `history`, and a session that opens it.
    async fn app(history: &History) -> App {
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        crate::conversion::put(&ledger, history).await.unwrap();
        let auth = crate::auth::Auth::new(ledger.clone(), Password::new(PASSWORD.into()).unwrap())
            .with_failure_delay(std::time::Duration::ZERO);
        let router = crate::http::router(
            ledger.clone(),
            auth,
            crate::versions::Versions::unversioned(),
            data.path().join("spa"),
        );
        let session = session(&router).await;
        App {
            router,
            session,
            ledger,
            data,
        }
    }

    async fn send(router: &Router, request: Request<Body>) -> Response {
        router.clone().oneshot(request).await.unwrap()
    }

    async fn text(response: Response) -> String {
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    /// Logs in and sets up the second factor, as the owner did once.
    async fn session(router: &Router) -> String {
        let form = |path: &str, body: String, cookie: Option<&str>| {
            let mut request = Request::post(path)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
            if let Some(cookie) = cookie {
                request = request.header(header::COOKIE, cookie);
            }
            request.body(Body::from(body)).unwrap()
        };
        let password = format!("password={}", PASSWORD.replace(' ', "+"));
        let response = send(router, form("/login", password, None)).await;
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        let session = set_cookie.split(';').next().unwrap().to_string();
        let setup = Request::get("/second-factor")
            .header(header::COOKIE, &session)
            .body(Body::empty())
            .unwrap();
        let page = text(send(router, setup).await).await;
        let (_, rest) = page.split_once(r#"<code id="secret">"#).unwrap();
        let secret = Secret::from_base32(rest.split_once("</code>").unwrap().0).unwrap();
        let code = format!("code={}", code_at(&secret, unix_now()));
        send(router, form("/second-factor", code, Some(&session))).await;
        session
    }

    /// Uploads `files`, each a name and its bytes, in one batch.
    async fn upload_files(app: &App, files: &[(&str, &[u8])]) -> Response {
        let mut body = Vec::new();
        for (name, bytes) in files {
            body.extend_from_slice(
                format!(
                    "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; \
                     filename=\"{name}\"\r\nContent-Type: application/pdf\r\n\r\n"
                )
                .as_bytes(),
            );
            body.extend_from_slice(bytes);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
        let request = Request::post(my_money_types::STATEMENTS_PATH)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .header(header::COOKIE, &app.session)
            .body(Body::from(body))
            .unwrap();
        send(&app.router, request).await
    }

    /// Uploads `files` and gives the line of each.
    async fn upload(app: &App, files: &[(&str, &[u8])]) -> Vec<UploadLine> {
        let response = upload_files(app, files).await;
        assert_eq!(response.status(), StatusCode::OK);
        let upload: Upload = serde_json::from_str(&text(response).await).unwrap();
        upload.lines
    }

    fn filing(bank: &str, account: &str, number: &str, start: &str, end: &str) -> Filing {
        Filing {
            bank: bank.into(),
            account: Some(account.into()),
            number: number.into(),
            period: Period {
                start: Some(start.into()),
                end: end.into(),
            },
        }
    }

    fn dnb_current() -> Filing {
        filing(
            "DNB",
            "DNB brukskonto",
            "1234.56.78903",
            "2025-01-01",
            "2025-01-31",
        )
    }

    /// The files in the statement archive, as the backup lists them.
    async fn archive(app: &App) -> Vec<String> {
        let request = Request::get(crate::backup::DOCUMENTS_PATH)
            .header(header::COOKIE, &app.session)
            .body(Body::empty())
            .unwrap();
        let listed: Vec<serde_json::Value> =
            serde_json::from_str(&text(send(&app.router, request).await).await).unwrap();
        listed
            .iter()
            .map(|document| document["path"].as_str().unwrap().to_string())
            .collect()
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

    fn refused(file: &str, refusal: Refusal) -> UploadLine {
        UploadLine {
            file: file.into(),
            outcome: Outcome::Refused(refusal),
        }
    }

    #[tokio::test]
    async fn a_refused_file_says_why_leaves_nothing_behind_and_stops_no_other() {
        let letter = std::fs::read(format!(
            "{}/testdata/documents/letter.pdf",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        // The DKB account without its number, as before the owner adds it.
        let mut without_dkb = accounts();
        without_dkb[3].number = None;
        let app = app(&history(without_dkb)).await;

        let lines = upload(
            &app,
            &[
                ("notes.txt", b"not a PDF"),
                ("brev.pdf", &letter),
                ("dkb.pdf", &sample("dkb-new")),
                ("januar.pdf", &sample("dnb-current")),
            ],
        )
        .await;

        assert_eq!(
            lines,
            vec![
                refused("notes.txt", Refusal::NotPdf),
                refused("brev.pdf", Refusal::NotRecognized),
                refused(
                    "dkb.pdf",
                    Refusal::NoAccount {
                        bank: "DKB".into(),
                        number: "1012345678".into(),
                    }
                ),
                UploadLine {
                    file: "januar.pdf".into(),
                    outcome: Outcome::Filed(dnb_current()),
                },
            ]
        );
        assert_eq!(archive(&app).await, vec![archive_of_dnb_current()]);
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

    /// The sample `name`, with `from` put in place of `to` in its text: the
    /// same statement, changed where it says what it is. The samples keep
    /// their text uncompressed, so the bytes stay where they were.
    fn changed(name: &str, from: &str, to: &str) -> Vec<u8> {
        assert_eq!(from.len(), to.len());
        let mut bytes = sample(name);
        let at = bytes
            .windows(from.len())
            .position(|window| window == from.as_bytes())
            .unwrap_or_else(|| panic!("{from} is not in {name}"));
        bytes[at..at + from.len()].copy_from_slice(to.as_bytes());
        bytes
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
                filing: dnb_current(),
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
    async fn the_same_file_again_is_already_there_even_once_its_account_lost_its_number() {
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
                filing: Filing {
                    account: None,
                    ..dnb_current()
                },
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
            Outcome::Filed(filing(
                "DKB",
                "DKB-Cash",
                "1012345678",
                "2022-12-31",
                "2023-01-26"
            ))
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

    #[test]
    fn an_account_number_matches_the_iban_it_is_contained_in_and_no_other() {
        let statement = ("1003088091", "DE81120300001003088091");
        assert!(has_number("1003088091", statement.0, statement.1));
        assert!(has_number(
            "DE81 1203 0000 1003 0880 91",
            statement.0,
            statement.1
        ));
        assert!(has_number(
            "1226.56.04461",
            "NO9112265604461",
            "NO9112265604461"
        ));
        assert!(!has_number("1003088092", statement.0, statement.1));
        assert!(!has_number(
            "3088091",
            "DE81120300001003088091",
            "DE81120300001003088091"
        ));
        assert!(!has_number(
            "DE81120300001003088092",
            statement.0,
            statement.1
        ));
        assert!(!has_number("", statement.0, statement.1));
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
                filing: Filing {
                    account: Some("DNB Pluss brukskonto".into()),
                    ..dnb_current()
                },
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

        assert_eq!(lines, vec![refused("tung.bin", Refusal::NotPdf)]);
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
    /// another file of the same statement; none is refused.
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
        for pdf in &pdfs {
            let name = pdf.file_name().unwrap().to_string_lossy().to_string();
            let line = upload(&app, &[(&name, &std::fs::read(pdf).unwrap())]).await;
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
            }
        }
        for (account, count) in &filed {
            println!("{count:4} filed under {account}");
        }
        println!("{already_there:4} already there; {} refused", refused.len());
        assert_eq!(refused, Vec::<String>::new());
        assert_eq!(filed.values().sum::<usize>() + already_there, pdfs.len());
        app.ledger.close().await.unwrap();
    }
}
