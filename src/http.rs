//! The HTTP routes: the single-page app (ADR-0006) and its JSON API, and
//! the pages the server still renders itself: the login screen (US-2), the
//! second factor's setup (US-3, US-4), logging out everywhere (US-5), what the
//! phone needs to add the app to its home screen (US-6), switching between
//! German and Norwegian (US-7) and the API key shown once it is made (US-8).

use axum::http::HeaderValue;
use axum::{
    Form, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::FormRejection},
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post, put},
};
use my_money_types::Settings;
use serde::Deserialize;
use time::format_description::well_known::Rfc3339;
use tower_http::{services::ServeDir, set_header::SetResponseHeader};

use std::path::PathBuf;

use crate::account_number;
use crate::accounts;
use crate::auth::{self, Auth};
use crate::backup;
use crate::conversion;
use crate::filed;
use crate::import;
use crate::kmymoney_pairs;
use crate::language::Language;
use crate::ledger::Ledger;
use crate::recovery::RecoveryCode;
use crate::statements;
use crate::things_to_do::{self, Reminders};
use crate::to_file;
use crate::totp::Secret;
use crate::versions::Versions;

/// Every route, behind the login's gate (US-2). The backup's routes (US-8)
/// and the conversion's (US-13) have no page: they are for the owner's
/// programs on the notebook.
pub fn router(ledger: Ledger, auth: Auth, versions: Versions, spa_dir: PathBuf) -> Router {
    Router::new()
        .route(my_money_types::DEVICE_PATH, get(accounts::device))
        .route(my_money_types::OVERVIEW_PATH, get(accounts::overview))
        .route(
            my_money_types::SECURITIES_PATH,
            get(crate::securities::table),
        )
        .route(
            my_money_types::SECURITIES_GRAPH_PATH,
            get(crate::securities::graph),
        )
        .route(
            my_money_types::SECURITY_ROUTE,
            get(crate::security_page::page),
        )
        .route(
            my_money_types::ENTERED_PRICE_ROUTE,
            put(crate::security_page::enter).delete(crate::security_page::remove),
        )
        .route(
            my_money_types::SPENDING_REPORT_PATH,
            get(crate::report::spending),
        )
        .route(
            my_money_types::REPORT_TRANSACTIONS_PATH,
            get(crate::report::transactions),
        )
        .route(my_money_types::TRENDS_PATH, get(crate::report::trends))
        .route(
            my_money_types::TREND_CHOICE_PATH,
            put(crate::report::choose_trends),
        )
        .route(
            my_money_types::REPORTING_CURRENCY_PATH,
            put(crate::reporting_currency::switch),
        )
        .route(
            my_money_types::WITHOUT_STATEMENTS_ROUTE,
            put(crate::without_statements::mark),
        )
        .route(
            my_money_types::CLOSING_ROUTE,
            put(crate::without_statements::close),
        )
        .route(
            my_money_types::RESULT_CATEGORY_PATH,
            put(crate::without_statements::choose_category),
        )
        .route(
            my_money_types::TRANSACTIONS_ROUTE,
            get(accounts::transactions),
        )
        .route(
            my_money_types::ACCOUNT_NUMBER_ROUTE,
            put(account_number::correct),
        )
        .route(
            my_money_types::ACCOUNT_NAME_ROUTE,
            put(crate::account_page::rename),
        )
        .route(
            my_money_types::ACCOUNT_DEPOT_ROUTE,
            put(crate::account_page::choose_depot),
        )
        .route(backup::LEDGER_PATH, get(backup::ledger_snapshot))
        .route(backup::BEANCOUNT_PATH, get(backup::beancount))
        .route(backup::DOCUMENTS_PATH, get(backup::documents))
        .route(backup::DOCUMENT_ROUTE, get(backup::document))
        .route(backup::CONFIRMED_PATH, post(backup::confirm))
        .route(
            my_money_types::STATEMENTS_PATH,
            post(statements::upload).layer(DefaultBodyLimit::max(statements::BODY_LIMIT)),
        )
        .route(my_money_types::TO_FILE_PATH, get(to_file::list))
        .route(my_money_types::FILING_MANY_PATH, post(to_file::file_many))
        .route(my_money_types::ARCHIVE_PATH, get(filed::list))
        .route(my_money_types::NOT_IMPORTED_PATH, get(import::not_imported))
        .route(my_money_types::MISSING_PATH, get(crate::missing::list))
        .route(my_money_types::FLAGGED_PATH, get(import::list_flagged))
        .route(
            my_money_types::READ_AGAIN_PATH,
            get(import::read_again_pending).post(import::read_again),
        )
        .route(
            my_money_types::DOCUMENT_ROUTE,
            get(filed::document).delete(to_file::delete),
        )
        .route(my_money_types::DOCUMENT_PDF_ROUTE, get(to_file::pdf))
        .route(
            my_money_types::ACCEPTED_ROUTE,
            put(import::accept).delete(import::take_back),
        )
        .route(
            my_money_types::FILING_ROUTE,
            post(to_file::file).delete(to_file::unfile),
        )
        .route(
            conversion::PATH,
            post(conversion::replace).layer(DefaultBodyLimit::max(conversion::BODY_LIMIT)),
        )
        .route(kmymoney_pairs::PATH, post(kmymoney_pairs::take))
        .route(my_money_types::PAYEES_PATH, get(crate::payee::list))
        .route(my_money_types::PAYEE_ROUTE, put(crate::payee::choose))
        .route(
            my_money_types::PAYEE_LIST_PATH,
            get(crate::payee::with_transactions),
        )
        .route(my_money_types::PAYEE_NAME_ROUTE, put(crate::payee::rename))
        .route(my_money_types::PAYEE_MERGE_ROUTE, post(crate::payee::merge))
        .route(
            my_money_types::PAYEE_GENERIC_ROUTE,
            put(crate::payee::mark_generic),
        )
        .route(
            my_money_types::CATEGORY_ROUTE,
            get(crate::category::choices).put(crate::category::choose),
        )
        .route(
            my_money_types::CATEGORIES_PATH,
            get(crate::categories::list).post(crate::categories::create),
        )
        .route(
            my_money_types::CATEGORY_TREE_ROUTE,
            put(crate::categories::change).delete(crate::categories::delete),
        )
        .route(
            my_money_types::CATEGORY_MERGE_ROUTE,
            post(crate::categories::merge),
        )
        .route(
            my_money_types::SPLIT_ROUTE,
            put(crate::split::split).delete(crate::split::undo),
        )
        .route(my_money_types::REVIEW_PATH, get(crate::review::list))
        .route(
            my_money_types::PROPOSED_TRANSFERS_PATH,
            get(crate::transfer::review::list),
        )
        .route(
            my_money_types::OPEN_TRANSFERS_PATH,
            get(crate::transfer::open::list),
        )
        .route(
            my_money_types::TRANSFER_ROUTE,
            post(crate::transfer::review::join).delete(crate::transfer::review::undo),
        )
        .route(
            my_money_types::NOT_TRANSFER_ROUTE,
            post(crate::transfer::review::reject),
        )
        .route(
            my_money_types::TRANSFER_TO_ROUTE,
            put(crate::transfer::review::set_to),
        )
        .route(
            my_money_types::TRANSFER_CANDIDATES_ROUTE,
            get(crate::transfer::review::candidates),
        )
        .route(
            my_money_types::REVIEW_CONFIRMED_PATH,
            post(crate::review::confirm),
        )
        .with_state(ledger.clone())
        // Made with the router, so a dismissed line is held for as long as
        // this run of the server.
        .route(my_money_types::THINGS_TO_DO_PATH, get(things_to_do::list))
        .route(my_money_types::DISMISS_ROUTE, post(things_to_do::dismiss))
        .with_state(Reminders::new(ledger, versions.clone()))
        .route(my_money_types::SETTINGS_PATH, get(settings))
        .with_state((auth.clone(), versions))
        .route(auth::LOGIN_PATH, get(login_screen).post(log_in))
        .route(auth::SETUP_PATH, get(setup_screen).post(set_up))
        .route(auth::LOG_OUT_EVERYWHERE_PATH, post(log_out_everywhere))
        .route(auth::API_KEY_PATH, post(make_api_key))
        .with_state(auth.clone())
        .route(auth::LANGUAGE_PATH, post(switch_language))
        .route(auth::MANIFEST_PATH, get(manifest))
        .route(auth::ICON_192_PATH, get(|| png(ICON_192)))
        .route(auth::ICON_512_PATH, get(|| png(ICON_512)))
        .route(auth::APPLE_TOUCH_ICON_PATH, get(|| png(APPLE_TOUCH_ICON)))
        // The single-page app at each of its screens' paths, so a reload or
        // the home screen opens the same screen; its content-hashed files
        // under `assets/`.
        .route("/", get(spa_page))
        .route("/accounts/{account_id}", get(spa_page))
        .route(auth::SETTINGS_PATH, get(spa_page))
        .route(auth::UPLOAD_PATH, get(spa_page))
        .route(auth::TO_FILE_PATH, get(spa_page))
        .route(auth::NOT_IMPORTED_PATH, get(spa_page))
        .route(auth::READ_AGAIN_PATH, get(spa_page))
        .route(auth::MISSING_PATH, get(spa_page))
        .route(auth::FLAGGED_PATH, get(spa_page))
        .route(auth::PAYEES_PATH, get(spa_page))
        .route(auth::CATEGORIES_PATH, get(spa_page))
        .route(auth::SPENDING_REPORT_PATH, get(spa_page))
        .route(auth::TRENDS_PATH, get(spa_page))
        .route(auth::SECURITIES_PATH, get(spa_page))
        .route(auth::SECURITY_SCREEN_ROUTE, get(spa_page))
        .route(auth::REVIEW_PATH, get(spa_page))
        .route(auth::TRANSFERS_PATH, get(spa_page))
        .route(auth::OPEN_TRANSFERS_PATH, get(spa_page))
        .route(auth::ARCHIVE_PATH, get(spa_page))
        .route(auth::ARCHIVED_DOCUMENT_ROUTE, get(spa_page))
        .nest_service("/assets", hashed_files(spa_dir.join("assets")))
        .with_state(spa_dir)
        .layer(middleware::from_fn_with_state(auth, auth::gate))
}

