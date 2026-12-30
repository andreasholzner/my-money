//! The JSON API, as the server that serves the SPA answers it. The browser
//! sends the session cookie by itself; an answer that the session is over
//! leads back to the login screen.

use gloo_net::http::Request;
use my_money_types::{
    ARCHIVE_PATH, Acceptance, AccountNumber, AccountRename, Archive, ArchivedDocument,
    CATEGORIES_PATH, CategoryChoice, CategoryChoices, CategoryMerge, CategoryNames, CategorySet,
    CategoryTree, Check, Closing, DEVICE_PATH, DepotChoice, Device, FILING_MANY_PATH, FLAGGED_PATH,
    FileAs, FileMany, FiledMany, FilingProblem, FlaggedStatements, MISSING_PATH, MissingStatements,
    NOT_IMPORTED_PATH, NameProblem, NotImported, NumberProblem, OPEN_TRANSFERS_PATH, OVERVIEW_PATH,
    OpenTransfers, Overview, OverviewQuery, PAYEE_LIST_PATH, PAYEES_PATH, PROPOSED_TRANSFERS_PATH,
    PartChoice, PayeeChoice, PayeeGeneric, PayeeList, PayeeMerge, PayeeName, Payees,
    ProposedTransfers, READ_AGAIN_PATH, REPORTING_CURRENCY_PATH, RESULT_CATEGORY_PATH,
    REVIEW_CONFIRMED_PATH, REVIEW_PATH, ReadAgain, ReportingCurrency, Review, ReviewConfirmation,
    SETTINGS_PATH, STATEMENTS_PATH, Settings, SplitLine, SplitParts, SplitSet, THINGS_TO_DO_PATH,
    TO_FILE_PATH, TaskKind, ThingsToDo, ThingsToDoQuery, ToFile, ToReadAgain, TransactionPage,
    TransactionQuery, TransferCandidates, TransferJoin, TransferTo, UPLOAD_FIELD, Upload, Version,
    WithoutStatements, accepted_path, account_depot_path, account_name_path, account_number_path,
    category_merge_path, category_path, category_tree_path, closing_path, dismiss_path,
    document_path, filing_path, not_transfer_path, payee_generic_path, payee_merge_path,
    payee_name_path, payee_path, split_path, transactions_path, transfer_candidates_path,
    transfer_path, transfer_to_path, without_statements_path,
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
        back_to_login();
        return Err(Failed);
    }
    if !response.ok() {
        return Err(Failed);
    }
    Ok(())
}

/// The session ended, on this device or everywhere (US-5): to the login.
fn back_to_login() {
    if let Some(window) = web_sys::window() {
        let _ = window.location().set_href("/login");
    }
}

pub async fn device() -> Result<Device, Failed> {
    get(DEVICE_PATH).await
}

/// The overview, its net worth in `currency` too (US-53).
pub async fn overview(currency: ReportingCurrency) -> Result<Overview, Failed> {
    let query = serde_urlencoded::to_string(OverviewQuery { currency }).map_err(|_| Failed)?;
    get(&format!("{OVERVIEW_PATH}?{query}")).await
}

/// Every security of every depot, the total over all depots in `currency`
/// (US-61).
pub async fn securities(currency: ReportingCurrency) -> Result<my_money_types::Securities, Failed> {
    let query = serde_urlencoded::to_string(my_money_types::SecuritiesQuery { currency })
        .map_err(|_| Failed)?;
    get(&format!("{}?{query}", my_money_types::SECURITIES_PATH)).await
}

/// The securities' value and cost basis over the days `query` asks for
/// (US-62).
pub async fn securities_graph(
    query: my_money_types::SecuritiesGraphQuery,
) -> Result<my_money_types::SecuritiesGraph, Failed> {
    let query = serde_urlencoded::to_string(query).map_err(|_| Failed)?;
    get(&format!(
        "{}?{query}",
        my_money_types::SECURITIES_GRAPH_PATH
    ))
    .await
}

/// A security's page (US-60).
pub async fn security(id: i64) -> Result<my_money_types::SecurityPage, Failed> {
    get(&my_money_types::security_path(id)).await
}

/// Enters the price of `day` (`YYYY-MM-DD`) of the security `id` by hand,
/// or changes it (US-60); the problem with it, if the server names one.
pub async fn enter_price(
    id: i64,
    day: &str,
    entry: &my_money_types::PriceEntry,
) -> Result<(), Option<my_money_types::PriceProblem>> {
    let response = Request::put(&my_money_types::entered_price_path(id, day))
        .json(entry)
        .map_err(|_| None)?
        .send()
        .await
        .map_err(|_| None)?;
    if response.status() == 422 {
        return Err(response.json().await.ok());
    }
    checked(&response).map_err(|_| None)
}

