//! The HTTP routes. For now only a start page (US-1) and the login screen
//! (US-2), rendered here as a stopgap: the UI proper is the Dioxus SPA over a
//! JSON API (ADR-0006), which replaces these pages once it has something to
//! show.

use axum::{
    Form, Router,
    extract::{State, rejection::FormRejection},
    http::{StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use serde::Deserialize;

use crate::auth::{self, Auth};
use crate::ledger::Ledger;

/// Every route, behind the login's gate (US-2).
pub fn router(ledger: Ledger, auth: Auth) -> Router {
    Router::new()
        .route("/", get(start_page))
        .with_state(ledger)
        .route(auth::LOGIN_PATH, get(login_screen).post(log_in))
        .with_state(auth.clone())
        .layer(middleware::from_fn_with_state(auth, auth::gate))
}

/// A placeholder until the app has screens: it names the app and says when
/// the ledger was created, which a redeploy that kept the volume leaves alone.
/// German and Norwegian side by side, until the app can switch (US-7).
async fn start_page(State(ledger): State<Ledger>) -> Html<String> {
    let created = ledger
        .created_at()
        .format(time::macros::format_description!(
            "[year]-[month]-[day] [hour]:[minute] UTC"
        ))
        .expect("a UTC timestamp always formats");
    Html(format!(
        r#"<!DOCTYPE html>
<html lang="de">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>my-money</title>
</head>
<body>
<h1>my-money</h1>
<p>Haushaltsbuch angelegt am {created}.</p>
<p lang="nb">Husholdningsregnskapet opprettet {created}.</p>
</body>
</html>
"#
    ))
}

async fn login_screen() -> Html<String> {
    Html(login_page(false))
}

#[derive(Deserialize)]
struct LoginForm {
    password: String,
}

/// The right password starts a session and goes on to the start page; a wrong
/// one shows the login screen again, saying only that the login failed. A
/// form without a password is a wrong one, delay included.
async fn log_in(
    State(auth): State<Auth>,
    form: Result<Form<LoginForm>, FormRejection>,
) -> Response {
    let password = form.map(|Form(form)| form.password).unwrap_or_default();
    match auth.log_in(&password).await {
        Ok(Some(session)) => (
            [(header::SET_COOKIE, auth::session_cookie(&session))],
            Redirect::to("/"),
        )
            .into_response(),
        Ok(None) => (StatusCode::UNAUTHORIZED, Html(login_page(true))).into_response(),
        Err(error) => {
            tracing::error!("Starting a session failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The login screen, after a wrong password with a note that says no more
/// than that the login failed.
fn login_page(failed: bool) -> String {
    let failure = if failed {
        r#"<p role="alert">Anmeldung fehlgeschlagen. / <span lang="nb">Innloggingen mislyktes.</span></p>
"#
    } else {
        ""
    };
    let action = auth::LOGIN_PATH;
    format!(
        r#"<!DOCTYPE html>
<html lang="de">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>my-money</title>
</head>
<body>
<h1>my-money</h1>
{failure}<form method="post" action="{action}">
<label>Passwort / <span lang="nb">Passord</span>
<input type="password" name="password" autocomplete="current-password" required autofocus>
</label>
<button type="submit">Anmelden / <span lang="nb">Logg inn</span></button>
</form>
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Password;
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

    async fn log_in(app: &Router, password: &str) -> axum::response::Response {
        let form = format!("password={}", password.replace(' ', "+"));
        let request = Request::post("/login")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(form))
            .unwrap();
        app.clone().oneshot(request).await.unwrap()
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
    async fn the_right_password_starts_a_session() {
        let (app, ledger, _data) = app().await;

        let response = log_in(&app, PASSWORD).await;

        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/");
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        // Out of reach of scripts, and sent over HTTPS only.
        assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
        assert!(set_cookie.contains("Secure"), "{set_cookie}");

        let response = get(&app, "/", Some(&session_cookie(&response))).await;
        assert_eq!(response.status(), StatusCode::OK);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_start_page_says_when_the_ledger_was_created() {
        // After a redeploy, the same date shows that the volume was kept (US-1).
        let (app, ledger, _data) = app().await;
        let session = session_cookie(&log_in(&app, PASSWORD).await);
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
