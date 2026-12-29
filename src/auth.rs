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

use crate::api_key::{self, ApiKey};
use crate::backup;
use crate::config::Password;
use crate::conversion;
use crate::kmymoney_pairs;
use crate::ledger::Ledger;
use crate::recovery::{self, RecoveryCode};
use crate::totp::{self, Secret};

/// Where the login screen is: the way in, open without a session.
pub const LOGIN_PATH: &str = "/login";

/// What the phone needs to put the app on its home screen (US-6). Open
/// without a session: browsers fetch the manifest without cookies, and these
/// show no more than the app's name and icon.
pub const MANIFEST_PATH: &str = "/manifest.webmanifest";
pub const ICON_192_PATH: &str = "/icon-192.png";
pub const ICON_512_PATH: &str = "/icon-512.png";
pub const APPLE_TOUCH_ICON_PATH: &str = "/apple-touch-icon.png";

/// Where the device's language is switched (US-7). Open without a session,
/// so the login screen can switch too: it sets no more than the language
/// cookie.
pub const LANGUAGE_PATH: &str = "/language";

/// Every path open without a session: the way in, switching its language,
/// and the home-screen files.
const OPEN_PATHS: [&str; 6] = [
    LOGIN_PATH,
    LANGUAGE_PATH,
    MANIFEST_PATH,
    ICON_192_PATH,
    ICON_512_PATH,
    APPLE_TOUCH_ICON_PATH,
];

/// Where the second factor is set up (US-3): the only page a session opens
/// until it is.
pub const SETUP_PATH: &str = "/second-factor";

/// Where every session on every device is ended at once (US-5).
pub const LOG_OUT_EVERYWHERE_PATH: &str = "/log-out-everywhere";

/// The settings screen (US-8, US-12), a screen of the single-page app, where
/// the API key is made.
pub const SETTINGS_PATH: &str = "/settings";
/// The upload screen (US-17), a screen of the single-page app.
pub const UPLOAD_PATH: &str = "/upload";
/// The list of documents to file (US-19), a screen of the single-page app.
pub const TO_FILE_PATH: &str = "/to-file";
/// The statements filed but not imported (US-23), a screen of the
/// single-page app.
pub const NOT_IMPORTED_PATH: &str = "/not-imported";
/// The statements to read again (US-28), a screen of the single-page app.
pub const READ_AGAIN_PATH: &str = "/read-again";
/// The statements most likely missing (US-30), a screen of the single-page
/// app.
pub const MISSING_PATH: &str = "/missing";
/// The statements flagged (US-34), a screen of the single-page app.
pub const FLAGGED_PATH: &str = "/flagged";
/// The payees (US-37), a screen of the single-page app.
pub const PAYEES_PATH: &str = "/payees";
/// The categories (US-43), a screen of the single-page app.
pub const CATEGORIES_PATH: &str = "/categories";
/// The report of income and spending per category (US-50), a screen of the
/// single-page app.
pub const SPENDING_REPORT_PATH: &str = "/reports/spending";
/// Chosen categories over the years (US-52), a screen of the single-page
/// app.
pub const TRENDS_PATH: &str = "/reports/trends";
/// Every security of every depot (US-61), a screen of the single-page app.
pub const SECURITIES_PATH: &str = "/securities";
/// A security's page (US-60), a screen of the single-page app: the route,
/// as the server declares it.
pub const SECURITY_SCREEN_ROUTE: &str = "/securities/{security_id}";
/// The transactions to review (US-40), a screen of the single-page app.
pub const REVIEW_PATH: &str = "/review";
/// The proposed transfers (US-47), a screen of the single-page app.
pub const TRANSFERS_PATH: &str = "/transfers";
/// The open transfers (US-48), a screen of the single-page app.
pub const OPEN_TRANSFERS_PATH: &str = "/transfers/open";
/// The statement archive (US-20), a screen of the single-page app, also
/// opened at an account's documents, `?account=<id>`.
pub const ARCHIVE_PATH: &str = "/archive";
/// A document of the archive (US-20), a screen of the single-page app: the
/// route, as the server declares it.
pub const ARCHIVED_DOCUMENT_ROUTE: &str = "/archive/{id}";
/// Where a new API key is made, which ends the old one.
pub const API_KEY_PATH: &str = "/settings/api-key";

/// The cookie that carries the session token.
pub const COOKIE_NAME: &str = "my_money_session";

/// How long a session lasts on a device (US-5), counted from the login: so
/// the code is not typed on every visit. A lost device is shut out by
/// logging out everywhere.
const SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// How long a failed login is held before it is refused. Attempts are taken
/// one at a time, so this bounds how fast passwords can be guessed.
const FAILURE_DELAY: Duration = Duration::from_secs(1);

