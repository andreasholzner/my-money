//! The JSON API, as the server that serves the SPA answers it. The browser
//! sends the session cookie by itself; an answer that the session is over
//! leads back to the login screen.

use gloo_net::http::Request;
use my_money_types::{
    DEVICE_PATH, Device, OVERVIEW_PATH, Overview, SETTINGS_PATH, STATEMENTS_PATH, Settings,
    THINGS_TO_DO_PATH, TaskKind, ThingsToDo, ThingsToDoQuery, TransactionPage, TransactionQuery,
    UPLOAD_FIELD, Upload, Version, dismiss_path, transactions_path,
};
use serde::de::DeserializeOwned;

/// A call that failed: the screen says so in one sentence.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed;

async fn get<T: DeserializeOwned>(url: &str) -> Result<T, Failed> {
    let response = Request::get(url).send().await.map_err(|_| Failed)?;
    checked(&response)?;
    response.json().await.map_err(|_| Failed)
}

/// `Ok` if `response` succeeded; when the session is over, on the way back to
/// the login screen.
fn checked(response: &gloo_net::http::Response) -> Result<(), Failed> {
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
    Ok(())
}

pub async fn device() -> Result<Device, Failed> {
    get(DEVICE_PATH).await
}

pub async fn overview() -> Result<Overview, Failed> {
    get(OVERVIEW_PATH).await
}

/// The things to do for this app: the server compares the version it was
/// built from with its own (US-77).
pub async fn things_to_do() -> Result<ThingsToDo, Failed> {
    let query = ThingsToDoQuery {
        app: Version::built().map(|version| version.commit),
    };
    let query = serde_urlencoded::to_string(&query).map_err(|_| Failed)?;
    if query.is_empty() {
        get(THINGS_TO_DO_PATH).await
    } else {
        get(&format!("{THINGS_TO_DO_PATH}?{query}")).await
    }
}

/// Dismisses `kind`'s line of the things to do, on every device.
pub async fn dismiss(kind: TaskKind) -> Result<(), Failed> {
    let response = Request::post(&dismiss_path(kind))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

pub async fn settings() -> Result<Settings, Failed> {
    get(SETTINGS_PATH).await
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

/// Uploads `files` as one batch (US-17).
pub async fn upload(files: &web_sys::FileList) -> Result<Upload, Failed> {
    let form = web_sys::FormData::new().map_err(|_| Failed)?;
    for file in (0..files.length()).filter_map(|i| files.get(i)) {
        form.append_with_blob_and_filename(UPLOAD_FIELD, &file, &file.name())
            .map_err(|_| Failed)?;
    }
    let response = Request::post(STATEMENTS_PATH)
        .body(form)
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)?;
    response.json().await.map_err(|_| Failed)
}