/// Removes the price of `day` entered by hand for the security `id`
/// (US-60).
pub async fn remove_price(id: i64, day: &str) -> Result<(), Failed> {
    let response = Request::delete(&my_money_types::entered_price_path(id, day))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// The report of income and spending per category (US-50) over `period`,
/// in `currency`.
pub async fn spending_report(
    period: &my_money_types::ReportPeriod,
    currency: ReportingCurrency,
) -> Result<my_money_types::SpendingReport, Failed> {
    let query = serde_urlencoded::to_string(my_money_types::ReportQuery {
        from: period.from(),
        through: period.through(),
        currency,
    })
    .map_err(|_| Failed)?;
    get(&format!("{}?{query}", my_money_types::SPENDING_REPORT_PATH)).await
}

/// The trends of the categories of `choice` (US-52) through the day
/// `through`, in `currency`.
pub async fn trends(
    choice: &my_money_types::TrendChoice,
    through: String,
    currency: ReportingCurrency,
) -> Result<my_money_types::Trends, Failed> {
    let query =
        serde_urlencoded::to_string(my_money_types::TrendQuery::new(choice, through, currency))
            .map_err(|_| Failed)?;
    get(&format!("{}?{query}", my_money_types::TRENDS_PATH)).await
}

/// Has the device keep `choice` of the trends' categories (US-52).
pub async fn choose_trends(choice: &my_money_types::TrendChoice) -> Result<(), Failed> {
    let response = Request::put(my_money_types::TREND_CHOICE_PATH)
        .json(choice)
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Switches the device to the reporting currency `currency` (US-53).
pub async fn switch_reporting_currency(currency: ReportingCurrency) -> Result<(), Failed> {
    let response = Request::put(REPORTING_CURRENCY_PATH)
        .json(&currency)
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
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

/// The payees there are, to choose one by hand (US-36).
pub async fn payees() -> Result<Payees, Failed> {
    get(PAYEES_PATH).await
}

/// Sets the payee of the transaction of the row `row_id` to `name` (US-36):
/// the payee's name as set, an existing one's as the ledger has it.
pub async fn choose_payee(row_id: i64, name: &str) -> Result<String, Failed> {
    let response = Request::put(&payee_path(row_id))
        .json(&PayeeChoice {
            name: name.to_string(),
        })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)?;
    let chosen: PayeeChoice = response.json().await.map_err(|_| Failed)?;
    Ok(chosen.name)
}

/// The transactions behind one of a report's totals (US-51): `query` with
/// the period's days and `currency` filled in.
pub async fn report_transactions(
    period: &my_money_types::ReportPeriod,
    currency: ReportingCurrency,
    query: my_money_types::ReportTransactionsQuery,
) -> Result<my_money_types::ReportTransactions, Failed> {
    let query = serde_urlencoded::to_string(my_money_types::ReportTransactionsQuery {
        from: period.from(),
        through: period.through(),
        currency,
        ..query
    })
    .map_err(|_| Failed)?;
    get(&format!(
        "{}?{query}",
        my_money_types::REPORT_TRANSACTIONS_PATH
    ))
    .await
}

/// The categories to choose from for the transaction of the row `row_id`
/// (US-41).
pub async fn category_choices(row_id: i64) -> Result<CategoryChoices, Failed> {
    get(&category_path(row_id)).await
}

/// Sets the category of the transaction of the row `row_id` (US-41): its
/// name as set.
pub async fn choose_category(row_id: i64, category_id: i64) -> Result<String, Failed> {
    let response = Request::put(&category_path(row_id))
        .json(&CategoryChoice { category_id })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)?;
    let set: CategorySet = response.json().await.map_err(|_| Failed)?;
    Ok(set.name)
}

/// Splits the transaction of the row `row_id` into `parts` (US-42), the
/// last one's amount what is left: the parts as set.
pub async fn split(row_id: i64, parts: Vec<PartChoice>) -> Result<Vec<SplitLine>, Failed> {
    let response = Request::put(&split_path(row_id))
        .json(&SplitParts { parts })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)?;
    let set: SplitSet = response.json().await.map_err(|_| Failed)?;
    Ok(set.parts)
}

