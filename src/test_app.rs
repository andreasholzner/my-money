//! The app over a ledger of its own, as the HTTP tests drive it: logged in
//! with the second factor set up, with the owner's accounts as the sample
//! statements know them, and statements uploaded as the SPA sends them.

use axum::{Router, body::Body, http::Request, http::StatusCode, http::header, response::Response};
use my_money_types::{Upload, UploadLine};
use serde::de::DeserializeOwned;
use tower::ServiceExt;

use crate::config::Password;
use crate::history::{Account, History};
use crate::ledger::Ledger;
use crate::totp::{Secret, code_at, unix_now};

pub const PASSWORD: &str = "correct horse battery staple";
const BOUNDARY: &str = "----my-money-test-boundary";

/// The sample statement `name` of `testdata/statements`.
pub fn sample(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/testdata/statements/{name}.pdf",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The sample bank document `name` of `testdata/documents` (US-21).
pub fn document_sample(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/testdata/documents/{name}.pdf",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// An open account in NOK at `bank`, with `number` and no IBAN.
pub fn account(name: &str, bank: &str, number: Option<&str>) -> Account {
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
pub fn accounts() -> Vec<Account> {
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

/// The owner's BHW Dispo maXX, by the contract number the BHW samples
/// print, and the IBAN the N26 sample pays it to; in the currency of the
/// other accounts, as transfers between currencies are refused while its
/// statements are not imported (US-80).
pub fn bhw() -> Account {
    Account {
        iban: Some("DE55254102001234567890".into()),
        ..account("BHW Dispo maXX", "BHW", Some("1234567801"))
    }
}

/// The owner's accounts and BHW Dispo maXX, with KMyMoney's balance of
/// `balance` on it on 31.12.2024.
pub fn history_with_bhw(balance: i64) -> History {
    let mut accounts = accounts();
    accounts.push(bhw());
    History {
        transactions: vec![crate::history::Transaction {
            date: "2024-12-31".into(),
            payee: None,
            legs: vec![crate::history::Leg {
                account: accounts.len() - 1,
                amount: balance,
                statement_text: None,
            }],
            splits: vec![],
            trades: vec![],
            opening: false,
        }],
        ..history(accounts)
    }
}

/// A history of nothing but `accounts`.
pub fn history(accounts: Vec<Account>) -> History {
    History {
        accounts,
        ..History::default()
    }
}

/// The app, with the session that opens it, over its own ledger.
pub struct App {
    pub router: Router,
    pub session: String,
    pub ledger: Ledger,
    /// The data directory, removed when the test ends.
    pub data: tempfile::TempDir,
}

/// The app over a ledger holding `history`, and a session that opens it.
pub async fn app(history: &History) -> App {
    app_with_rates(
        history,
        crate::exchange_rate::ExchangeRates::without_source(),
    )
    .await
}

/// [`app`], fetching the exchange rates it does not keep through
/// `exchange_rates`.
pub async fn app_with_rates(
    history: &History,
    exchange_rates: crate::exchange_rate::ExchangeRates,
) -> App {
    app_with_sources(
        history,
        exchange_rates,
        crate::online_price::OnlinePrices::without_source(),
    )
    .await
}

/// [`app`], fetching the prices of securities it does not keep through
/// `online_prices` (US-59).
pub async fn app_with_prices(
    history: &History,
    online_prices: crate::online_price::OnlinePrices,
) -> App {
    app_with_sources(
        history,
        crate::exchange_rate::ExchangeRates::without_source(),
        online_prices,
    )
    .await
}

async fn app_with_sources(
    history: &History,
    exchange_rates: crate::exchange_rate::ExchangeRates,
    online_prices: crate::online_price::OnlinePrices,
) -> App {
    let data = tempfile::tempdir().unwrap();
    let ledger = Ledger::open(data.path())
        .await
        .unwrap()
        .with_exchange_rates(exchange_rates)
        .with_online_prices(online_prices);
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

/// What the app answers `request`.
pub async fn send(router: &Router, request: Request<Body>) -> Response {
    router.clone().oneshot(request).await.unwrap()
}

/// The body of `response`, as text.
pub async fn text(response: Response) -> String {
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

/// Logs in and sets up the second factor, as the owner did once.
async fn session(router: &Router) -> String {
    let form = |path: &str, body: String, cookie: Option<&str>| {
        let mut request =
            Request::post(path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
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
pub async fn upload_files(app: &App, files: &[(&str, &[u8])]) -> Response {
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
pub async fn upload(app: &App, files: &[(&str, &[u8])]) -> Vec<UploadLine> {
    let response = upload_files(app, files).await;
    assert_eq!(response.status(), StatusCode::OK);
    let upload: Upload = serde_json::from_str(&text(response).await).unwrap();
    upload.lines
}

/// A bank document of DNB's, a change of interest: a PDF the app does not
/// recognize.
pub fn bank_document() -> Vec<u8> {
    std::fs::read(format!(
        "{}/testdata/documents/letter.pdf",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// The bank document, with `n` put in its text: another one.
pub fn another_bank_document(n: u8) -> Vec<u8> {
    let mut bytes = bank_document();
    let at = bytes.windows(10).position(|w| w == b"Renteendri").unwrap();
    bytes[at] = b'0' + n;
    bytes
}

/// The id of the document kept with the bytes `of`.
pub async fn id_of(app: &App, of: &[u8]) -> i64 {
    let sha256 = <sha2::Sha256 as sha2::Digest>::digest(of).to_vec();
    crate::archive::with_hash(&app.ledger, &sha256)
        .await
        .unwrap()
        .expect("kept")
        .document
        .id
}

/// Files the statement waiting with the bytes `of` under the accounts
/// proposed for it (US-92), the new account changed by `edit` first, as
/// the owner may; the answer's status and body.
pub async fn file_as_proposed(
    app: &App,
    of: &[u8],
    edit: impl FnOnce(&mut my_money_types::NewAccountDetails),
) -> (StatusCode, String) {
    let id = id_of(app, of).await;
    let list: my_money_types::ToFile = get_json(app, my_money_types::TO_FILE_PATH).await;
    let proposed = list
        .documents
        .into_iter()
        .find(|document| document.id == id)
        .and_then(|document| document.proposed)
        .expect("accounts proposed");
    let new = |proposed: my_money_types::Proposed| match proposed {
        my_money_types::Proposed::New(details) => Some(details),
        my_money_types::Proposed::Existing { .. } => None,
    };
    let mut account = new(proposed.account);
    if let Some(account) = &mut account {
        edit(account);
    }
    let how = my_money_types::FileAs::NewAccount {
        account,
        depot: proposed.depot.and_then(new),
    };
    let response = request(
        app,
        "POST",
        &my_money_types::filing_path(id),
        Some(&serde_json::to_value(how).unwrap()),
    )
    .await;
    (response.status(), text(response).await)
}

/// The sample `name`, with `to` put in place of `from` in its text: the
/// same statement, changed where it says what it is. The samples keep
/// their text uncompressed, so the bytes stay where they were.
pub fn changed(name: &str, from: &str, to: &str) -> Vec<u8> {
    changed_all(name, &[(from, to)])
}

/// The sample `name`, with each `(from, to)` put in its text in turn, each
/// in place of the first `from`, as [`changed`] does.
pub fn changed_all(name: &str, changes: &[(&str, &str)]) -> Vec<u8> {
    let mut bytes = sample(name);
    for (from, to) in changes {
        assert_eq!(from.len(), to.len());
        let at = bytes
            .windows(from.len())
            .position(|window| window == from.as_bytes())
            .unwrap_or_else(|| panic!("{from} is not in {name}"));
        bytes[at..at + from.len()].copy_from_slice(to.as_bytes());
    }
    bytes
}

/// The files in the statement archive, as the backup lists them.
pub async fn archive(app: &App) -> Vec<String> {
    let listed: Vec<serde_json::Value> = get_json(app, crate::backup::DOCUMENTS_PATH).await;
    listed
        .iter()
        .map(|document| document["path"].as_str().unwrap().to_string())
        .collect()
}

/// A `method` request to `path` with the session, and `json` as its body if
/// given.
pub async fn request(
    app: &App,
    method: &str,
    path: &str,
    json: Option<&serde_json::Value>,
) -> Response {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::COOKIE, &app.session);
    let body = match json {
        Some(json) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(json.to_string())
        }
        None => Body::empty(),
    };
    send(&app.router, request.body(body).unwrap()).await
}

/// What a `GET` of `path` answers, which must succeed.
pub async fn get_json<T: DeserializeOwned>(app: &App, path: &str) -> T {
    let response = request(app, "GET", path, None).await;
    assert_eq!(response.status(), StatusCode::OK, "GET {path}");
    serde_json::from_str(&text(response).await).unwrap()
}

/// Sends KMyMoney's pairs (US-29) as the check command does, with an API
/// key.
pub async fn send_pairs(app: &App, pairs: Vec<crate::kmymoney_pairs::Pair>) {
    let auth = crate::auth::Auth::new(app.ledger.clone(), Password::new("x".into()).unwrap());
    let key = auth.make_api_key().await.unwrap().as_str().to_string();
    let request = Request::post(crate::kmymoney_pairs::PATH)
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&crate::kmymoney_pairs::Pairs { pairs }).unwrap(),
        ))
        .unwrap();
    let response = send(&app.router, request).await;
    assert_eq!(response.status(), StatusCode::OK);
}

/// Gives the transaction of the leg `leg` the category of the German name
/// `name_de`, as the owner does (US-41), which must succeed.
pub async fn set_category(app: &App, leg: i64, name_de: &str) {
    let category: i64 = sqlx::query_scalar("SELECT id FROM category WHERE name_de = ?")
        .bind(name_de)
        .fetch_one(app.ledger.pool())
        .await
        .unwrap();
    let body = serde_json::json!({ "category_id": category });
    let response = request(app, "PUT", &my_money_types::category_path(leg), Some(&body)).await;
    assert_eq!(response.status(), StatusCode::OK, "categorizing {leg}");
}

/// Joins the imported legs of the amounts `a` and `b` into one transfer, as
/// the owner does (US-47), which must succeed.
pub async fn join(app: &App, a: i64, b: i64) {
    let leg = async |amount: i64| -> i64 {
        sqlx::query_scalar("SELECT id FROM leg WHERE amount = ? AND source = 'statement'")
            .bind(amount)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap()
    };
    let (a, b) = (leg(a).await, leg(b).await);
    let other = serde_json::json!({ "other": b });
    let response = request(app, "POST", &my_money_types::transfer_path(a), Some(&other)).await;
    assert_eq!(
        response.status(),
        StatusCode::NO_CONTENT,
        "joining {a} and {b}"
    );
}

/// A zip holding `files`, deflated as banks pack them; a name ending in
/// `/` is a folder.
pub fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in files {
        if name.ends_with('/') {
            zip.add_directory(*name, options).unwrap();
        } else {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
    }
    zip.finish().unwrap().into_inner()
}
