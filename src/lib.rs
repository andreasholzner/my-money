//! The my-money server: the ledger and the statement archive on one data
//! directory, served over HTTP (ADR-0007).

pub mod account_number;
pub mod accounts;
pub mod api_key;
pub mod archive;
pub mod auth;
pub mod backup;
pub mod backup_folder;
pub mod beancount;
pub mod categories;
pub mod categorize;
pub mod category;
pub mod config;
pub mod conversion;
pub mod convert;
pub mod exchange_rate;
pub mod filed;
pub mod history;
pub mod http;
pub mod import;
pub mod kmymoney;
pub mod kmymoney_check;
pub mod kmymoney_pairs;
pub mod language;
pub mod ledger;
pub mod local_check;
pub mod mapping;
pub mod missing;
pub mod notebook;
pub mod payee;
pub mod pdf_reader;
pub mod recognition;
pub mod recovery;
pub mod rehearsal;
pub mod report;
pub mod reporting_currency;
pub mod review;
pub mod split;
pub mod statements;
#[cfg(test)]
mod test_app;
pub mod things_to_do;
pub mod to_file;
pub mod totp;
pub mod transfer;
pub mod versions;
pub mod without_statements;