/// The longest the login stays locked after wrong codes (US-3). A wrong code
/// with the right password locks every login, the right one too, for 1 s,
/// then twice as long with each wrong code in a row up to this. So whoever
/// has the password cannot try all codes within days: at about one try in
/// 5 min, a 1-in-333,333 chance per try (three codes count at any moment)
/// takes years. Locked, a login is refused like any failed one, so it does
/// not show that the password was right; and only someone who has the
/// password can lock the owner out.
const MAX_LOCKOUT: Duration = Duration::from_secs(5 * 60);

/// The password and the sessions it has started.
#[derive(Clone)]
pub struct Auth {
    ledger: Ledger,
    password_hash: [u8; 32],
    failure_delay: Duration,
    session_ttl: Duration,
    /// Held for the whole of a login attempt or a setup of the second
    /// factor, so they are taken one at a time. Kept in memory only: an
    /// attacker keeps the machine awake anyway.
    attempts: Arc<tokio::sync::Mutex<Lockout>>,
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

    /// The ledger the sessions and the API key are kept in.
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    /// How long a failed login is held before it is refused; tests skip it.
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

    /// Starts a session if `password` is the right one and, once the second
    /// factor is set up, `code` is a current code not used before (US-3) or
    /// a recovery code not used before (US-4);
    /// `None` otherwise, or while wrong codes keep the login locked, after
    /// [`FAILURE_DELAY`].
    pub async fn log_in(&self, password: &str, code: &str) -> anyhow::Result<Option<Session>> {
        let mut lockout = self.attempts.lock().await;
        // Compared as hashes, so the comparison takes as long whatever the
        // length of either. The code is checked only after the password and
        // outside a lockout, so neither a wrong password nor a locked login
        // uses up a code, nor a recovery code; a wrong recovery code locks
        // like a wrong code.
        let password_is_right = bool::from(sha256(password.as_bytes()).ct_eq(&self.password_hash));
        let locked = lockout.is_on();
        if !(password_is_right && !locked && self.use_code(code).await?) {
            if password_is_right && !locked {
                lockout.after_wrong_code();
            }
            tokio::time::sleep(self.failure_delay).await;
            return Ok(None);
        }
        *lockout = Lockout::default();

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

    /// Whether `code` passes the second factor, using it up: true if it is
    /// not set up, else if `code` is current and of a later time step than
    /// the last code used, or is a recovery code not used before (US-4).
    async fn use_code(&self, code: &str) -> anyhow::Result<bool> {
        let set_up: Option<(Vec<u8>, Option<i64>)> =
            sqlx::query_as("SELECT secret, last_step FROM totp WHERE confirmed_at IS NOT NULL")
                .fetch_optional(self.ledger.pool())
                .await?;
        let Some((secret, last_step)) = set_up else {
            return Ok(true);
        };
        if let Some(recovery_code) = RecoveryCode::from_typed(code) {
            let used = sqlx::query("DELETE FROM recovery_code WHERE code_hash = ?")
                .bind(recovery_code.hash().as_slice())
                .execute(self.ledger.pool())
                .await?;
            return Ok(used.rows_affected() == 1);
        }
        let Some(step) = totp::matching_step(&Secret::from_bytes(secret), code, totp::unix_now())
        else {
            return Ok(false);
        };
        let step = i64::try_from(step)?;
        if last_step.is_some_and(|last| step <= last) {
            return Ok(false);
        }
        sqlx::query("UPDATE totp SET last_step = ?")
            .bind(step)
            .execute(self.ledger.pool())
            .await?;
        Ok(true)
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

    /// The secret to set up the second factor with, created the first time it
    /// is asked for and the same after that; `None` once it is set up, so it
    /// is shown only until then.
    pub async fn secret_to_set_up(&self) -> anyhow::Result<Option<Secret>> {
        sqlx::query("INSERT OR IGNORE INTO totp (id, secret) VALUES (1, ?)")
            .bind(Secret::generate()?.as_bytes())
            .execute(self.ledger.pool())
            .await?;
        let (secret, set_up): (Vec<u8>, bool) =
            sqlx::query_as("SELECT secret, confirmed_at IS NOT NULL FROM totp")
                .fetch_one(self.ledger.pool())
                .await?;
        Ok((!set_up).then(|| Secret::from_bytes(secret)))
    }

    /// Sets up the second factor if `code` is the authenticator app's current
    /// code for the secret being set up, and returns the recovery codes made
    /// for it (US-4), which are not to be had again; `None` if it is not, or
    /// if the second factor is set up already. Every session but
    /// `session_token`'s ends with it: they were started with the password
    /// alone.
    pub async fn confirm_totp(
        &self,
        code: &str,
        session_token: &str,
    ) -> anyhow::Result<Option<Vec<RecoveryCode>>> {
        // Not while a login is under way: one started with the password
        // alone could add its session after the others were ended.
        let _no_login_meanwhile = self.attempts.lock().await;
        let Some(secret) = self.secret_to_set_up().await? else {
            return Ok(None);
        };
        let Some(step) = totp::matching_step(&secret, code, totp::unix_now()) else {
            return Ok(None);
        };
        let now = OffsetDateTime::now_utc().replace_nanosecond(0)?;
        let mut db_tx = self.ledger.pool().begin().await?;
        let confirmed = sqlx::query(
            "UPDATE totp SET confirmed_at = ?, last_step = ? WHERE confirmed_at IS NULL AND secret = ?",
        )
        .bind(now.format(&Rfc3339)?)
        .bind(i64::try_from(step)?)
        .bind(secret.as_bytes())
        .execute(&mut *db_tx)
        .await?;
        if confirmed.rows_affected() != 1 {
            return Ok(None);
        }
        let recovery_codes = (0..recovery::COUNT)
            .map(|_| RecoveryCode::generate())
            .collect::<Result<Vec<_>, _>>()?;
        for recovery_code in &recovery_codes {
            sqlx::query("INSERT INTO recovery_code (code_hash) VALUES (?)")
                .bind(recovery_code.hash().as_slice())
                .execute(&mut *db_tx)
                .await?;
        }
        sqlx::query("DELETE FROM session WHERE token_hash != ?")
            .bind(sha256(session_token.as_bytes()).as_slice())
            .execute(&mut *db_tx)
            .await?;
        db_tx.commit().await?;
        Ok(Some(recovery_codes))
    }

    /// Ends every session on every device (US-5), this one too: for a lost
    /// or stolen device, whose session would otherwise last for weeks.
    pub async fn end_all_sessions(&self) -> anyhow::Result<()> {
        // Not while a login is under way, which could add its session after
        // the others were ended.
        let _no_login_meanwhile = self.attempts.lock().await;
        sqlx::query("DELETE FROM session")
            .execute(self.ledger.pool())
            .await?;
        Ok(())
    }

    /// Makes a new API key (US-8), which ends the one before it. Only its
    /// hash is kept: the key is not to be had again.
    pub async fn make_api_key(&self) -> anyhow::Result<ApiKey> {
        let key = ApiKey::generate()?;
        let now = OffsetDateTime::now_utc().replace_nanosecond(0)?;
        sqlx::query("INSERT OR REPLACE INTO api_key (id, key_hash, created_at) VALUES (1, ?, ?)")
            .bind(api_key::hash(key.as_str()).as_slice())
            .bind(now.format(&Rfc3339)?)
            .execute(self.ledger.pool())
            .await?;
        Ok(key)
    }

    /// When the API key was made; `None` if none has been.
    pub async fn api_key_made_at(&self) -> anyhow::Result<Option<OffsetDateTime>> {
        let made_at: Option<String> = sqlx::query_scalar("SELECT created_at FROM api_key")
            .fetch_optional(self.ledger.pool())
            .await?;
        Ok(made_at
            .map(|made_at| OffsetDateTime::parse(&made_at, &Rfc3339))
            .transpose()?)
    }

    /// Whether `key` is the API key.
    async fn is_api_key(&self, key: &str) -> anyhow::Result<bool> {
        let kept: Option<Vec<u8>> = sqlx::query_scalar("SELECT key_hash FROM api_key")
            .fetch_optional(self.ledger.pool())
            .await?;
        Ok(kept.is_some_and(|kept| bool::from(kept.ct_eq(&api_key::hash(key)[..]))))
    }

    /// Whether the second factor is set up, so a login needs a code.
    pub async fn totp_is_set_up(&self) -> anyhow::Result<bool> {
        let set_up: Option<bool> = sqlx::query_scalar("SELECT confirmed_at IS NOT NULL FROM totp")
            .fetch_optional(self.ledger.pool())
            .await?;
        Ok(set_up.unwrap_or(false))
    }
}

/// Wrong codes typed with the right password since the last login that
/// worked, and until when they keep the login locked.
#[derive(Default)]
struct Lockout {
    wrong_codes: u32,
    until: Option<tokio::time::Instant>,
}

impl Lockout {
    fn is_on(&self) -> bool {
        self.until
            .is_some_and(|until| tokio::time::Instant::now() < until)
    }

    /// Locks for 1 s after the first wrong code, then twice as long with
    /// each one more, up to [`MAX_LOCKOUT`].
    fn after_wrong_code(&mut self) {
        self.wrong_codes = self.wrong_codes.saturating_add(1);
        let doublings = (self.wrong_codes - 1).min(16);
        let lockout = Duration::from_secs(1 << doublings).min(MAX_LOCKOUT);
        self.until = Some(tokio::time::Instant::now() + lockout);
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// `Set-Cookie` for `session`: `HttpOnly` so no script reads it, `Secure`
/// because the app is HTTPS only (browsers count `localhost` as secure), and
/// `SameSite=Lax` so a cross-site form cannot post with it.
pub fn session_cookie(session: &Session) -> String {
    cookie(&session.token, session.ttl)
}

/// `Set-Cookie` that makes the browser drop the session cookie (US-5).
pub fn expired_session_cookie() -> String {
    cookie("", Duration::ZERO)
}

/// The session cookie's one format: the browser drops a cookie only when
/// these attributes match the ones it was set with.
fn cookie(token: &str, max_age: Duration) -> String {
    format!(
        "{COOKIE_NAME}={token}; Max-Age={}; Path=/; HttpOnly; Secure; SameSite=Lax",
        max_age.as_secs()
    )
}

/// The session token from the `Cookie` header, if it holds one.
pub fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    cookie_value(headers, COOKIE_NAME)
}

/// How long a device remembers a choice of its own, such as its language:
/// ten years, as good as for good.
const DEVICE_CHOICE_MAX_AGE_SECS: u64 = 10 * 365 * 24 * 60 * 60;

/// `Set-Cookie` that makes the device remember `value` as its choice
/// `name`, with the session cookie's attributes: no script needs to read it.
pub fn device_choice_cookie(name: &str, value: &str) -> String {
    format!(
        "{name}={value}; Max-Age={DEVICE_CHOICE_MAX_AGE_SECS}; Path=/; HttpOnly; Secure; SameSite=Lax"
    )
}

/// The value of the cookie `name` from the `Cookie` header, if it holds one.
pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| {
            let (cookie, value) = pair.split_once('=')?;
            (cookie.trim() == name).then(|| value.trim())
        })
}

/// The key a program sends as `Authorization: Bearer <key>`, if any.
fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

/// The gate over the whole router. Deny by default: only the login screen, its
/// language switch and the home-screen files are open, so a route added later is locked without
/// anyone remembering to.
/// Without a valid session a page leads to the login screen and an API call
/// is refused; the backup, the conversion and the check against KMyMoney
/// also open to the API key (US-8, US-13, US-29). Until the
/// second factor is set up, a session opens only its setup: the password
/// alone is not to open the app for longer than that.
pub async fn gate(State(auth): State<Auth>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if OPEN_PATHS.contains(&path) {
        return next.run(request).await;
    }
    let is_api = path == "/api" || path.starts_with("/api/");
    // The API key opens the routes of the owner's programs and nothing else:
    // the backup (US-8), the conversion from KMyMoney (US-13) and the check
    // against it (US-29). Sent with
    // any other route it counts for nothing: that route wants a session.
    if (path.starts_with(backup::PATH_PREFIX)
        || path == conversion::PATH
        || path == kmymoney_pairs::PATH)
        && let Some(key) = bearer_token(request.headers())
    {
        return match auth.is_api_key(key).await {
            Ok(true) => next.run(request).await,
            Ok(false) => StatusCode::UNAUTHORIZED.into_response(),
            Err(error) => {
                tracing::error!("Checking the API key failed: {error:#}");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        };
    }
    let session = match cookie_token(request.headers()) {
        Some(token) => auth.is_valid(token).await,
        None => Ok(false),
    };
    match session {
        Ok(true) => {}
        Ok(false) if is_api => return StatusCode::UNAUTHORIZED.into_response(),
        Ok(false) => return Redirect::to(LOGIN_PATH).into_response(),
        Err(error) => {
            tracing::error!("Checking a session failed: {error:#}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    }
    if path == SETUP_PATH {
        return next.run(request).await;
    }
    match auth.totp_is_set_up().await {
        Ok(true) => next.run(request).await,
        Ok(false) if is_api => StatusCode::FORBIDDEN.into_response(),
        Ok(false) => Redirect::to(SETUP_PATH).into_response(),
        Err(error) => {
            tracing::error!("Checking the second factor failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
