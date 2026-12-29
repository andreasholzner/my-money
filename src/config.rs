//! Where the server keeps its data and where it listens, from the
//! environment.

use std::net::SocketAddr;
use std::path::PathBuf;

/// The data directory: the ledger and the statement archive. On Fly.io the
/// volume, `/data`.
pub const DATA_DIR_ENV_VAR: &str = "MY_MONEY_DATA_DIR";
pub const DEFAULT_DATA_DIR: &str = "./data";

/// The address to listen on, as `IP:port`.
pub const BIND_ADDR_ENV_VAR: &str = "MY_MONEY_BIND_ADDR";
pub const DEFAULT_BIND_ADDR: ([u8; 4], u16) = ([127, 0, 0, 1], 3000);

/// The one password that opens the app (US-2). On Fly.io a secret.
pub const PASSWORD_ENV_VAR: &str = "MY_MONEY_PASSWORD";

/// The single-page app's built bundle (ADR-0006): its `index.html` and its
/// `assets/`. In the image, `/app/spa`.
pub const SPA_DIR_ENV_VAR: &str = "MY_MONEY_SPA_DIR";
/// Where `dx build --release` puts the bundle, from the repository's root.
pub const DEFAULT_SPA_DIR: &str = "./target/dx/my-money-ui/release/web/public";

/// The repository on GitHub the app is deployed from (US-78): public, so
/// asked without a token.
pub const GITHUB_REPOSITORY: &str = "andreasholzner/my-money";

/// GitHub's REST API (US-78): for tests, something else to ask in its place.
pub const GITHUB_API_ENV_VAR: &str = "MY_MONEY_GITHUB_API";
pub const DEFAULT_GITHUB_API: &str = "https://api.github.com";

/// `MY_MONEY_GITHUB_API`, or GitHub's own.
pub fn github_api() -> String {
    std::env::var(GITHUB_API_ENV_VAR).unwrap_or_else(|_| DEFAULT_GITHUB_API.to_string())
}

pub const NORGES_BANK_API_ENV_VAR: &str = "MY_MONEY_NORGES_BANK_API";

/// `MY_MONEY_NORGES_BANK_API`, or Norges Bank's own (US-45).
pub fn norges_bank_api() -> String {
    std::env::var(NORGES_BANK_API_ENV_VAR)
        .unwrap_or_else(|_| crate::exchange_rate::NORGES_BANK_API.to_string())
}

pub const YAHOO_FINANCE_API_ENV_VAR: &str = "MY_MONEY_YAHOO_FINANCE_API";

/// `MY_MONEY_YAHOO_FINANCE_API`, or Yahoo Finance's own (US-59).
pub fn yahoo_finance_api() -> String {
    std::env::var(YAHOO_FINANCE_API_ENV_VAR)
        .unwrap_or_else(|_| crate::online_price::YAHOO_FINANCE_API.to_string())
}

/// `MY_MONEY_SPA_DIR`, or where `dx build --release` puts the bundle.
pub fn spa_dir() -> PathBuf {
    std::env::var(SPA_DIR_ENV_VAR)
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_SPA_DIR))
}

/// `MY_MONEY_DATA_DIR`, or `./data`.
pub fn data_dir() -> PathBuf {
    std::env::var(DATA_DIR_ENV_VAR)
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_DATA_DIR))
}

/// `MY_MONEY_BIND_ADDR`, or loopback when it is unset or empty.
pub fn bind_addr() -> Result<SocketAddr, InvalidBindAddr> {
    resolve_bind_addr(std::env::var(BIND_ADDR_ENV_VAR).ok())
}

/// `MY_MONEY_PASSWORD`, which must be set: the app refuses to start without
/// one rather than run open.
pub fn password() -> Result<Password, MissingPassword> {
    Password::new(std::env::var(PASSWORD_ENV_VAR).unwrap_or_default())
}

/// The password that opens the app: never empty.
#[derive(Clone)]
pub struct Password(String);

impl Password {
    /// Refuses an empty or blank password: it is the same as none, and the
    /// app must not start open to anyone because a secret was forgotten.
    pub fn new(password: String) -> Result<Password, MissingPassword> {
        if password.trim().is_empty() {
            return Err(MissingPassword);
        }
        Ok(Password(password))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// No password is configured.
#[derive(Debug, thiserror::Error)]
#[error("{PASSWORD_ENV_VAR} is not set or is blank; the app refuses to start without a password")]
pub struct MissingPassword;

/// A configured listen address that is not an `IP:port`.
#[derive(Debug, thiserror::Error)]
#[error("{BIND_ADDR_ENV_VAR} must be an IP:port such as 0.0.0.0:3000, got {0:?}")]
pub struct InvalidBindAddr(String);

/// Loopback by default, so a run on the notebook is never reachable from the
/// network by accident; the container opts in. Something set but unparseable
/// refuses the boot rather than falling back.
fn resolve_bind_addr(configured: Option<String>) -> Result<SocketAddr, InvalidBindAddr> {
    match configured.filter(|value| !value.is_empty()) {
        None => Ok(SocketAddr::from(DEFAULT_BIND_ADDR)),
        Some(value) => value.parse().map_err(|_| InvalidBindAddr(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listens_on_loopback_unless_configured() {
        // A run on the notebook is never reachable from the network by accident.
        assert_eq!(
            resolve_bind_addr(None).unwrap().to_string(),
            "127.0.0.1:3000"
        );
        assert_eq!(
            resolve_bind_addr(Some(String::new())).unwrap().to_string(),
            "127.0.0.1:3000"
        );
    }

    #[test]
    fn listens_where_configured() {
        let addr = resolve_bind_addr(Some("0.0.0.0:8080".into())).unwrap();
        assert_eq!(addr.to_string(), "0.0.0.0:8080");
    }

    #[test]
    fn refuses_an_address_that_is_not_ip_and_port() {
        // A typo must stop the boot, not leave the deployed app unreachable.
        assert!(resolve_bind_addr(Some("localhost".into())).is_err());
        assert!(resolve_bind_addr(Some("0.0.0.0".into())).is_err());
    }
}