/// Undoes the split of the transaction of the row `row_id` (US-42): the
/// name of its one category then.
pub async fn undo_split(row_id: i64) -> Result<String, Failed> {
    let response = Request::delete(&split_path(row_id))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)?;
    let set: CategorySet = response.json().await.map_err(|_| Failed)?;
    Ok(set.name)
}

/// The payees with their number of transactions (US-37).
pub async fn payee_list() -> Result<PayeeList, Failed> {
    get(PAYEE_LIST_PATH).await
}

/// Why a payee was not renamed.
#[derive(Clone, Debug, PartialEq)]
pub enum NotRenamed {
    /// Another payee has the name: the two are to be merged.
    Taken,
    Failed,
}

/// Renames the payee `id` to `name` (US-37): its name as set.
pub async fn rename_payee(id: i64, name: &str) -> Result<String, NotRenamed> {
    let response = Request::put(&payee_name_path(id))
        .json(&PayeeName {
            name: name.to_string(),
        })
        .map_err(|_| NotRenamed::Failed)?
        .send()
        .await
        .map_err(|_| NotRenamed::Failed)?;
    if response.status() == 409 {
        return Err(NotRenamed::Taken);
    }
    checked(&response).map_err(|_| NotRenamed::Failed)?;
    let named: PayeeName = response.json().await.map_err(|_| NotRenamed::Failed)?;
    Ok(named.name)
}

