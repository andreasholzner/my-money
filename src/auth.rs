//! The login (US-2): one password, no accounts. Every request needs a session
//! except the few that lead to one.
//!
//! Sessions are kept in the ledger, so they survive the machine stopping when
//! idle (ADR-0007). The browser holds a random token in a cookie; the ledger
//! holds only its hash, so a copy of the ledger opens nothing.

use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::config::Password;
use crate::ledger::Ledger;

/// Where the login screen is: the way in, open without a session.
pub const LOGIN_PATH: &str = "/login";

/// The cookie that carries the session token.
pub const COOKIE_NAME: &str = "my_money_session";

/// How long a session lasts. Short until sessions per device (US-5).
const SESSION_TTL: Duration = Duration::from_secs(12 * 60 * 60);

/// How long a wrong password is held before it is refused. Attempts are
/// taken one at a time, so this bounds how fast passwords can be guessed.
const FAILURE_DELAY: Duration = Duration::from_secs(1);

/// The password and the sessions it has started.
#[derive(Clone)]
pub struct Auth {
    ledger: Ledger,
    password_hash: [u8; 32],
    failure_delay: Duration,
    session_ttl: Duration,
    /// Held for the whole of a login attempt, so they are taken one at a time.
    attempts: Arc<tokio::sync::Mutex<()>>,
}

/// A session token, as the browser holds it.
pub struct Session {
    pub token: String,
    pub ttl: Duration,
}

impl Auth {
    pub fn new(ledger: Ledger, password: Password) -> Auth {
        Auth {
            ledger,
            password_hash: sha256(password.as_str().as_bytes()),
            failure_delay: FAILURE_DELAY,
            session_ttl: SESSION_TTL,
            attempts: Arc::default(),
        }
    }

    /// How long a wrong password is held before it is refused; tests skip it.
    pub fn with_failure_delay(self, failure_delay: Duration) -> Auth {
        Auth {
            failure_delay,
            ..self
        }
    }

    /// How long a session lasts; tests shorten it.
    pub fn with_session_ttl(self, session_ttl: Duration) -> Auth {
        Auth {
            session_ttl,
            ..self
        }
    }

    /// Starts a session if `password` is the right one; `None` otherwise,
    /// after [`FAILURE_DELAY`].
    pub async fn log_in(&self, password: &str) -> anyhow::Result<Option<Session>> {
        let _one_at_a_time = self.attempts.lock().await;
        // Compared as hashes, so the comparison takes as long whatever the
        // length of either.
        if !bool::from(sha256(password.as_bytes()).ct_eq(&self.password_hash)) {
            tokio::time::sleep(self.failure_delay).await;
            return Ok(None);
        }

        let mut token = [0u8; 32];
        getrandom::getrandom(&mut token)?;
        let token = hex::encode(token);
        let now = OffsetDateTime::now_utc().replace_nanosecond(0)?;
        // Expired sessions are cleared here, the one moment sessions are
        // written anyway. RFC-3339 in UTC to the second sorts as text.
        sqlx::query("DELETE FROM session WHERE expires_at <= ?")
            .bind(now.format(&Rfc3339)?)
            .execute(self.ledger.pool())
            .await?;
        sqlx::query("INSERT INTO session (token_hash, created_at, expires_at) VALUES (?, ?, ?)")
            .bind(sha256(token.as_bytes()).as_slice())
            .bind(now.format(&Rfc3339)?)
            .bind((now + self.session_ttl).format(&Rfc3339)?)
            .execute(self.ledger.pool())
            .await?;
        Ok(Some(Session {
            token,
            ttl: self.session_ttl,
        }))
    }

    /// Whether `token` belongs to a session that has not expired.
    async fn is_valid(&self, token: &str) -> anyhow::Result<bool> {
        let expires_at: Option<String> =
            sqlx::query_scalar("SELECT expires_at FROM session WHERE token_hash = ?")
                .bind(sha256(token.as_bytes()).as_slice())
                .fetch_optional(self.ledger.pool())
                .await?;
        let Some(expires_at) = expires_at else {
            return Ok(false);
        };
        Ok(OffsetDateTime::parse(&expires_at, &Rfc3339)? > OffsetDateTime::now_utc())
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// `Set-Cookie` for `session`: `HttpOnly` so no script reads it, `Secure`
/// because the app is HTTPS only (browsers count `localhost` as secure), and
/// `SameSite=Lax` so a cross-site form cannot post with it.
pub fn session_cookie(session: &Session) -> String {
    format!(
        "{COOKIE_NAME}={}; Max-Age={}; Path=/; HttpOnly; Secure; SameSite=Lax",
        session.token,
        session.ttl.as_secs()
    )
}

/// The session token from the `Cookie` header, if it holds one.
fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (name.trim() == COOKIE_NAME).then(|| value.trim())
        })
}

/// The gate over the whole router. Deny by default: only the login screen is
/// open, so a route added later is locked without anyone remembering to.
/// Without a valid session a page leads to the login screen and an API call
/// is refused.
pub async fn gate(State(auth): State<Auth>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if path == LOGIN_PATH {
        return next.run(request).await;
    }
    if let Some(token) = cookie_token(request.headers()) {
        match auth.is_valid(token).await {
            Ok(true) => return next.run(request).await,
            Ok(false) => {}
            Err(error) => {
                tracing::error!("Checking a session failed: {error:#}");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
    }
    if path == "/api" || path.starts_with("/api/") {
        StatusCode::UNAUTHORIZED.into_response()
    } else {
        Redirect::to(LOGIN_PATH).into_response()
    }
}
