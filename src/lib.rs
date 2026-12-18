//! The my-money server: the ledger and the statement archive on one data
//! directory, served over HTTP (ADR-0007).

pub mod auth;
pub mod backup;
pub mod config;
pub mod http;
pub mod language;
pub mod ledger;
pub mod recovery;
pub mod service_key;
pub mod totp;