/// The app's page, `index.html` of its bundle in `spa_dir`, in the device's
/// language from the start. The browser asks again each time, so a new
/// deploy's app is used at once, the one on the home screen too.
async fn spa_page(State(spa_dir): State<PathBuf>, language: Language) -> Response {
    match tokio::fs::read_to_string(spa_dir.join("index.html")).await {
        Ok(page) => (
            [(header::CACHE_CONTROL, "no-cache")],
            Html(page.replacen(
                r#"<html lang="de">"#,
                &format!(r#"<html lang="{}">"#, language.code()),
                1,
            )),
        )
            .into_response(),
        Err(error) => {
            tracing::error!(
                "The app's page is missing from {}: {error}",
                spa_dir.display()
            );
            StatusCode::NOT_FOUND.into_response()
        }
    }
}

/// The bundle's content-hashed files: a name changes whenever its content
/// does, so the browser may keep a copy for good.
fn hashed_files(dir: PathBuf) -> SetResponseHeader<ServeDir, HeaderValue> {
    SetResponseHeader::overriding(
        ServeDir::new(dir),
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    )
}

#[derive(Deserialize)]
struct LanguageForm {
    language: String,
    /// The screen the switch was made on, to show again in the new language.
    #[serde(default)]
    back: String,
}

/// Switches the device to the language chosen and shows the screen it was
/// chosen on again (US-7). The language is kept in a cookie of the device's
/// own, so it holds on the login screen too, and outlasts any session.
async fn switch_language(form: Result<Form<LanguageForm>, FormRejection>) -> Response {
    let Ok(Form(form)) = form else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(language) = Language::from_code(&form.language) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    // Back only to a screen of the app's own, never to wherever a form
    // says: the route is open without a session.
    let back = if SWITCHABLE_SCREENS.contains(&form.back.as_str()) || is_an_app_screen(&form.back) {
        form.back.as_str()
    } else {
        "/"
    };
    (
        [(header::SET_COOKIE, language.set_cookie())],
        Redirect::to(back),
    )
        .into_response()
}

/// The screens that offer to switch the language, and are shown again after
/// it: those a plain `GET` shows. Not the recovery codes, shown only once:
/// switching would lose them. The app's screens too, see
/// [`is_an_app_screen`].
const SWITCHABLE_SCREENS: [&str; 19] = [
    "/",
    auth::LOGIN_PATH,
    auth::SETUP_PATH,
    auth::SETTINGS_PATH,
    auth::UPLOAD_PATH,
    auth::TO_FILE_PATH,
    auth::NOT_IMPORTED_PATH,
    auth::READ_AGAIN_PATH,
    auth::MISSING_PATH,
    auth::FLAGGED_PATH,
    auth::PAYEES_PATH,
    auth::CATEGORIES_PATH,
    auth::SPENDING_REPORT_PATH,
    auth::TRENDS_PATH,
    auth::SECURITIES_PATH,
    auth::REVIEW_PATH,
    auth::TRANSFERS_PATH,
    auth::OPEN_TRANSFERS_PATH,
    auth::ARCHIVE_PATH,
];

/// Whether `path` is a screen of the single-page app with an id in it: an
/// account's transactions, `/accounts/<id>`, possibly from a row on,
/// `?at=<row>`; the archive, at an account's documents if given,
/// `/archive?account=<id>`; a document of the archive, `/archive/<id>`; a
/// security's page, `/securities/<id>`.
fn is_an_app_screen(path: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if let Some(account) = path.strip_prefix("/archive?account=") {
        return account.is_empty() || digits(account);
    }
    if let Some(document) = path.strip_prefix("/archive/") {
        return digits(document);
    }
    if let Some(security) = path.strip_prefix("/securities/") {
        return digits(security);
    }
    let Some(rest) = path.strip_prefix("/accounts/") else {
        return false;
    };
    match rest.split_once("?at=") {
        Some((id, at)) => digits(id) && (at.is_empty() || digits(at)),
        None => digits(rest),
    }
}

/// The web app manifest (US-6): added to the home screen, the app opens in
/// a window of its own, without the browser's bars.
async fn manifest() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/manifest+json")],
        MANIFEST,
    )
}

const MANIFEST: &str = r##"{
  "name": "MyMoney",
  "short_name": "MyMoney",
  "lang": "de",
  "id": "/",
  "start_url": "/",
  "scope": "/",
  "display": "standalone",
  "background_color": "#ffffff",
  "theme_color": "#1f5f4a",
  "icons": [
    { "src": "/icon-192.png", "sizes": "192x192", "type": "image/png" },
    { "src": "/icon-512.png", "sizes": "512x512", "type": "image/png" },
    { "src": "/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable" }
  ]
}
"##;

/// The home-screen icons, rendered from `assets/icon.svg`: for Android from
/// the manifest, for the iPhone from the page's `apple-touch-icon`.
const ICON_192: &[u8] = include_bytes!("../assets/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../assets/icon-512.png");
const APPLE_TOUCH_ICON: &[u8] = include_bytes!("../assets/apple-touch-icon.png");

async fn png(bytes: &'static [u8]) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "image/png")], bytes)
}

/// A screen of the app: the body given, in the frame every screen shares.
/// It fits the phone's width (US-6) and lets the phone add the app to its
/// home screen from whichever screen is open. It is in `language`, and if it
/// is `screen`, one of [`SWITCHABLE_SCREENS`], it offers the other language.
fn page(language: Language, screen: Option<&str>, body: &str) -> String {
    let code = language.code();
    let switch = screen.map_or(String::new(), |screen| {
        let other = language.other();
        format!(
            r#"<form method="post" action="{}" class="language">
<input type="hidden" name="language" value="{}">
<input type="hidden" name="back" value="{screen}">
<button type="submit" lang="{}">{}</button>
</form>
"#,
            auth::LANGUAGE_PATH,
            other.code(),
            other.code(),
            other.name()
        )
    });
    format!("<!DOCTYPE html>\n<html lang=\"{code}\">\n{PAGE_HEAD}{switch}{body}</body>\n</html>\n")
}

const PAGE_HEAD: &str = r##"<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>MyMoney</title>
<link rel="manifest" href="/manifest.webmanifest">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
<meta name="apple-mobile-web-app-capable" content="yes">
<meta name="mobile-web-app-capable" content="yes">
<meta name="theme-color" content="#1f5f4a">
<style>
body { font-family: system-ui, sans-serif; line-height: 1.4; max-width: 40rem; margin: 0 auto; padding: 1rem; overflow-wrap: anywhere; }
h1 { font-size: 1.5rem; }
label { display: block; margin-bottom: 1rem; }
/* 16 px and up, or the iPhone zooms in on focus. */
input { display: block; box-sizing: border-box; width: 100%; font-size: 1rem; padding: 0.6rem; margin-top: 0.25rem; }
button { font-size: 1rem; padding: 0.6rem 1rem; min-height: 2.75rem; }
svg { max-width: 100%; height: auto; }
.language { text-align: right; }
</style>
</head>
<body>
"##;

