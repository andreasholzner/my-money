//! The HTTP routes. For now only a start page (US-1), rendered here as a
//! stopgap: the UI proper is the Dioxus SPA over a JSON API (ADR-0006), which
//! replaces this page once it has something to show.

use axum::{Router, extract::State, response::Html, routing::get};

use crate::ledger::Ledger;

pub fn router(ledger: Ledger) -> Router {
    Router::new().route("/", get(start_page)).with_state(ledger)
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request, http::StatusCode};
    use tower::ServiceExt;

    #[tokio::test]
    async fn the_start_page_says_when_the_ledger_was_created() {
        // After a redeploy, the same date shows that the volume was kept.
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        let created_on = ledger.created_at().date().to_string(); // e.g. 2026-12-17

        let response = router(ledger.clone())
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains(&created_on), "{body}");
        ledger.close().await.unwrap();
    }
}