/// Merges the payee `id` into the payee `into`, which remains (US-37).
pub async fn merge_payee(id: i64, into: i64) -> Result<(), Failed> {
    let response = Request::post(&payee_merge_path(id))
        .json(&PayeeMerge { into })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Marks the payee `id` as generic, or takes the mark back (US-83).
pub async fn mark_generic(id: i64, generic: bool) -> Result<(), Failed> {
    let response = Request::put(&payee_generic_path(id))
        .json(&PayeeGeneric { generic })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// The category tree, to change (US-43).
pub async fn category_tree() -> Result<CategoryTree, Failed> {
    get(CATEGORIES_PATH).await
}

/// Why a category was not created or changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotSaved {
    /// One beside it has either name.
    Taken,
    /// A German or a Norwegian name is missing: the screen finds that
    /// before asking.
    NoName,
    /// It would be under itself or one of its own subcategories; the server
    /// says so of a missing name too, which the screen asks for first.
    UnderItself,
    Failed,
}

/// What the server answered a change of the category tree (US-43).
fn saved(response: &gloo_net::http::Response) -> Result<(), NotSaved> {
    match response.status() {
        409 => Err(NotSaved::Taken),
        422 => Err(NotSaved::UnderItself),
        _ => checked(response).map_err(|_| NotSaved::Failed),
    }
}

/// Creates a category of `names` (US-43).
pub async fn create_category(names: &CategoryNames) -> Result<(), NotSaved> {
    let response = Request::post(CATEGORIES_PATH)
        .json(names)
        .map_err(|_| NotSaved::Failed)?
        .send()
        .await
        .map_err(|_| NotSaved::Failed)?;
    saved(&response)
}

/// Renames the category `id` and moves it, its subcategories along (US-43).
pub async fn change_category(id: i64, names: &CategoryNames) -> Result<(), NotSaved> {
    let response = Request::put(&category_tree_path(id))
        .json(names)
        .map_err(|_| NotSaved::Failed)?
        .send()
        .await
        .map_err(|_| NotSaved::Failed)?;
    saved(&response)
}

/// Merges the category `id` into the category `into`, which remains
/// (US-43).
pub async fn merge_category(id: i64, into: i64) -> Result<(), Failed> {
    let response = Request::post(&category_merge_path(id))
        .json(&CategoryMerge { into })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Deletes the category `id`, its transactions left without a category
/// (US-43).
pub async fn delete_category(id: i64) -> Result<(), Failed> {
    let response = Request::delete(&category_tree_path(id))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// The transactions to review (US-40).
pub async fn review() -> Result<Review, Failed> {
    get(REVIEW_PATH).await
}

/// Confirms the category `category_id` proposed for the rows `rows`
/// (US-40).
pub async fn confirm_proposal(category_id: i64, rows: Vec<i64>) -> Result<(), Failed> {
    let response = Request::post(REVIEW_CONFIRMED_PATH)
        .json(&ReviewConfirmation { category_id, rows })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// The proposed transfers (US-47).
pub async fn proposed_transfers() -> Result<ProposedTransfers, Failed> {
    get(PROPOSED_TRANSFERS_PATH).await
}

/// The open transfers (US-48).
pub async fn open_transfers() -> Result<OpenTransfers, Failed> {
    get(OPEN_TRANSFERS_PATH).await
}

/// Joins the rows `row_id` and `other` into one transfer (US-47).
pub async fn join_transfer(row_id: i64, other: i64) -> Result<(), Failed> {
    let response = Request::post(&transfer_path(row_id))
        .json(&TransferJoin { other })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Undoes the transfer the row `row_id` is in (US-47).
pub async fn undo_transfer(row_id: i64) -> Result<(), Failed> {
    let response = Request::delete(&transfer_path(row_id))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Rejects the row `row_id` as a transfer (US-47).
pub async fn not_a_transfer(row_id: i64) -> Result<(), Failed> {
    let response = Request::post(&not_transfer_path(row_id))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Sets the row `row_id` to be a transfer to the account `account_id`
/// (US-47).
pub async fn set_transfer_to(row_id: i64, account_id: i64) -> Result<(), Failed> {
    let response = Request::put(&transfer_to_path(row_id))
        .json(&TransferTo { account_id })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// The rows the row `row_id` may be joined with by hand (US-47).
pub async fn transfer_candidates(row_id: i64) -> Result<TransferCandidates, Failed> {
    get(&transfer_candidates_path(row_id)).await
}

/// The statement archive (US-20).
pub async fn archive() -> Result<Archive, Failed> {
    get(ARCHIVE_PATH).await
}

/// A filed document of the archive (US-20).
pub async fn archived_document(id: i64) -> Result<ArchivedDocument, Failed> {
    get(&document_path(id)).await
}

/// The documents to file (US-19).
pub async fn to_file() -> Result<ToFile, Failed> {
    get(TO_FILE_PATH).await
}

/// The statements filed but not imported (US-23).
pub async fn not_imported() -> Result<NotImported, Failed> {
    get(NOT_IMPORTED_PATH).await
}

/// The statements most likely missing (US-30).
pub async fn missing() -> Result<MissingStatements, Failed> {
    get(MISSING_PATH).await
}

/// The statements flagged (US-34).
pub async fn flagged() -> Result<FlaggedStatements, Failed> {
    get(FLAGGED_PATH).await
}

/// Accepts the statement `id` failing `check`, for `reason` (US-34).
pub async fn accept(id: i64, check: Check, reason: &str) -> Result<(), Failed> {
    let response = Request::put(&accepted_path(id, check))
        .json(&Acceptance {
            reason: reason.to_string(),
        })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Takes back accepting the statement `id` failing `check` (US-34).
pub async fn take_back(id: i64, check: Check) -> Result<(), Failed> {
    let response = Request::delete(&accepted_path(id, check))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// The statements to read again (US-28).
pub async fn to_read_again() -> Result<ToReadAgain, Failed> {
    get(READ_AGAIN_PATH).await
}

/// Reads the statements to read again from the archive (US-28): what
/// changed.
pub async fn read_again() -> Result<ReadAgain, Failed> {
    let response = Request::post(READ_AGAIN_PATH)
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)?;
    response.json().await.map_err(|_| Failed)
}

/// Files the document `id` as `how` says; the server's reason if it would
/// not, `None` if the call failed otherwise.
pub async fn file_document(id: i64, how: &FileAs) -> Result<(), Option<FilingProblem>> {
    let response = Request::post(&filing_path(id))
        .json(how)
        .map_err(|_| None)?
        .send()
        .await
        .map_err(|_| None)?;
    if response.status() == 422 {
        return Err(response.json().await.ok());
    }
    checked(&response).map_err(|_| None)
}

/// Files the documents ticked together as `how` says (US-90): which were
/// left as their names have no date; the server's reason if it would file
/// none, `None` if the call failed otherwise.
pub async fn file_many(how: &FileMany) -> Result<FiledMany, Option<FilingProblem>> {
    let response = Request::post(FILING_MANY_PATH)
        .json(how)
        .map_err(|_| None)?
        .send()
        .await
        .map_err(|_| None)?;
    if response.status() == 422 {
        return Err(response.json().await.ok());
    }
    checked(&response).map_err(|_| None)?;
    response.json().await.map_err(|_| None)
}

/// Sends the filed document `id` back to the list to file (US-22).
pub async fn send_back(id: i64) -> Result<(), Failed> {
    let response = Request::delete(&filing_path(id))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Sets the account's number and IBAN as corrected (US-22); the server's
/// reason if it would not, `None` if the call failed otherwise.
pub async fn correct_number(
    account_id: i64,
    corrected: &AccountNumber,
) -> Result<(), Option<NumberProblem>> {
    let response = Request::put(&account_number_path(account_id))
        .json(corrected)
        .map_err(|_| None)?
        .send()
        .await
        .map_err(|_| None)?;
    if response.status() == 422 {
        return Err(response.json().await.ok());
    }
    checked(&response).map_err(|_| None)
}

/// Renames the account (US-92); the server's reason if it would not,
/// `None` if the call failed otherwise.
pub async fn rename_account(account_id: i64, name: &str) -> Result<(), Option<NameProblem>> {
    let response = Request::put(&account_name_path(account_id))
        .json(&AccountRename { name: name.into() })
        .map_err(|_| None)?
        .send()
        .await
        .map_err(|_| None)?;
    if response.status() == 422 {
        return Err(response.json().await.ok());
    }
    checked(&response).map_err(|_| None)
}

/// Makes the account the cash account of `depot`, or of none (US-92).
pub async fn choose_depot(account_id: i64, depot: Option<i64>) -> Result<(), Failed> {
    let response = Request::put(&account_depot_path(account_id))
        .json(&DepotChoice { depot })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Marks the account as one whose statements are not imported, or not
/// (US-80).
pub async fn mark_without_statements(
    account_id: i64,
    marked: &WithoutStatements,
) -> Result<(), Failed> {
    let response = Request::put(&without_statements_path(account_id))
        .json(marked)
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Sets the day the account was closed, which closes it, or takes it away
/// (US-80, US-82).
pub async fn close_account(account_id: i64, closing: &Closing) -> Result<(), Failed> {
    let response = Request::put(&closing_path(account_id))
        .json(closing)
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Chooses the category of every account's result at closing (US-80).
pub async fn choose_result_category(category_id: i64) -> Result<(), Failed> {
    let response = Request::put(RESULT_CATEGORY_PATH)
        .json(&CategoryChoice { category_id })
        .map_err(|_| Failed)?
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Deletes the document `id` of the list to file.
pub async fn delete_document(id: i64) -> Result<(), Failed> {
    let response = Request::delete(&document_path(id))
        .send()
        .await
        .map_err(|_| Failed)?;
    checked(&response)
}

/// Uploads `files` as one batch (US-17), telling `sent` how many bytes of
/// the request have gone out, and of how many, as it goes.
pub async fn upload(
    files: &web_sys::FileList,
    mut sent: impl FnMut(f64, f64) + 'static,
) -> Result<Upload, Failed> {
    use wasm_bindgen::{JsCast, closure::Closure};

    let form = web_sys::FormData::new().map_err(|_| Failed)?;
    for file in (0..files.length()).filter_map(|i| files.get(i)) {
        form.append_with_blob_and_filename(UPLOAD_FIELD, &file, &file.name())
            .map_err(|_| Failed)?;
    }
    let request = web_sys::XmlHttpRequest::new().map_err(|_| Failed)?;
    request
        .open_with_async("POST", STATEMENTS_PATH, true)
        .map_err(|_| Failed)?;
    let progress =
        Closure::<dyn FnMut(web_sys::ProgressEvent)>::new(move |event: web_sys::ProgressEvent| {
            if event.length_computable() {
                sent(event.loaded(), event.total());
            }
        });
    request
        .upload()
        .map_err(|_| Failed)?
        .set_onprogress(Some(progress.as_ref().unchecked_ref()));
    // Settled once the answer is in, or the request has failed.
    let answered = js_sys::Promise::new(&mut |resolve, reject| {
        request.set_onload(Some(&resolve));
        request.set_onerror(Some(&reject));
        request.set_onabort(Some(&reject));
    });
    request
        .send_with_opt_form_data(Some(&form))
        .map_err(|_| Failed)?;
    let settled = wasm_bindgen_futures::JsFuture::from(answered).await;
    drop(progress);
    settled.map_err(|_| Failed)?;

    let status = request.status().map_err(|_| Failed)?;
    if status == 401 {
        back_to_login();
        return Err(Failed);
    }
    if !(200..300).contains(&status) {
        return Err(Failed);
    }
    let body = request.response_text().ok().flatten().ok_or(Failed)?;
    serde_json::from_str(&body).map_err(|_| Failed)
}