async fn login_screen(State(auth): State<Auth>, language: Language) -> Response {
    match auth.totp_is_set_up().await {
        Ok(asks_for_code) => Html(login_page(language, asks_for_code, false)).into_response(),
        Err(error) => {
            tracing::error!("Showing the login screen failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[derive(Deserialize)]
struct LoginForm {
    password: String,
    /// The second factor's code (US-3); none before it is set up.
    #[serde(default)]
    code: String,
}

/// The right password, and once it is set up the right code, start a session
/// and go on to the start page; a wrong one shows the login screen again,
/// saying only that the login failed, not which was wrong. A form without a
/// password is a wrong one, delay included.
async fn log_in(
    State(auth): State<Auth>,
    language: Language,
    form: Result<Form<LoginForm>, FormRejection>,
) -> Response {
    let (password, code) = form
        .map(|Form(form)| (form.password, form.code))
        .unwrap_or_default();
    match auth.log_in(&password, &code).await {
        Ok(Some(session)) => (
            [(header::SET_COOKIE, auth::session_cookie(&session))],
            Redirect::to("/"),
        )
            .into_response(),
        Ok(None) => {
            let asks_for_code = auth.totp_is_set_up().await.unwrap_or(true);
            (
                StatusCode::UNAUTHORIZED,
                Html(login_page(language, asks_for_code, true)),
            )
                .into_response()
        }
        Err(error) => {
            tracing::error!("Starting a session failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The login screen, with the field for the second factor's code (or a
/// recovery code) once it is set up, and after a failed login with a note
/// that says no more than that.
fn login_page(language: Language, asks_for_code: bool, failed: bool) -> String {
    let texts = language.texts();
    let failure = if failed {
        format!("<p role=\"alert\">{}</p>\n", texts.login_failed)
    } else {
        String::new()
    };
    // A recovery code (US-4) goes into the same field: digits too.
    let code = if asks_for_code {
        format!(
            r#"<label>{}
<input type="text" name="code" inputmode="numeric" autocomplete="one-time-code" required>
</label>
"#,
            texts.code_or_recovery_code
        )
    } else {
        String::new()
    };
    let action = auth::LOGIN_PATH;
    page(
        language,
        Some(auth::LOGIN_PATH),
        &format!(
            r#"<h1>MyMoney</h1>
{failure}<form method="post" action="{action}">
<label>{}
<input type="password" name="password" autocomplete="current-password" required autofocus>
</label>
{code}<button type="submit">{}</button>
</form>
"#,
            texts.password, texts.log_in
        ),
    )
}

/// Ends the sessions on all devices, this one included, and leads to the
/// login screen (US-5).
async fn log_out_everywhere(State(auth): State<Auth>) -> Response {
    match auth.end_all_sessions().await {
        Ok(()) => (
            [(header::SET_COOKIE, auth::expired_session_cookie())],
            Redirect::to(auth::LOGIN_PATH),
        )
            .into_response(),
        Err(error) => {
            tracing::error!("Ending the sessions failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The setup of the second factor (US-3), shown until it is set up and then
/// no more: the secret must not be shown to whoever has a session later.
async fn setup_screen(State(auth): State<Auth>, language: Language) -> Response {
    match auth.secret_to_set_up().await {
        Ok(Some(secret)) => (NO_STORE, Html(setup_page(language, &secret, false))).into_response(),
        Ok(None) => Redirect::to("/").into_response(),
        Err(error) => {
            tracing::error!("Showing the second factor's setup failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[derive(Deserialize)]
struct CodeForm {
    code: String,
}

/// The right code sets up the second factor and shows the recovery codes,
/// this once (US-4); a wrong one shows the setup again, with the same secret.
async fn set_up(
    State(auth): State<Auth>,
    language: Language,
    headers: HeaderMap,
    form: Result<Form<CodeForm>, FormRejection>,
) -> Response {
    let code = form.map(|Form(form)| form.code).unwrap_or_default();
    // The gate let the request through, so it carries a session.
    let session_token = auth::cookie_token(&headers).unwrap_or_default();
    let secret_again = match auth.confirm_totp(&code, session_token).await {
        Ok(Some(recovery_codes)) => {
            return (
                NO_STORE,
                Html(recovery_codes_page(language, &recovery_codes)),
            )
                .into_response();
        }
        Ok(None) => auth.secret_to_set_up().await,
        Err(error) => Err(error),
    };
    match secret_again {
        Ok(Some(secret)) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            NO_STORE,
            Html(setup_page(language, &secret, true)),
        )
            .into_response(),
        // Set up in the meantime, from another tab.
        Ok(None) => Redirect::to("/").into_response(),
        Err(error) => {
            tracing::error!("Setting up the second factor failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// For a page that shows the second factor's secret or the recovery codes:
/// the browser is not to keep a copy of them.
const NO_STORE: [(header::HeaderName, &str); 1] = [(header::CACHE_CONTROL, "no-store")];

/// The setup screen: the QR code to scan, the secret to type in where a
/// camera is not at hand, and the field for the code it then shows.
fn setup_page(language: Language, secret: &Secret, failed: bool) -> String {
    let texts = language.texts();
    let failure = if failed {
        format!("<p role=\"alert\">{}</p>\n", texts.code_wrong)
    } else {
        String::new()
    };
    let qr = secret.qr_svg();
    let shown = secret.to_base32();
    let action = auth::SETUP_PATH;
    page(
        language,
        Some(auth::SETUP_PATH),
        &format!(
            r#"<h1>{}</h1>
<p>{}</p>
{qr}
<p>{}: <code id="secret">{shown}</code></p>
{failure}<form method="post" action="{action}">
<label>{}
<input type="text" name="code" inputmode="numeric" autocomplete="one-time-code" required autofocus>
</label>
<button type="submit">{}</button>
</form>
"#,
            texts.second_factor,
            texts.scan_the_qr_code,
            texts.key_to_type_in,
            texts.code_label,
            texts.confirm
        ),
    )
}

/// GET [`my_money_types::SETTINGS_PATH`]: when the API key was made, never
/// the key (US-8), when the last backup was confirmed (US-12), and the
/// version the server runs with how it compares to GitHub (US-78).
async fn settings(State((auth, versions)): State<(Auth, Versions)>) -> Response {
    let read = async {
        let moment = |moment: Option<time::OffsetDateTime>| {
            moment
                .map(|moment| moment.to_offset(time::UtcOffset::UTC).format(&Rfc3339))
                .transpose()
        };
        anyhow::Ok(Settings {
            api_key_made_at: moment(auth.api_key_made_at().await?)?,
            backup_confirmed_at: moment(backup::last_confirmed(auth.ledger()).await?)?,
            deployed: versions.deployed().cloned(),
            upstream: versions.upstream().await,
        })
    };
    match read.await {
        Ok(settings) => Json(settings).into_response(),
        Err(error) => {
            tracing::error!("Reading the settings failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Makes a new API key, ending the old one, and shows it this once: to
/// copy into the backup binary's configuration (US-8).
async fn make_api_key(State(auth): State<Auth>, language: Language) -> Response {
    let key = match auth.make_api_key().await {
        Ok(key) => key,
        Err(error) => {
            tracing::error!("Making an API key failed: {error:#}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let texts = language.texts();
    // No switch here: it would show the settings again, without the key.
    let body = format!(
        r#"<h1>{}</h1>
<p>{}</p>
<p><code id="api-key">{}</code></p>
<p><a href="{}">{}</a></p>
"#,
        texts.api_key,
        texts.copy_the_api_key,
        key.as_str(),
        auth::SETTINGS_PATH,
        texts.go_on
    );
    (NO_STORE, Html(page(language, None, &body))).into_response()
}

/// The recovery codes, shown once right after the second factor is set up:
/// to write down and keep away from the phone.
fn recovery_codes_page(language: Language, recovery_codes: &[RecoveryCode]) -> String {
    let texts = language.texts();
    let items: String = recovery_codes
        .iter()
        .map(|code| format!("<li><code>{}</code></li>\n", code.to_shown()))
        .collect();
    // No switch here: it would show the page again, without the codes.
    page(
        language,
        None,
        &format!(
            r#"<h1>{}</h1>
<p>{}</p>
<ol id="recovery-codes">
{items}</ol>
<p><a href="/">{}</a></p>
"#,
            texts.recovery_codes, texts.write_down_the_recovery_codes, texts.go_on
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Password;
    use crate::totp::{Secret, code_at, unix_now};
    use axum::{body::Body, http::Request, http::StatusCode, http::header};
    use tower::ServiceExt;

    const PASSWORD: &str = "correct horse battery staple";

    /// The app's page as `dx` builds it from this template, which keeps its
    /// head.
    const APP_PAGE: &str = include_str!("../crates/ui/index.html");

    async fn app() -> (Router, Ledger, tempfile::TempDir) {
        app_with(|auth| auth).await
    }

    async fn app_with(configure: impl FnOnce(Auth) -> Auth) -> (Router, Ledger, tempfile::TempDir) {
        app_of(configure, Versions::unversioned()).await
    }

    /// GitHub, as far as these tests need it: the same answer for every
    /// commit.
    struct GitHubAnswers(Upstream);

    impl Compare for GitHubAnswers {
        fn compare(&self, _commit: &str) -> anyhow::Result<Upstream> {
            Ok(self.0)
        }
    }

    const DEPLOYED: &str = "0123456789abcdef0123456789abcdef01234567";

    fn deployed() -> Version {
        Version {
            commit: DEPLOYED.into(),
            date: "2026-12-19T17:19:59Z".into(),
        }
    }

    /// The app as deployed from [`DEPLOYED`], which GitHub compares as
    /// `upstream`.
    async fn deployed_app(upstream: Upstream) -> (Router, Ledger, tempfile::TempDir) {
        app_of(
            |auth| auth,
            Versions::new(Some(deployed()), GitHubAnswers(upstream)),
        )
        .await
    }

    async fn app_of(
        configure: impl FnOnce(Auth) -> Auth,
        versions: Versions,
    ) -> (Router, Ledger, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        let auth = Auth::new(ledger.clone(), Password::new(PASSWORD.into()).unwrap())
            .with_failure_delay(std::time::Duration::ZERO);
        let spa_dir = data.path().join("spa");
        std::fs::create_dir_all(spa_dir.join("assets")).unwrap();
        std::fs::write(spa_dir.join("index.html"), APP_PAGE).unwrap();
        std::fs::write(spa_dir.join("assets/app-dxh1234.js"), "// the app").unwrap();
        (
            router(ledger.clone(), configure(auth), versions, spa_dir),
            ledger,
            data,
        )
    }

    async fn get(app: &Router, path: &str, cookie: Option<&str>) -> axum::response::Response {
        let mut request = Request::get(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        app.clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn without_a_session_a_page_leads_to_the_login_screen() {
        let (app, ledger, _data) = app().await;

        let response = get(&app, "/", None).await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/login");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn without_a_session_an_api_call_is_refused() {
        let (app, ledger, _data) = app().await;

        let response = get(&app, "/api/anything", None).await;

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        ledger.close().await.unwrap();
    }

    async fn post(
        app: &Router,
        path: &str,
        form: &str,
        cookie: Option<&str>,
    ) -> axum::response::Response {
        let mut request =
            Request::post(path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        app.clone()
            .oneshot(request.body(Body::from(form.to_string())).unwrap())
            .await
            .unwrap()
    }

    async fn log_in(app: &Router, password: &str) -> axum::response::Response {
        let form = format!("password={}", password.replace(' ', "+"));
        post(app, "/login", &form, None).await
    }

    async fn log_in_with_code(
        app: &Router,
        password: &str,
        code: &str,
    ) -> axum::response::Response {
        let form = format!(
            "password={}&code={}",
            password.replace(' ', "+"),
            code.replace(' ', "+")
        );
        post(app, "/login", &form, None).await
    }

    /// A code the app has not seen yet: setting up used the current one.
    fn next_code(secret: &Secret) -> String {
        code_at(secret, unix_now() + 30)
    }

    /// The secret the setup screen shows for typing in by hand.
    fn secret_shown(page: &str) -> Secret {
        let (_, rest) = page.split_once(r#"<code id="secret">"#).expect(page);
        let (shown, _) = rest.split_once("</code>").unwrap();
        Secret::from_base32(shown).expect(shown)
    }

    /// Sets up the second factor as the owner does: reads the secret off the
    /// setup screen into the authenticator app and confirms its code.
    async fn set_up_totp(app: &Router, session: &str) -> Secret {
        set_up_totp_with_recovery_codes(app, session).await.0
    }

    /// [`set_up_totp`], and the recovery codes shown then, as the owner
    /// writes them down.
    async fn set_up_totp_with_recovery_codes(app: &Router, session: &str) -> (Secret, Vec<String>) {
        let page = body_text(get(app, "/second-factor", Some(session)).await).await;
        let secret = secret_shown(&page);
        let form = format!("code={}", code_at(&secret, unix_now()));
        let response = post(app, "/second-factor", &form, Some(session)).await;
        assert_eq!(response.status(), StatusCode::OK);
        (secret, recovery_codes_shown(&body_text(response).await))
    }

    /// The recovery codes a page shows.
    fn recovery_codes_shown(page: &str) -> Vec<String> {
        let (_, rest) = page.split_once(r#"<ol id="recovery-codes">"#).expect(page);
        let (list, _) = rest.split_once("</ol>").unwrap();
        list.split("<li><code>")
            .skip(1)
            .map(|item| item.split_once("</code>").unwrap().0.to_string())
            .collect()
    }

    /// The `name=value` of the session cookie a response sets.
    fn session_cookie(response: &axum::response::Response) -> String {
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        set_cookie.split(';').next().unwrap().to_string()
    }

    async fn body_text(response: axum::response::Response) -> String {
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn the_login_screen_asks_for_the_password() {
        let (app, ledger, _data) = app().await;

        let response = get(&app, "/login", None).await;

        assert_eq!(response.status(), StatusCode::OK);
        let body = body_text(response).await;
        assert!(
            body.contains(r#"<form method="post" action="/login">"#),
            "{body}"
        );
        assert!(
            body.contains(r#"type="password" name="password""#),
            "{body}"
        );
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn before_the_second_factor_is_set_up_the_right_password_starts_a_session() {
        let (app, ledger, _data) = app().await;

        let response = log_in(&app, PASSWORD).await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/");
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        // Out of reach of scripts, and sent over HTTPS only.
        assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
        assert!(set_cookie.contains("Secure"), "{set_cookie}");

        let response = get(&app, "/second-factor", Some(&session_cookie(&response))).await;
        assert_eq!(response.status(), StatusCode::OK);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn until_totp_is_set_up_pages_lead_to_its_setup() {
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);

        let response = get(&app, "/", Some(&session)).await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/second-factor");
        let response = get(&app, "/api/anything", Some(&session)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_setup_screen_shows_a_qr_code_and_the_secret() {
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);

        let response = get(&app, "/second-factor", Some(&session)).await;

        assert_eq!(response.status(), StatusCode::OK);
        // The browser keeps no copy of the secret.
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body = body_text(response).await;
        assert!(body.contains("<svg"), "{body}");
        secret_shown(&body);
        // Shown again, the same secret: a reload after scanning must not
        // leave the app with another.
        let again = body_text(get(&app, "/second-factor", Some(&session)).await).await;
        assert!(secret_shown(&body) == secret_shown(&again));
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn confirming_a_code_sets_up_the_second_factor() {
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);

        set_up_totp(&app, &session).await;

        let response = get(&app, "/", Some(&session)).await;
        assert_eq!(response.status(), StatusCode::OK);
        // The secret is not shown again, to whoever has a session later.
        let response = get(&app, "/second-factor", Some(&session)).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn setting_up_the_second_factor_shows_recovery_codes_once() {
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let page = body_text(get(&app, "/second-factor", Some(&session)).await).await;
        let secret = secret_shown(&page);
        let form = format!("code={}", code_at(&secret, unix_now()));

        let response = post(&app, "/second-factor", &form, Some(&session)).await;

        assert_eq!(response.status(), StatusCode::OK);
        // The browser keeps no copy of them.
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body = body_text(response).await;
        let codes = recovery_codes_shown(&body);
        assert_eq!(codes.len(), 8, "{body}");
        for code in &codes {
            // Four groups of four digits, typed on the phone's number pad.
            let groups: Vec<&str> = code.split(' ').collect();
            assert_eq!(groups.len(), 4, "{code}");
            assert!(
                groups
                    .iter()
                    .all(|group| group.len() == 4 && group.bytes().all(|b| b.is_ascii_digit())),
                "{code}"
            );
        }
        let mut distinct = codes.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), codes.len(), "{body}");
        // On to the app from there.
        assert!(body.contains(r#"href="/""#), "{body}");
        // Not shown again: the setup screen leads to the start page.
        let response = get(&app, "/second-factor", Some(&session)).await;
        assert_eq!(response.headers()[header::LOCATION], "/");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_wrong_code_does_not_set_up_the_second_factor() {
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let page = body_text(get(&app, "/second-factor", Some(&session)).await).await;
        let secret = secret_shown(&page);
        let wrong = code_at(&secret, unix_now() - 300);

        let response = post(
            &app,
            "/second-factor",
            &format!("code={wrong}"),
            Some(&session),
        )
        .await;

        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = body_text(response).await;
        assert!(body.contains(r#"role="alert""#), "{body}");
        // The same secret again, for another try.
        assert!(secret_shown(&body) == secret);
        let response = get(&app, "/", Some(&session)).await;
        assert_eq!(response.headers()[header::LOCATION], "/second-factor");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn setting_up_the_second_factor_ends_the_other_sessions() {
        // They were started with the password alone, perhaps by whoever
        // stole it.
        let (app, ledger, _data) = app().await;
        let other = session_cookie(&log_in(&app, PASSWORD).await);
        let session = session_cookie(&log_in(&app, PASSWORD).await);

        set_up_totp(&app, &session).await;

        let response = get(&app, "/", Some(&other)).await;
        assert_eq!(response.headers()[header::LOCATION], "/login");
        let response = get(&app, "/", Some(&session)).await;
        assert_eq!(response.status(), StatusCode::OK);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn once_set_up_the_login_screen_asks_for_a_code() {
        let (app, ledger, _data) = app().await;
        set_up_totp(&app, &session_cookie(&log_in(&app, PASSWORD).await)).await;

        let body = body_text(get(&app, "/login", None).await).await;

        assert!(
            body.contains(r#"type="password" name="password""#),
            "{body}"
        );
        assert!(body.contains(r#"name="code""#), "{body}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn once_set_up_the_password_and_a_code_start_a_session() {
        let (app, ledger, _data) = app().await;
        let secret = set_up_totp(&app, &session_cookie(&log_in(&app, PASSWORD).await)).await;

        let response = log_in_with_code(&app, PASSWORD, &next_code(&secret)).await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/");
        let response = get(&app, "/", Some(&session_cookie(&response))).await;
        assert_eq!(response.status(), StatusCode::OK);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn once_set_up_the_password_alone_is_refused_without_saying_more() {
        let (app, ledger, _data) = app().await;
        set_up_totp(&app, &session_cookie(&log_in(&app, PASSWORD).await)).await;

        let response = log_in(&app, PASSWORD).await;

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        let body = body_text(response).await;
        assert!(body.contains("Anmeldung fehlgeschlagen."), "{body}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_wrong_code_is_refused_like_a_wrong_password() {
        let (app, ledger, _data) = app().await;
        let secret = set_up_totp(&app, &session_cookie(&log_in(&app, PASSWORD).await)).await;
        let stale = code_at(&secret, unix_now() - 300);

        let response = log_in_with_code(&app, PASSWORD, &stale).await;

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        let body = body_text(response).await;
        assert!(body.contains("Anmeldung fehlgeschlagen."), "{body}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_right_code_with_a_wrong_password_is_refused() {
        let (app, ledger, _data) = app().await;
        let secret = set_up_totp(&app, &session_cookie(&log_in(&app, PASSWORD).await)).await;

        let response = log_in_with_code(&app, "correct horse battery", &next_code(&secret)).await;

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_code_opens_the_app_only_once() {
        // A code read over the shoulder is of no use once it was typed.
        let (app, ledger, _data) = app().await;
        let secret = set_up_totp(&app, &session_cookie(&log_in(&app, PASSWORD).await)).await;
        let code = next_code(&secret);
        let first = log_in_with_code(&app, PASSWORD, &code).await;
        assert_eq!(first.status(), StatusCode::SEE_OTHER);

        let again = log_in_with_code(&app, PASSWORD, &code).await;

        assert_eq!(again.status(), StatusCode::UNAUTHORIZED);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_recovery_code_stands_in_for_the_code_once() {
        // The phone is lost: a written-down code opens the app one time.
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let (_, recovery_codes) = set_up_totp_with_recovery_codes(&app, &session).await;
        let code = &recovery_codes[0];

        let first = log_in_with_code(&app, PASSWORD, code).await;

        assert_eq!(first.status(), StatusCode::SEE_OTHER);
        assert_eq!(first.headers()[header::LOCATION], "/");
        let response = get(&app, "/", Some(&session_cookie(&first))).await;
        assert_eq!(response.status(), StatusCode::OK);
        let again = log_in_with_code(&app, PASSWORD, code).await;
        assert_eq!(again.status(), StatusCode::UNAUTHORIZED);
        let body = body_text(again).await;
        assert!(body.contains("Anmeldung fehlgeschlagen."), "{body}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn setting_up_again_after_a_reset_replaces_the_recovery_codes() {
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let (_, old_codes) = set_up_totp_with_recovery_codes(&app, &session).await;
        // The reset docs/deployment.md gives for a lost phone.
        sqlx::query("DELETE FROM totp")
            .execute(ledger.pool())
            .await
            .unwrap();
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let (_, new_codes) = set_up_totp_with_recovery_codes(&app, &session).await;

        let new = log_in_with_code(&app, PASSWORD, &new_codes[0]).await;
        let old = log_in_with_code(&app, PASSWORD, &old_codes[0]).await;

        assert_eq!(new.status(), StatusCode::SEE_OTHER);
        // Refused for being stale, not for a lockout: the login before it
        // worked.
        assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_session_lasts_30_days_on_the_device() {
        // So the code is not typed on every visit (US-5).
        let (app, ledger, _data) = app().await;

        let response = log_in(&app, PASSWORD).await;

        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(set_cookie.contains("Max-Age=2592000;"), "{set_cookie}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn logging_out_everywhere_ends_the_sessions_on_all_devices() {
        // A phone is lost while its session still lasts for weeks (US-5).
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let secret = set_up_totp(&app, &session).await;
        let phone = session_cookie(&log_in_with_code(&app, PASSWORD, &next_code(&secret)).await);

        let response = post(&app, "/log-out-everywhere", "", Some(&session)).await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/login");
        // The browser drops its cookie too.
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(set_cookie.contains("Max-Age=0;"), "{set_cookie}");
        for cookie in [&session, &phone] {
            let response = get(&app, "/", Some(cookie)).await;
            assert_eq!(response.headers()[header::LOCATION], "/login");
        }
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_wrong_password_is_refused_without_saying_more() {
        let (app, ledger, _data) = app().await;

        let response = log_in(&app, "correct horse battery").await;

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        let body = body_text(response).await;
        assert!(body.contains("Anmeldung fehlgeschlagen."), "{body}");
        // Back on the login screen, for another try.
        assert!(
            body.contains(r#"type="password" name="password""#),
            "{body}"
        );
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_made_up_session_opens_nothing() {
        let (app, ledger, _data) = app().await;
        let made_up = format!("my_money_session={}", "ab".repeat(32));

        let response = get(&app, "/", Some(&made_up)).await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/login");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_expired_session_leads_back_to_the_login_screen() {
        let (app, ledger, _data) =
            app_with(|auth| auth.with_session_ttl(std::time::Duration::ZERO)).await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);

        let response = get(&app, "/", Some(&session)).await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/login");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_manifest_lets_the_app_open_from_the_home_screen_without_browser_bars() {
        // Browsers fetch it without the session cookie (US-6).
        let (app, ledger, _data) = app().await;

        let response = get(&app, "/manifest.webmanifest", None).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/manifest+json"
        );
        let body = body_text(response).await;
        assert!(body.contains(r#""display": "standalone""#), "{body}");
        assert!(body.contains(r#""start_url": "/""#), "{body}");
        // Under the app's name on the home screen.
        assert!(body.contains(r#""name": "MyMoney""#), "{body}");
        ledger.close().await.unwrap();
    }

    /// The width and height of a PNG, from its header.
    fn png_size(png: &[u8]) -> (u32, u32) {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
        (width, height)
    }

    #[tokio::test]
    async fn the_home_screen_icons_are_served_in_the_sizes_the_phones_ask_for() {
        // Android takes them from the manifest, the iPhone from the page.
        let (app, ledger, _data) = app().await;
        let manifest = body_text(get(&app, "/manifest.webmanifest", None).await).await;

        for (path, size, in_manifest) in [
            ("/icon-192.png", 192, true),
            ("/icon-512.png", 512, true),
            ("/apple-touch-icon.png", 180, false),
        ] {
            let listed = format!(r#""src": "{path}", "sizes": "{size}x{size}""#);
            assert_eq!(manifest.contains(&listed), in_manifest, "{manifest}");
            let response = get(&app, path, None).await;
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
            let png = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            assert_eq!(png_size(&png), (size, size), "{path}");
        }
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn every_screen_carries_what_the_phone_needs_for_its_width_and_home_screen() {
        // Whichever screen is open when the owner adds it (US-6).
        let (app, ledger, _data) = app().await;
        let login = body_text(get(&app, "/login", None).await).await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let setup = body_text(get(&app, "/second-factor", Some(&session)).await).await;
        let secret = secret_shown(&setup);
        let form = format!("code={}", code_at(&secret, unix_now()));
        let recovery_codes =
            body_text(post(&app, "/second-factor", &form, Some(&session)).await).await;
        let start = body_text(get(&app, "/", Some(&session)).await).await;
        let wrong_login = body_text(log_in(&app, "wrong").await).await;

        for page in [login, setup, recovery_codes, start, wrong_login] {
            for expected in [
                r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#,
                r#"<link rel="manifest" href="/manifest.webmanifest">"#,
                r#"<link rel="apple-touch-icon" href="/apple-touch-icon.png">"#,
                r#"<meta name="apple-mobile-web-app-capable" content="yes">"#,
            ] {
                assert!(page.contains(expected), "{expected} missing in {page}");
            }
            // The app brings its own style sheet.
            if !page.contains(r#"<div id="main">"#) {
                assert!(page.contains("<style>"), "{page}");
            }
        }
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn only_the_home_screen_files_themselves_are_open() {
        // The gate opens exact paths: nothing next to them (US-6).
        let (app, ledger, _data) = app().await;

        for path in [
            "/manifest.webmanifest/x",
            "/manifest.webmanifest.bak",
            "/icon-192.png/",
            "/icons/icon-192.png",
        ] {
            let response = get(&app, path, None).await;
            assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
            assert_eq!(response.headers()[header::LOCATION], "/login", "{path}");
        }
        ledger.close().await.unwrap();
    }

    /// The `name=value` of the language cookie a response sets.
    fn language_cookie(response: &axum::response::Response) -> String {
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(set_cookie.starts_with("my_money_language="), "{set_cookie}");
        set_cookie.split(';').next().unwrap().to_string()
    }

    async fn switch_language(app: &Router, language: &str, back: &str) -> axum::response::Response {
        let form = format!("language={language}&back={back}");
        post(app, "/language", &form, None).await
    }

    #[tokio::test]
    async fn the_app_speaks_german_until_switched() {
        let (app, ledger, _data) = app().await;

        let body = body_text(get(&app, "/login", None).await).await;

        assert!(body.contains(r#"<html lang="de">"#), "{body}");
        assert!(body.contains("Passwort"), "{body}");
        assert!(!body.contains("Passord"), "{body}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_login_screen_switches_to_norwegian_and_the_device_remembers_it() {
        // Before a login, so the cookie is the device's own (US-7).
        let (app, ledger, _data) = app().await;
        let login = body_text(get(&app, "/login", None).await).await;
        assert!(
            login.contains(r#"<form method="post" action="/language""#),
            "{login}"
        );

        let response = switch_language(&app, "nb", "/login").await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/login");
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        // Kept for years, not for a session.
        assert!(set_cookie.contains("Max-Age=315360000;"), "{set_cookie}");
        let cookie = language_cookie(&response);
        let body = body_text(get(&app, "/login", Some(&cookie)).await).await;
        assert!(body.contains(r#"<html lang="nb">"#), "{body}");
        assert!(body.contains("Passord"), "{body}");
        assert!(!body.contains("Passwort"), "{body}");
        ledger.close().await.unwrap();
    }

    /// Every screen the app has, as a device in `cookie`'s language sees it:
    /// login, failed login, setup, failed setup, recovery codes and the new
    /// API key. The settings are the single-page app's (US-12).
    async fn every_screen(cookie: &str) -> Vec<String> {
        let (app, ledger, _data) = app().await;
        let with_session = |session: &str| format!("{cookie}; {session}");
        let login = body_text(get(&app, "/login", Some(cookie)).await).await;
        let wrong_login =
            body_text(post(&app, "/login", "password=wrong", Some(cookie)).await).await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let setup =
            body_text(get(&app, "/second-factor", Some(&with_session(&session))).await).await;
        let secret = secret_shown(&setup);
        let wrong = format!("code={}", code_at(&secret, unix_now() - 300));
        let wrong_setup = body_text(
            post(
                &app,
                "/second-factor",
                &wrong,
                Some(&with_session(&session)),
            )
            .await,
        )
        .await;
        let right = format!("code={}", code_at(&secret, unix_now()));
        let recovery_codes = body_text(
            post(
                &app,
                "/second-factor",
                &right,
                Some(&with_session(&session)),
            )
            .await,
        )
        .await;
        let api_key =
            body_text(post(&app, "/settings/api-key", "", Some(&with_session(&session))).await)
                .await;
        ledger.close().await.unwrap();
        vec![
            login,
            wrong_login,
            setup,
            wrong_setup,
            recovery_codes,
            api_key,
        ]
    }

    /// The text a page shows: without its tags, its style and the app's name.
    fn shown_text(page: &str) -> String {
        let (_, body) = page.split_once("</head>").expect(page);
        let mut shown = String::new();
        let mut in_tag = false;
        for c in body.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => shown.push(c),
                _ => {}
            }
        }
        shown.replace("MyMoney", "")
    }

    /// Words only German has, among the app's texts.
    const GERMAN_WORDS: [&str; 11] = [
        "Einstellung",
        "API-Schlüssel",
        "Sicherung",
        "Passwort",
        "Anmeld",
        "Faktor",
        "Bestätigen",
        "Schlüssel",
        "Wiederherstellung",
        "Weiter",
        "Geräten",
    ];
    /// Words only Norwegian has, among the app's texts.
    const NORWEGIAN_WORDS: [&str; 11] = [
        "Innstilling",
        "API-nøkkel",
        "sikkerhetskopi",
        "Passord",
        "Logg",
        "faktor",
        "Bekreft",
        "Nøkkel",
        "Gjenoppretting",
        "Videre",
        "enheter",
    ];
    /// English the app is not to show (US-7).
    const ENGLISH_WORDS: [&str; 10] = [
        "Settings",
        "API key",
        "backup",
        "Password",
        "Log in",
        "Log out",
        "second factor",
        "Confirm",
        "recovery",
        "created",
    ];

    #[tokio::test]
    async fn every_screen_speaks_only_norwegian_once_switched() {
        for page in every_screen("my_money_language=nb").await {
            assert!(page.contains(r#"<html lang="nb">"#), "{page}");
            let shown = shown_text(&page);
            // The switch names the other language in itself.
            let shown = shown.replace("Deutsch", "");
            for word in GERMAN_WORDS.iter().chain(&ENGLISH_WORDS) {
                assert!(!shown.contains(word), "{word} in {shown}");
            }
        }
    }

    #[tokio::test]
    async fn every_screen_speaks_only_german_until_switched() {
        for page in every_screen("other=cookie").await {
            assert!(page.contains(r#"<html lang="de">"#), "{page}");
            let shown = shown_text(&page);
            let shown = shown.replace("Norsk", "");
            for word in NORWEGIAN_WORDS.iter().chain(&ENGLISH_WORDS) {
                assert!(!shown.contains(word), "{word} in {shown}");
            }
        }
    }

    #[tokio::test]
    async fn the_setup_and_the_apps_screens_switch_back_to_themselves() {
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let setup = body_text(get(&app, "/second-factor", Some(&session)).await).await;
        assert!(
            setup.contains(r#"name="back" value="/second-factor""#),
            "{setup}"
        );

        // The app's screens too, which offer the switch themselves.
        for back in [
            "/",
            "/second-factor",
            "/settings",
            "/upload",
            "/to-file",
            "/accounts/12",
            "/accounts/12?at=345",
            "/archive",
            "/archive?account=",
            "/archive?account=12",
            "/archive/34",
            "/securities/56",
        ] {
            let response = switch_language(&app, "nb", back).await;
            assert_eq!(response.headers()[header::LOCATION], back);
        }
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn switching_leads_only_to_the_apps_own_screens() {
        // The route is open without a session: it must not send anyone
        // elsewhere.
        let (app, ledger, _data) = app().await;

        for back in [
            "https://example.com/",
            "//example.com/",
            "/log-out-everywhere",
            "",
            "/accounts/",
            "/accounts/12/../../x",
            "/accounts/12?at=//example.com",
            "/archive/",
            "/archive?account=//example.com",
            "/archive/34/../x",
            "/securities/",
            "/securities/56/../x",
        ] {
            let response = switch_language(&app, "de", back).await;
            assert_eq!(response.status(), StatusCode::SEE_OTHER, "{back}");
            assert_eq!(response.headers()[header::LOCATION], "/", "{back}");
        }
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn switching_to_a_language_the_app_does_not_have_changes_nothing() {
        let (app, ledger, _data) = app().await;

        let response = switch_language(&app, "en", "/login").await;

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_recovery_codes_offer_no_switch_that_would_lose_them() {
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let page = body_text(get(&app, "/second-factor", Some(&session)).await).await;
        let form = format!("code={}", code_at(&secret_shown(&page), unix_now()));

        let body = body_text(post(&app, "/second-factor", &form, Some(&session)).await).await;

        recovery_codes_shown(&body);
        assert!(!body.contains(r#"action="/language""#), "{body}");
        ledger.close().await.unwrap();
    }

    /// A session that opens the whole app: logged in, second factor set up.
    async fn full_session(app: &Router) -> String {
        let session = session_cookie(&log_in(app, PASSWORD).await);
        set_up_totp(app, &session).await;
        session
    }

    async fn body_bytes(response: axum::response::Response) -> Vec<u8> {
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    /// Opens a ledger snapshot as the owner restoring it would: as a file.
    async fn open_snapshot(bytes: &[u8]) -> (sqlx::SqlitePool, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ledger.db");
        std::fs::write(&path, bytes).unwrap();
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .read_only(true);
        (sqlx::SqlitePool::connect_with(options).await.unwrap(), dir)
    }

    #[tokio::test]
    async fn the_backup_holds_a_snapshot_of_the_ledger_with_its_latest_writes() {
        let (app, ledger, data) = app().await;
        // Setting up the second factor writes to the ledger just before the
        // backup: that write is still in the WAL, not yet in the database file.
        let session = full_session(&app).await;
        let db_file = std::fs::read(data.path().join("ledger.db")).unwrap();
        let (in_file_alone, _file_dir) = open_snapshot(&db_file).await;
        let set_up_in_file_alone: Option<bool> =
            sqlx::query_scalar("SELECT confirmed_at IS NOT NULL FROM totp")
                .fetch_optional(&in_file_alone)
                .await
                .unwrap_or(None);
        assert_ne!(
            set_up_in_file_alone,
            Some(true),
            "the test needs the write in the WAL"
        );
        in_file_alone.close().await;

        let response = get(&app, "/api/backup/ledger", Some(&session)).await;

        assert_eq!(response.status(), StatusCode::OK);
        let length: usize = response.headers()[header::CONTENT_LENGTH]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let snapshot = body_bytes(response).await;
        assert_eq!(snapshot.len(), length);
        let (pool, _dir) = open_snapshot(&snapshot).await;
        let created_at: String = sqlx::query_scalar("SELECT created_at FROM ledger")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            created_at,
            ledger
                .created_at()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap()
        );
        let totp_set_up: bool = sqlx::query_scalar("SELECT confirmed_at IS NOT NULL FROM totp")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(totp_set_up);
        pool.close().await;
        ledger.close().await.unwrap();
    }

    /// Files the way the statement archive will hold them: by bank, account
    /// and period, and a bank document by bank alone.
    fn file_documents(ledger: &Ledger) -> Vec<(&'static str, &'static [u8])> {
        let documents: Vec<(&str, &[u8])> = vec![
            ("dnb/1234.56.78901/2025-01.pdf", b"%PDF-1.7 January"),
            (
                "dnb/1234.56.78901/2025-02.pdf",
                b"%PDF-1.7 February, longer",
            ),
            ("dnb/tax-summary-2025.pdf", b"%PDF-1.7 tax"),
            ("n26/DE89 3704/Kontoauszug März.pdf", b"%PDF-1.7 Maerz"),
        ];
        for (path, bytes) in &documents {
            let path = ledger.archive_dir().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        documents
    }

    /// The documents the backup lists, as `(path, size)`.
    async fn documents_listed(app: &Router, session: &str) -> Vec<(String, u64)> {
        let response = get(app, "/api/backup/documents", Some(session)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        let listed: serde_json::Value =
            serde_json::from_slice(&body_bytes(response).await).unwrap();
        listed
            .as_array()
            .unwrap()
            .iter()
            .map(|document| {
                (
                    document["path"].as_str().unwrap().to_string(),
                    document["size"].as_u64().unwrap(),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn the_backup_lists_every_document_in_the_archive_with_its_size() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        let documents = file_documents(&ledger);

        let listed = documents_listed(&app, &session).await;

        let mut expected: Vec<(String, u64)> = documents
            .iter()
            .map(|(path, bytes)| (path.to_string(), bytes.len() as u64))
            .collect();
        expected.sort();
        assert_eq!(listed, expected);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_empty_archive_lists_no_documents() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;

        assert_eq!(documents_listed(&app, &session).await, vec![]);
        ledger.close().await.unwrap();
    }

    /// A document's address, its path written as a URL writes it.
    fn document_url(path: &str) -> String {
        let mut url = String::from("/api/backup/documents/");
        for byte in path.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
                url.push(byte as char);
            } else {
                url.push_str(&format!("%{byte:02X}"));
            }
        }
        url
    }

    #[tokio::test]
    async fn the_backup_delivers_every_document_it_lists() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        let documents = file_documents(&ledger);

        for (path, size) in documents_listed(&app, &session).await {
            let response = get(&app, &document_url(&path), Some(&session)).await;

            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(response.headers()[header::CONTENT_LENGTH], size.to_string());
            let (_, expected) = documents.iter().find(|(filed, _)| *filed == path).unwrap();
            assert_eq!(body_bytes(response).await, *expected, "{path}");
        }
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_backup_delivers_nothing_from_outside_the_archive() {
        let (app, ledger, data) = app().await;
        let session = full_session(&app).await;
        file_documents(&ledger);
        std::fs::write(data.path().join("secret.txt"), b"not a document").unwrap();
        std::os::unix::fs::symlink(
            data.path().join("secret.txt"),
            ledger.archive_dir().join("dnb/link.pdf"),
        )
        .unwrap();
        std::os::unix::fs::symlink(data.path(), ledger.archive_dir().join("outside")).unwrap();

        for url in [
            "/api/backup/documents/../secret.txt",
            "/api/backup/documents/%2E%2E/secret.txt",
            "/api/backup/documents/dnb/%2E%2E/%2E%2E/secret.txt",
            "/api/backup/documents/%2Fetc%2Fpasswd",
            "/api/backup/documents//etc/passwd",
            "/api/backup/documents/dnb/link.pdf",
            "/api/backup/documents/outside/secret.txt",
            "/api/backup/documents/dnb",
            "/api/backup/documents/dnb/missing.pdf",
            "/api/backup/documents/",
        ] {
            let response = get(&app, url, Some(&session)).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{url}");
        }
        // Links are not documents either.
        let listed = documents_listed(&app, &session).await;
        assert!(
            listed
                .iter()
                .all(|(path, _)| !path.contains("link") && !path.starts_with("outside")),
            "{listed:?}"
        );
        ledger.close().await.unwrap();
    }

    async fn get_with_key(app: &Router, path: &str, key: &str) -> axum::response::Response {
        let request = Request::get(path)
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap()
    }

    /// Makes an API key on the settings screen, as the owner does, and
    /// reads it off the page shown then.
    async fn make_api_key(app: &Router, session: &str) -> String {
        let response = post(app, "/settings/api-key", "", Some(session)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let page = body_text(response).await;
        let (_, rest) = page.split_once(r#"<code id="api-key">"#).expect(&page);
        rest.split_once("</code>").unwrap().0.to_string()
    }

    const BACKUP_PATHS: [&str; 3] = [
        "/api/backup/ledger",
        "/api/backup/documents",
        "/api/backup/documents/dnb/tax-summary-2025.pdf",
    ];

    #[tokio::test]
    async fn the_api_key_opens_the_backup() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        file_documents(&ledger);

        let key = make_api_key(&app, &session).await;

        for path in BACKUP_PATHS {
            let response = get_with_key(&app, path, &key).await;
            assert_eq!(response.status(), StatusCode::OK, "{path}");
        }
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_backup_is_refused_without_a_login_or_with_a_wrong_key() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        file_documents(&ledger);
        let key = make_api_key(&app, &session).await;
        // One digit off.
        let (head, last) = key.split_at(key.len() - 1);
        let wrong = format!("{head}{}", if last == "0" { "1" } else { "0" });

        for path in BACKUP_PATHS {
            assert_eq!(
                get(&app, path, None).await.status(),
                StatusCode::UNAUTHORIZED,
                "{path}"
            );
            for wrong in [wrong.as_str(), "", "anything"] {
                let response = get_with_key(&app, path, wrong).await;
                assert_eq!(
                    response.status(),
                    StatusCode::UNAUTHORIZED,
                    "{path} {wrong}"
                );
            }
        }
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_new_api_key_ends_the_old_one() {
        // The notebook is lost: a new key shuts it out of the backup.
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        let old = make_api_key(&app, &session).await;

        let new = make_api_key(&app, &session).await;

        assert_ne!(old, new);
        let response = get_with_key(&app, "/api/backup/ledger", &old).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = get_with_key(&app, "/api/backup/ledger", &new).await;
        assert_eq!(response.status(), StatusCode::OK);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_api_key_opens_nothing_but_the_backup_and_the_conversion() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        let key = make_api_key(&app, &session).await;

        for path in [
            "/",
            "/settings",
            "/second-factor",
            "/api/anything",
            "/api/backupx",
            "/api/conversionx",
            "/api/conversion/x",
            "/api/settings",
            "/api/things-to-do",
        ] {
            let response = get_with_key(&app, path, &key).await;
            assert!(
                matches!(
                    response.status(),
                    StatusCode::SEE_OTHER | StatusCode::UNAUTHORIZED
                ),
                "{path}: {}",
                response.status()
            );
        }
        // Nor dismiss a line of the things to do.
        let response = post_with_key(&app, "/api/things-to-do/backup/dismiss", &key).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        // Nor can it make a key of its own.
        let request = Request::post("/settings/api-key")
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/login");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_login_without_a_password_is_refused_like_a_wrong_one() {
        let (app, ledger, _data) = app().await;
        let request = Request::post("/login")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from("user=owner"))
            .unwrap();

        let response = app.clone().oneshot(request).await.unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let body = body_text(response).await;
        assert!(body.contains("Anmeldung fehlgeschlagen."), "{body}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_app_is_served_at_each_of_its_screens_in_the_devices_language() {
        // US-70: the start screen is the app's; US-16: an account's
        // transactions, also after a reload or from a link.
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;

        for path in [
            "/",
            "/accounts/7",
            "/accounts/7?at=12",
            "/settings",
            "/upload",
            "/to-file",
            "/archive",
            "/archive?account=7",
            "/archive/3",
        ] {
            let response = get(&app, path, Some(&session)).await;
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
            let page = body_text(response).await;
            assert!(page.contains(r#"<div id="main">"#), "{page}");
            assert!(page.contains(r#"<html lang="de">"#), "{page}");
        }
        let norwegian = format!("my_money_language=nb; {session}");
        let page = body_text(get(&app, "/", Some(&norwegian)).await).await;
        assert!(page.contains(r#"<html lang="nb">"#), "{page}");

        let response = get(&app, "/assets/app-dxh1234.js", Some(&session)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(body_text(response).await, "// the app");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_app_and_its_files_want_a_login() {
        let (app, ledger, _data) = app().await;

        for path in ["/", "/accounts/7", "/assets/app-dxh1234.js"] {
            let response = get(&app, path, None).await;
            assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
            assert_eq!(response.headers()[header::LOCATION], "/login", "{path}");
        }
        ledger.close().await.unwrap();
    }

    // US-11, US-12: the things to do.

    use crate::versions::Compare;
    use my_money_types::{ThingToDo, ThingsToDo, Upstream, Version};

    async fn things_to_do(app: &Router, session: &str) -> Vec<ThingToDo> {
        things_to_do_at(app, "/api/things-to-do", session).await
    }

    async fn things_to_do_at(app: &Router, path: &str, session: &str) -> Vec<ThingToDo> {
        let response = get(app, path, Some(session)).await;
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice::<ThingsToDo>(&body_bytes(response).await)
            .unwrap()
            .lines
    }

    #[tokio::test]
    async fn without_a_confirmed_backup_the_things_to_do_remind_of_it() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;

        assert_eq!(
            things_to_do(&app, &session).await,
            [ThingToDo::Backup { days_ago: None }]
        );
        ledger.close().await.unwrap();
    }

    async fn post_with_key(app: &Router, path: &str, key: &str) -> axum::response::Response {
        let request = Request::post(path)
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap()
    }

    #[tokio::test]
    async fn a_backup_confirmed_with_the_api_key_ends_the_reminder() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        let key = make_api_key(&app, &session).await;

        let response = post_with_key(&app, "/api/backup/confirmed", &key).await;

        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(things_to_do(&app, &session).await, []);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_backup_is_not_confirmed_without_the_api_key_or_a_login() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        make_api_key(&app, &session).await;

        let response = post_with_key(&app, "/api/backup/confirmed", "wrong").await;

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            things_to_do(&app, &session).await,
            [ThingToDo::Backup { days_ago: None }]
        );
        ledger.close().await.unwrap();
    }

    async fn dismiss(app: &Router, kind: &str, session: &str) -> axum::response::Response {
        let request = Request::post(format!("/api/things-to-do/{kind}/dismiss"))
            .header(header::COOKIE, session)
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap()
    }

    #[tokio::test]
    async fn a_dismissed_line_stays_away_on_every_device_until_the_server_stops() {
        let (app, ledger, data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        let secret = set_up_totp(&app, &session).await;
        let other_device =
            session_cookie(&log_in_with_code(&app, PASSWORD, &next_code(&secret)).await);

        let response = dismiss(&app, "backup", &session).await;

        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(things_to_do(&app, &session).await, []);
        assert_eq!(things_to_do(&app, &other_device).await, []);

        // Idle, the machine stops; the next use starts the server anew on
        // the same ledger, and the line is back while still due.
        let auth = Auth::new(ledger.clone(), Password::new(PASSWORD.into()).unwrap());
        let restarted = router(
            ledger.clone(),
            auth,
            Versions::unversioned(),
            data.path().join("spa"),
        );
        assert_eq!(
            things_to_do(&restarted, &session).await,
            [ThingToDo::Backup { days_ago: None }]
        );
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn only_a_kind_the_app_has_is_dismissed() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;

        let response = dismiss(&app, "laundry", &session).await;

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(things_to_do(&app, &session).await.len(), 1);
        ledger.close().await.unwrap();
    }

    async fn settings(app: &Router, session: &str) -> Settings {
        let response = get(app, "/api/settings", Some(session)).await;
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice(&body_bytes(response).await).unwrap()
    }

    #[tokio::test]
    async fn the_settings_say_when_the_api_key_was_made_and_the_backup_confirmed_but_not_the_key() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;
        assert_eq!(
            settings(&app, &session).await,
            Settings {
                api_key_made_at: None,
                backup_confirmed_at: None,
                deployed: None,
                upstream: Upstream::Unknown,
            }
        );

        let key = make_api_key(&app, &session).await;
        post_with_key(&app, "/api/backup/confirmed", &key).await;

        let today = time::OffsetDateTime::now_utc().date().to_string();
        let after = settings(&app, &session).await;
        for moment in [&after.api_key_made_at, &after.backup_confirmed_at] {
            let moment = moment.as_deref().unwrap();
            assert!(moment.starts_with(&format!("{today}T")), "{moment}");
            assert!(moment.ends_with('Z'), "{moment}");
        }
        let response = get(&app, "/api/settings", Some(&session)).await;
        assert!(!body_text(response).await.contains(&key));
        ledger.close().await.unwrap();
    }

    // US-77, US-78: the versions.

    const BACKUP_DUE: ThingToDo = ThingToDo::Backup { days_ago: None };

    #[tokio::test]
    async fn an_app_built_from_another_commit_than_the_server_is_told_a_new_version_is_there() {
        let (app, ledger, _data) = deployed_app(Upstream::Same).await;
        let session = full_session(&app).await;

        let older = "/api/things-to-do?app=fedcba9876543210fedcba9876543210fedcba98";
        assert_eq!(
            things_to_do_at(&app, older, &session).await,
            [ThingToDo::Reload, BACKUP_DUE]
        );
        let same = format!("/api/things-to-do?app={DEPLOYED}");
        assert_eq!(things_to_do_at(&app, &same, &session).await, [BACKUP_DUE]);
        // An app that does not know its version: a reload would not change it.
        assert_eq!(things_to_do(&app, &session).await, [BACKUP_DUE]);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_server_not_told_its_version_tells_no_app_to_reload() {
        let (app, ledger, _data) = app().await;
        let session = full_session(&app).await;

        let path = format!("/api/things-to-do?app={DEPLOYED}");
        assert_eq!(things_to_do_at(&app, &path, &session).await, [BACKUP_DUE]);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn commits_not_deployed_are_among_the_things_to_do_with_their_number() {
        let (app, ledger, _data) = deployed_app(Upstream::Behind { commits: 3 }).await;
        let session = full_session(&app).await;

        assert_eq!(
            things_to_do(&app, &session).await,
            [BACKUP_DUE, ThingToDo::Deploy { commits: 3 }]
        );
        assert_eq!(
            dismiss(&app, "deploy", &session).await.status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(things_to_do(&app, &session).await, [BACKUP_DUE]);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_deployed_version_up_to_date_newer_or_not_compared_needs_no_deploy() {
        for upstream in [Upstream::Same, Upstream::Newer, Upstream::Unknown] {
            let (app, ledger, _data) = deployed_app(upstream).await;
            let session = full_session(&app).await;

            assert_eq!(
                things_to_do(&app, &session).await,
                [BACKUP_DUE],
                "{upstream:?}"
            );
            ledger.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn the_settings_show_the_deployed_version_and_how_it_compares_to_github() {
        let (app, ledger, _data) = deployed_app(Upstream::Behind { commits: 3 }).await;
        let session = full_session(&app).await;

        let shown = settings(&app, &session).await;

        assert_eq!(shown.deployed, Some(deployed()));
        assert_eq!(shown.upstream, Upstream::Behind { commits: 3 });
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_reload_line_is_not_dismissed_so_every_old_app_still_sees_it() {
        let (app, ledger, _data) = deployed_app(Upstream::Same).await;
        let session = full_session(&app).await;

        let response = dismiss(&app, "reload", &session).await;

        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let older = "/api/things-to-do?app=fedcba9876543210fedcba9876543210fedcba98";
        assert_eq!(
            things_to_do_at(&app, older, &session).await,
            [ThingToDo::Reload, BACKUP_DUE]
        );
        ledger.close().await.unwrap();
    }
}
