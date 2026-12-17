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
