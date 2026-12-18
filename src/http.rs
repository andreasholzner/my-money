//! The HTTP routes. For now only a start page (US-1), the login screen
//! (US-2), the second factor's setup (US-3, US-4), logging out everywhere
//! (US-5) and what the phone needs to add the app to its home screen (US-6),
//! rendered here as a stopgap: the UI proper is the Dioxus SPA over a
//! JSON API (ADR-0006), which replaces these pages once it has something to
//! show.

use axum::{
    Form, Router,
    extract::{State, rejection::FormRejection},
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use serde::Deserialize;

use crate::auth::{self, Auth};
use crate::ledger::Ledger;
use crate::recovery::RecoveryCode;
use crate::totp::Secret;

/// Every route, behind the login's gate (US-2).
pub fn router(ledger: Ledger, auth: Auth) -> Router {
    Router::new()
        .route("/", get(start_page))
        .with_state(ledger)
        .route(auth::LOGIN_PATH, get(login_screen).post(log_in))
        .route(auth::SETUP_PATH, get(setup_screen).post(set_up))
        .route(auth::LOG_OUT_EVERYWHERE_PATH, post(log_out_everywhere))
        .with_state(auth.clone())
        .route(auth::MANIFEST_PATH, get(manifest))
        .route(auth::ICON_192_PATH, get(|| png(ICON_192)))
        .route(auth::ICON_512_PATH, get(|| png(ICON_512)))
        .route(auth::APPLE_TOUCH_ICON_PATH, get(|| png(APPLE_TOUCH_ICON)))
        .layer(middleware::from_fn_with_state(auth, auth::gate))
}

/// A placeholder until the app has screens: it names the app and says when
/// the ledger was created, which a redeploy that kept the volume leaves alone.
/// German and Norwegian side by side, until the app can switch (US-7). It
/// also holds the one action that ends the sessions on all devices (US-5).
async fn start_page(State(ledger): State<Ledger>) -> Html<String> {
    let created = ledger
        .created_at()
        .format(time::macros::format_description!(
            "[year]-[month]-[day] [hour]:[minute] UTC"
        ))
        .expect("a UTC timestamp always formats");
    let log_out_everywhere = auth::LOG_OUT_EVERYWHERE_PATH;
    Html(page(&format!(
        r#"<h1>my-money</h1>
<p>Haushaltsbuch angelegt am {created}.</p>
<p lang="nb">Husholdningsregnskapet opprettet {created}.</p>
<form method="post" action="{log_out_everywhere}">
<button type="submit">Auf allen Geräten abmelden / <span lang="nb">Logg ut på alle enheter</span></button>
</form>
"#
    )))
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
  "name": "my-money",
  "short_name": "my-money",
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
/// home screen from whichever screen is open.
fn page(body: &str) -> String {
    format!("{PAGE_HEAD}{body}</body>\n</html>\n")
}

const PAGE_HEAD: &str = r##"<!DOCTYPE html>
<html lang="de">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>my-money</title>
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
</style>
</head>
<body>
"##;

async fn login_screen(State(auth): State<Auth>) -> Response {
    match auth.totp_is_set_up().await {
        Ok(asks_for_code) => Html(login_page(asks_for_code, false)).into_response(),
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
                Html(login_page(asks_for_code, true)),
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
fn login_page(asks_for_code: bool, failed: bool) -> String {
    let failure = if failed {
        r#"<p role="alert">Anmeldung fehlgeschlagen. / <span lang="nb">Innloggingen mislyktes.</span></p>
"#
    } else {
        ""
    };
    // A recovery code (US-4) goes into the same field: digits too.
    let code = if asks_for_code {
        r#"<label>Code oder Wiederherstellungscode / <span lang="nb">Kode eller gjenopprettingskode</span>
<input type="text" name="code" inputmode="numeric" autocomplete="one-time-code" required>
</label>
"#
    } else {
        ""
    };
    let action = auth::LOGIN_PATH;
    page(&format!(
        r#"<h1>my-money</h1>
{failure}<form method="post" action="{action}">
<label>Passwort / <span lang="nb">Passord</span>
<input type="password" name="password" autocomplete="current-password" required autofocus>
</label>
{code}<button type="submit">Anmelden / <span lang="nb">Logg inn</span></button>
</form>
"#
    ))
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
async fn setup_screen(State(auth): State<Auth>) -> Response {
    match auth.secret_to_set_up().await {
        Ok(Some(secret)) => (NO_STORE, Html(setup_page(&secret, false))).into_response(),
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
    headers: HeaderMap,
    form: Result<Form<CodeForm>, FormRejection>,
) -> Response {
    let code = form.map(|Form(form)| form.code).unwrap_or_default();
    // The gate let the request through, so it carries a session.
    let session_token = auth::cookie_token(&headers).unwrap_or_default();
    let secret_again = match auth.confirm_totp(&code, session_token).await {
        Ok(Some(recovery_codes)) => {
            return (NO_STORE, Html(recovery_codes_page(&recovery_codes))).into_response();
        }
        Ok(None) => auth.secret_to_set_up().await,
        Err(error) => Err(error),
    };
    match secret_again {
        Ok(Some(secret)) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            NO_STORE,
            Html(setup_page(&secret, true)),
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
fn setup_page(secret: &Secret, failed: bool) -> String {
    let failure = if failed {
        r#"<p role="alert">Der Code stimmt nicht. / <span lang="nb">Koden stemmer ikke.</span></p>
"#
    } else {
        ""
    };
    let qr = secret.qr_svg();
    let shown = secret.to_base32();
    let action = auth::SETUP_PATH;
    page(&format!(
        r#"<h1>Zweiter Faktor / <span lang="nb">Andre faktor</span></h1>
<p>Den QR-Code mit der Authenticator-App scannen und den Code bestätigen, den sie zeigt.</p>
<p lang="nb">Skann QR-koden med autentiseringsappen og bekreft koden den viser.</p>
{qr}
<p>Schlüssel zum Eintippen / <span lang="nb">Nøkkel for å skrive inn</span>: <code id="secret">{shown}</code></p>
{failure}<form method="post" action="{action}">
<label>Code / <span lang="nb">Kode</span>
<input type="text" name="code" inputmode="numeric" autocomplete="one-time-code" required autofocus>
</label>
<button type="submit">Bestätigen / <span lang="nb">Bekreft</span></button>
</form>
"#
    ))
}

/// The recovery codes, shown once right after the second factor is set up:
/// to write down and keep away from the phone.
fn recovery_codes_page(recovery_codes: &[RecoveryCode]) -> String {
    let items: String = recovery_codes
        .iter()
        .map(|code| format!("<li><code>{}</code></li>\n", code.to_shown()))
        .collect();
    page(&format!(
        r#"<h1>Wiederherstellungscodes / <span lang="nb">Gjenopprettingskoder</span></h1>
<p>Der zweite Faktor ist eingerichtet. Diese Codes jetzt aufschreiben und getrennt vom Handy aufbewahren: Sie werden nur dieses eine Mal gezeigt. Ist das Handy verloren, ersetzt jeder Code den Code der Authenticator-App für genau eine Anmeldung.</p>
<p lang="nb">Den andre faktoren er satt opp. Skriv ned disse kodene nå og oppbevar dem atskilt fra telefonen: De vises bare denne ene gangen. Hvis telefonen er borte, erstatter hver kode koden fra autentiseringsappen for nøyaktig én innlogging.</p>
<ol id="recovery-codes">
{items}</ol>
<p><a href="/">Weiter / <span lang="nb">Videre</span></a></p>
"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Password;
    use crate::totp::{Secret, code_at, unix_now};
    use axum::{body::Body, http::Request, http::StatusCode, http::header};
    use tower::ServiceExt;

    const PASSWORD: &str = "correct horse battery staple";

    async fn app() -> (Router, Ledger, tempfile::TempDir) {
        app_with(|auth| auth).await
    }

    async fn app_with(configure: impl FnOnce(Auth) -> Auth) -> (Router, Ledger, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        let auth = Auth::new(ledger.clone(), Password::new(PASSWORD.into()).unwrap())
            .with_failure_delay(std::time::Duration::ZERO);
        (router(ledger.clone(), configure(auth)), ledger, data)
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
    async fn the_start_page_offers_to_log_out_everywhere() {
        // The one action that ends every session (US-5), at hand on any device.
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        set_up_totp(&app, &session).await;

        let body = body_text(get(&app, "/", Some(&session)).await).await;

        assert!(
            body.contains(r#"<form method="post" action="/log-out-everywhere">"#),
            "{body}"
        );
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_start_page_says_when_the_ledger_was_created() {
        // After a redeploy, the same date shows that the volume was kept (US-1).
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
        set_up_totp(&app, &session).await;
        let created_on = ledger.created_at().date().to_string(); // e.g. 2026-12-17

        let response = get(&app, "/", Some(&session)).await;

        let body = body_text(response).await;
        assert!(body.contains(&created_on), "{body}");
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
                "<style>",
            ] {
                assert!(page.contains(expected), "{expected} missing in {page}");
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
}
