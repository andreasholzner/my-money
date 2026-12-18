//! The JSON API, as the server that serves the SPA answers it. The browser
//! sends the session cookie by itself; an answer that the session is over
//! leads back to the login screen.

use gloo_net::http::Request;
use my_money_types::{
    DEVICE_PATH, Device, OVERVIEW_PATH, Overview, TransactionPage, TransactionQuery,
    transactions_path,
};
use serde::de::DeserializeOwned;

/// A call that failed: the screen says so in one sentence.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed;

async fn get<T: DeserializeOwned>(url: &str) -> Result<T, Failed> {
    let response = Request::get(url).send().await.map_err(|_| Failed)?;
    if response.status() == 401 {
        // The session ended, on this device or everywhere (US-5).
        if let Some(window) = web_sys::window() {
            let _ = window.location().set_href("/login");
        }
        return Err(Failed);
    }
    if !response.ok() {
        return Err(Failed);
    }
    response.json().await.map_err(|_| Failed)
}

pub async fn device() -> Result<Device, Failed> {
    get(DEVICE_PATH).await
}

pub async fn overview() -> Result<Overview, Failed> {
    get(OVERVIEW_PATH).await
}

pub async fn transactions(
    account_id: i64,
    query: &TransactionQuery,
) -> Result<TransactionPage, Failed> {
    let query = serde_urlencoded::to_string(query).map_err(|_| Failed)?;
    let path = transactions_path(account_id);
    if query.is_empty() {
        get(&path).await
    } else {
        get(&format!("{path}?{query}")).await
    }
}
