//! What the server and the SPA both know (ADR-0006): the JSON API's shapes,
//! and how each of the app's languages writes amounts and dates (US-7).
//!
//! Amounts are whole minor units of their currency (cents, øre), as the
//! ledger keeps them; dates are `YYYY-MM-DD`.

use serde::{Deserialize, Serialize};

mod categories;
pub use categories::*;
mod report;
pub use report::*;
mod screens;
pub use screens::*;
mod securities;
pub use securities::*;
mod trends;
pub use trends::*;

/// Where the SPA learns the device's language: the cookie that keeps it is
/// out of the page's reach.
pub const DEVICE_PATH: &str = "/api/device";
/// Where the overview's data comes from (US-70).
pub const OVERVIEW_PATH: &str = "/api/overview";
/// Where an account's transactions come from (US-16), page by page, with a
/// [`TransactionQuery`]: the route, as the server declares it.
pub const TRANSACTIONS_ROUTE: &str = "/api/accounts/{account_id}/transactions";

/// Where an account's number and IBAN are corrected (US-22): a `PUT` of an
/// [`AccountNumber`], answered `204`, or `422` with a [`NumberProblem`]. The
/// route, as the server declares it.
pub const ACCOUNT_NUMBER_ROUTE: &str = "/api/accounts/{account_id}/number";

/// Where an account is renamed on its page (US-92): a `PUT` of an
/// [`AccountRename`], answered `204`; `404` for a depot or no account,
/// `422` with a [`NameProblem`]. The route, as the server declares it.
pub const ACCOUNT_NAME_ROUTE: &str = "/api/accounts/{account_id}/name";

/// Where the depot whose cash account an account is (ADR-0013) is chosen
/// on its page (US-92): a `PUT` of a [`DepotChoice`], answered `204`; `404`
/// for a depot or no account, `422` for a depot that is none. The route,
/// as the server declares it.
pub const ACCOUNT_DEPOT_ROUTE: &str = "/api/accounts/{account_id}/depot";

/// Where an account is marked as one whose statements are not imported
/// (US-80): a `PUT` of [`WithoutStatements`], answered `204`; `404` for a
/// depot or no account. The route, as the server declares it.
pub const WITHOUT_STATEMENTS_ROUTE: &str = "/api/accounts/{account_id}/without-statements";

/// Where an account's closing date is set, which closes it, or taken away
/// (US-80, US-82): a `PUT` of [`Closing`], answered `204`; `404` for a
/// depot or no account, `422` for a day that is none or within the
/// history. The route, as the server declares it.
pub const CLOSING_ROUTE: &str = "/api/accounts/{account_id}/closing";

/// The category every account without imported statements books its
/// result in when it is closed (US-80), chosen once: a `PUT` of a
/// [`CategoryChoice`], answered `204`; `404` for no such category.
pub const RESULT_CATEGORY_PATH: &str = "/api/result-category";

/// Where the things to do come from (US-11): the lines due and not
/// dismissed, as a [`ThingsToDo`], for the app that asks, as a
/// [`ThingsToDoQuery`] says.
pub const THINGS_TO_DO_PATH: &str = "/api/things-to-do";
/// Where a line of the things to do is dismissed, with a `POST`: the route,
/// as the server declares it, its `{kind}` a [`TaskKind::code`].
pub const DISMISS_ROUTE: &str = "/api/things-to-do/{kind}/dismiss";
/// Where the settings screen's data comes from (US-8, US-12).
pub const SETTINGS_PATH: &str = "/api/settings";
/// Where statements are uploaded (US-17): a `POST` of `multipart/form-data`
/// with a field [`UPLOAD_FIELD`] per file, answered with an [`Upload`].
pub const STATEMENTS_PATH: &str = "/api/statements";
/// The name of the field each uploaded file is in.
pub const UPLOAD_FIELD: &str = "file";
/// Where the documents to file come from (US-19), as a [`ToFile`].
pub const TO_FILE_PATH: &str = "/api/documents/to-file";
/// A document: a `GET` answers with an [`ArchivedDocument`] if it is filed
/// (US-20); a `DELETE` removes one of the list to file (US-19). The route,
/// as the server declares it, its `{id}` the document's.
pub const DOCUMENT_ROUTE: &str = "/api/documents/{id}";
/// A document as its PDF, to open in the browser (US-19).
pub const DOCUMENT_PDF_ROUTE: &str = "/api/documents/{id}/pdf";
/// Where a document of the list to file is filed: a `POST` of a [`FileAs`],
/// answered `204`, or `422` with a [`FilingProblem`]. A filed document is
/// refiled by hand the same way, and a `DELETE` sends it back to the list
/// (US-22); neither for a statement the app recognized, answered `409`.
pub const FILING_ROUTE: &str = "/api/documents/{id}/filing";
/// Where several documents of the list to file are filed together (US-90):
/// a `POST` of a [`FileMany`], answered with a [`FiledMany`], or `422` with a
/// [`FilingProblem`] and none filed.
pub const FILING_MANY_PATH: &str = "/api/documents/to-file/filing";

/// The statement archive (US-20), as an [`Archive`].
pub const ARCHIVE_PATH: &str = "/api/archive";
/// The statements filed but not imported (US-23), as a [`NotImported`].
pub const NOT_IMPORTED_PATH: &str = "/api/statements/not-imported";
/// The statements to read again after the recognizer or an importer changed
/// (US-28): a `GET` answers with a [`ToReadAgain`]; a `POST` reads them all
/// again from the archive and answers with what changed, a [`ReadAgain`].
pub const READ_AGAIN_PATH: &str = "/api/statements/read-again";
/// The statements most likely not uploaded yet (US-30), as a
/// [`MissingStatements`].
pub const MISSING_PATH: &str = "/api/statements/missing";
/// The statements flagged (US-34), as a [`FlaggedStatements`].
pub const FLAGGED_PATH: &str = "/api/statements/flagged";
/// A statement's failed check the owner accepted (US-34): a `PUT` of an
/// [`Acceptance`] accepts it, a `DELETE` takes that back, each answered
/// `204`; `422` if the check does not fail or the reason is empty, `404` if
/// no importer read the statement. Its `{check}` is a [`Check`]'s code.
pub const ACCEPTED_ROUTE: &str = "/api/documents/{id}/accepted/{check}";

/// [`ACCEPTED_ROUTE`] for one document's check.
pub fn accepted_path(id: i64, check: Check) -> String {
    ACCEPTED_ROUTE
        .replace("{id}", &id.to_string())
        .replace("{check}", check.code())
}

/// A check of a statement the owner may accept failing (US-34): not its
/// completeness, which only a fixed importer clears.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// Its opening balance against the closing balance of the one before
    /// (US-32).
    Continuity,
    /// The account's first statement against KMyMoney's balance (US-33).
    Kmymoney,
}

impl Check {
    /// The check as [`ACCEPTED_ROUTE`] names it.
    pub fn code(self) -> &'static str {
        match self {
            Check::Continuity => "continuity",
            Check::Kmymoney => "kmymoney",
        }
    }

    /// The check named `code`, if there is one.
    pub fn from_code(code: &str) -> Option<Check> {
        [Check::Continuity, Check::Kmymoney]
            .into_iter()
            .find(|check| check.code() == code)
    }
}

/// The owner's reason for accepting a failed check (US-34), such as "DNB
/// issued no statement for March".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Acceptance {
    pub reason: String,
}

/// The statements flagged (US-34), by bank, account and period.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FlaggedStatements {
    pub statements: Vec<FlaggedStatement>,
    /// What documents of a depot say that the ledger does not hold (US-94),
    /// by document, then day.
    #[serde(default)]
    pub depots: Vec<DepotMismatch>,
}

/// What a document of a depot says on a day that the ledger does not hold
/// (US-94): a security's units the depot does not hold, or a cash its cash
/// account does not have at the end of the day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DepotMismatch {
    /// The document, which leads to its page in the archive.
    pub document: i64,
    /// `YYYY-MM-DD`.
    pub day: String,
    pub what: Mismatched,
}

/// What does not match (US-94).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mismatched {
    /// The document says the depot holds `printed` units of the security,
    /// the depot holds `held`, both in millionths of a unit.
    Units {
        depot: String,
        security: String,
        printed: i64,
        held: i64,
    },
    /// The document says the depot's cash is `printed`, its cash account,
    /// named `account`, has `booked`; no account is named if the ledger has
    /// none of the number the documents give.
    Cash {
        account: String,
        printed: Money,
        booked: Money,
    },
    /// The sale's notice prints the bank's own gain of it, `printed`
    /// (negative for a loss); the ledger's, worked out first in, first out
    /// in the depot's currency, is `computed` (US-57).
    Gain {
        depot: String,
        security: String,
        printed: Money,
        computed: Money,
    },
}

/// A statement flagged (US-34): its account, and what it shows in the
/// archive, which says why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlaggedStatement {
    pub statement: OtherStatement,
    pub account_id: i64,
    pub bank: String,
    pub account: String,
    pub import: StatementImport,
}

/// [`DOCUMENT_ROUTE`] for one document.
pub fn document_path(id: i64) -> String {
    DOCUMENT_ROUTE.replace("{id}", &id.to_string())
}

/// [`DOCUMENT_PDF_ROUTE`] for one document.
pub fn document_pdf_path(id: i64) -> String {
    DOCUMENT_PDF_ROUTE.replace("{id}", &id.to_string())
}

/// [`FILING_ROUTE`] for one document.
pub fn filing_path(id: i64) -> String {
    FILING_ROUTE.replace("{id}", &id.to_string())
}

/// [`ACCOUNT_NUMBER_ROUTE`] for one account.
pub fn account_number_path(account_id: i64) -> String {
    ACCOUNT_NUMBER_ROUTE.replace("{account_id}", &account_id.to_string())
}

/// [`ACCOUNT_NAME_ROUTE`] for one account.
pub fn account_name_path(account_id: i64) -> String {
    ACCOUNT_NAME_ROUTE.replace("{account_id}", &account_id.to_string())
}

/// [`ACCOUNT_DEPOT_ROUTE`] for one account.
pub fn account_depot_path(account_id: i64) -> String {
    ACCOUNT_DEPOT_ROUTE.replace("{account_id}", &account_id.to_string())
}

/// [`WITHOUT_STATEMENTS_ROUTE`] for one account.
pub fn without_statements_path(account_id: i64) -> String {
    WITHOUT_STATEMENTS_ROUTE.replace("{account_id}", &account_id.to_string())
}

/// [`CLOSING_ROUTE`] for one account.
pub fn closing_path(account_id: i64) -> String {
    CLOSING_ROUTE.replace("{account_id}", &account_id.to_string())
}

/// [`DISMISS_ROUTE`] for one kind of task.
pub fn dismiss_path(kind: TaskKind) -> String {
    DISMISS_ROUTE.replace("{kind}", kind.code())
}

/// The payees, for choosing one by hand (US-36): a `GET` answers
/// [`Payees`].
pub const PAYEES_PATH: &str = "/api/payees";

/// Where the payee of one transaction is set by hand (US-36), by the id of
/// one of its rows: a `PUT` of a [`PayeeChoice`], answered with the
/// [`PayeeChoice`] as set, the existing payee's name if it is one; `422` if
/// the name is empty or the transaction a transfer, `404` if there is no
/// such row.
pub const PAYEE_ROUTE: &str = "/api/rows/{row_id}/payee";

/// [`PAYEE_ROUTE`] for one row.
pub fn payee_path(row_id: i64) -> String {
    PAYEE_ROUTE.replace("{row_id}", &row_id.to_string())
}

/// The payees there are, by name, in alphabetical order whatever their
/// case.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Payees {
    pub names: Vec<String>,
}

/// The payee chosen for a transaction: an existing one, whatever the case
/// it is written in, or else a new one of that name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PayeeChoice {
    pub name: String,
}

/// The payees with their number of transactions (US-37): a `GET` answers
/// [`PayeeList`].
pub const PAYEE_LIST_PATH: &str = "/api/payee-list";

/// Where a payee is renamed (US-37): a `PUT` of a [`PayeeName`], answered
/// with the [`PayeeName`] as set; `409` if another payee has the name,
/// whatever its case, `422` if it is empty, `404` if there is no such payee.
pub const PAYEE_NAME_ROUTE: &str = "/api/payees/{payee_id}/name";

/// [`PAYEE_NAME_ROUTE`] for one payee.
pub fn payee_name_path(payee_id: i64) -> String {
    PAYEE_NAME_ROUTE.replace("{payee_id}", &payee_id.to_string())
}

/// Where a payee is merged into another (US-37): a `POST` of a
/// [`PayeeMerge`]; `404` if either payee is not there, `422` if they are
/// the same or either is an intermediary or generic.
pub const PAYEE_MERGE_ROUTE: &str = "/api/payees/{payee_id}/merge";

/// [`PAYEE_MERGE_ROUTE`] for one payee.
pub fn payee_merge_path(payee_id: i64) -> String {
    PAYEE_MERGE_ROUTE.replace("{payee_id}", &payee_id.to_string())
}

/// Where a payee is marked as generic, or the mark taken back (US-83): a
/// `PUT` of a [`PayeeGeneric`]; `404` if there is no such payee, `422` if
/// it is an intermediary.
pub const PAYEE_GENERIC_ROUTE: &str = "/api/payees/{payee_id}/generic";

/// [`PAYEE_GENERIC_ROUTE`] for one payee.
pub fn payee_generic_path(payee_id: i64) -> String {
    PAYEE_GENERIC_ROUTE.replace("{payee_id}", &payee_id.to_string())
}

/// Whether a payee is generic (US-83).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PayeeGeneric {
    pub generic: bool,
}

/// The key two payees' names are the same by, as the server tells them
/// apart: whatever their case and the spaces between their words.
pub fn payee_key(name: &str) -> String {
    name.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every payee, in alphabetical order whatever its case.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PayeeList {
    pub payees: Vec<PayeeSummary>,
}

/// A payee and how many transactions have it, the history's included.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PayeeSummary {
    pub id: i64,
    pub name: String,
    pub transactions: u64,
    /// Vipps or PayPal, the statement text naming no party behind it
    /// (US-36): never merged.
    pub intermediary: bool,
    /// Generic, such as KMyMoney's "Supermarked" (US-83): KMyMoney's pairs
    /// naming it teach nothing, and it is never merged.
    pub generic: bool,
}

impl PayeeSummary {
    /// Whether it may be merged into another, or another into it: neither
    /// an intermediary (US-36) nor generic (US-83).
    pub fn mergeable(&self) -> bool {
        !self.intermediary && !self.generic
    }
}

/// A payee's new name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PayeeName {
    pub name: String,
}

/// The payee another is merged into, which remains.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PayeeMerge {
    pub into: i64,
}

/// Where the category of one transaction is set (US-41), by the id of one
/// of its rows: a `GET` answers the [`CategoryChoices`] for it, in the
/// device's language; a `PUT` of a [`CategoryChoice`] sets it as the
/// owner's, answered with the [`CategorySet`]. `404` if there is no such
/// row or category, `422` if the transaction is a transfer or split.
pub const CATEGORY_ROUTE: &str = "/api/rows/{row_id}/category";

/// [`CATEGORY_ROUTE`] for one row.
pub fn category_path(row_id: i64) -> String {
    CATEGORY_ROUTE.replace("{row_id}", &row_id.to_string())
}

/// The categories to choose from for one transaction: those used most for
/// its payee first, then those used most overall, then all of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CategoryChoices {
    /// The ids of the categories used most for the transaction's payee,
    /// most used first; none for an intermediary without a named party
    /// (US-36).
    pub for_payee: Vec<i64>,
    /// The ids of the categories used most overall, most used first, those
    /// for the payee left out.
    pub most_used: Vec<i64>,
    /// Every category, as a tree: each followed by its subcategories, by
    /// name in the device's language.
    pub categories: Vec<CategoryOption>,
}

/// A category to choose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CategoryOption {
    pub id: i64,
    /// `Parent › Name` in the device's language.
    pub name: String,
    /// The same in the other language, which a search finds it by too.
    pub other_name: String,
    /// How deep it is in the tree: 0 at the top.
    pub depth: usize,
}

impl CategoryOption {
    /// Whether a search for `search` finds it: in either language,
    /// whatever the case.
    pub fn found_by(&self, search: &str) -> bool {
        let search = search.trim().to_lowercase();
        self.name.to_lowercase().contains(&search)
            || self.other_name.to_lowercase().contains(&search)
    }
}

/// The category chosen for a transaction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CategoryChoice {
    pub category_id: i64,
}

/// The category set, named `Parent › Name` in the device's language.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CategorySet {
    pub name: String,
}

/// The category tree, to change (US-43): a `GET` answers the
/// [`CategoryTree`], by name in the device's language; a `POST` of a
/// [`CategoryNames`] creates a category, answered `201` with the
/// [`CategoryCreated`]. `404` if there is no such parent, `409` if one
/// beside it has either name, whatever its case, `422` if a name is empty.
pub const CATEGORIES_PATH: &str = "/api/categories";

/// One category of the tree (US-43): a `PUT` of a [`CategoryNames`]
/// renames it and moves it, its subcategories along; a `DELETE` deletes
/// it, its transactions left without a category. `404` if there is no
/// such category or parent, `409` if one beside it has either name,
/// whatever its case, `422` if a name is empty, if it would be under
/// itself or one of its own subcategories, or, to delete, if it has
/// subcategories.
pub const CATEGORY_TREE_ROUTE: &str = "/api/categories/{category_id}";

/// [`CATEGORY_TREE_ROUTE`] for one category.
pub fn category_tree_path(category_id: i64) -> String {
    CATEGORY_TREE_ROUTE.replace("{category_id}", &category_id.to_string())
}

/// Where a category is merged into another (US-43): a `POST` of a
/// [`CategoryMerge`]; its transactions and what was learned from them go
/// to the other, which remains. `404` if either is not there, `422` if
/// they are the same or it has subcategories.
pub const CATEGORY_MERGE_ROUTE: &str = "/api/categories/{category_id}/merge";

/// [`CATEGORY_MERGE_ROUTE`] for one category.
pub fn category_merge_path(category_id: i64) -> String {
    CATEGORY_MERGE_ROUTE.replace("{category_id}", &category_id.to_string())
}

/// The Categories screen's tree: every category, and how many transactions
/// have a part in each, the history's included, a category the app guessed
/// too; not those of its subcategories.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CategoryTree {
    /// Every category.
    pub categories: Categories,
    /// How many transactions have a part in each category used, by its id.
    pub transactions: std::collections::BTreeMap<i64, u64>,
}

impl CategoryTree {
    /// How many transactions have a part in the category `id`.
    pub fn transactions(&self, id: i64) -> u64 {
        self.transactions.get(&id).copied().unwrap_or(0)
    }
}

/// A category's names and where it is: under `parent_id`, or at the top.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CategoryNames {
    pub parent_id: Option<i64>,
    pub name_de: String,
    pub name_no: String,
}

/// The category created.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CategoryCreated {
    pub id: i64,
}

/// The category another is merged into, which remains.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CategoryMerge {
    pub into: i64,
}

/// Where one transaction is split into parts (US-42), by the id of one of
/// its rows: a `PUT` of [`SplitParts`] splits it, or changes its split,
/// answered with the parts as set in the device's language; a `DELETE`
/// undoes the split, the first part's category then the whole
/// transaction's, answered with the [`CategorySet`]. `404` if there is no
/// such row or category, `422` if the transaction is a transfer, the parts
/// are fewer than two or one of them comes to nothing, or, for a
/// `DELETE`, it is not split.
pub const SPLIT_ROUTE: &str = "/api/rows/{row_id}/split";

/// [`SPLIT_ROUTE`] for one row.
pub fn split_path(row_id: i64) -> String {
    SPLIT_ROUTE.replace("{row_id}", &row_id.to_string())
}

/// The parts a transaction is split into, in order. The last part's amount
/// is not given: it holds what is left, so the parts add up to the
/// transaction's amount, which never changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplitParts {
    pub parts: Vec<PartChoice>,
}

/// One part of a split: its category, its amount in the account's
/// currency, negative for money out, and its note. The last part's amount
/// is ignored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartChoice {
    pub category_id: i64,
    pub amount: i64,
    pub note: Option<String>,
}

/// The parts of a split as set, each named `Parent › Name` in the device's
/// language.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplitSet {
    pub parts: Vec<SplitLine>,
}

/// The transactions to review (US-40): a `GET` answers [`Review`].
pub const REVIEW_PATH: &str = "/api/review";

/// Where proposals are confirmed (US-40): a `POST` of a
/// [`ReviewConfirmation`], answered `204`. A row whose category is no
/// longer proposed as the confirmation names it is left as it is.
pub const REVIEW_CONFIRMED_PATH: &str = "/api/review/confirmed";

/// Every transaction from 2025 on without a category or with a proposed
/// one (US-40), by payee: the payee with the most transactions to review
/// first, by name among equals.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub groups: Vec<ReviewGroup>,
    /// The owner's accounts that are not closed, by name: a transaction
    /// may be set to a transfer to one of them instead of a category
    /// (US-47).
    #[serde(default)]
    pub accounts: Vec<AccountName>,
}

/// An account, as a choice among the owner's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountName {
    pub id: i64,
    pub name: String,
}

impl Review {
    /// How many transactions are to review.
    pub fn transactions(&self) -> usize {
        self.groups.iter().map(|group| group.rows.len()).sum()
    }
}

/// One payee's transactions to review.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReviewGroup {
    /// `None` for the transactions without a payee.
    pub payee: Option<String>,
    /// Vipps or PayPal, the statement text naming no party behind it
    /// (US-36): each transaction is another party's.
    pub payee_intermediary: bool,
    /// The payee's last transaction the owner or KMyMoney categorized was
    /// split (US-42).
    pub split_last_time: bool,
    /// The categories proposed for the group's transactions, each once,
    /// the one proposed for most of them first: money out and money in
    /// may have different ones (US-39).
    pub proposals: Vec<Proposal>,
    /// Newest first.
    pub rows: Vec<ReviewRow>,
}

/// A category proposed for some of a group's transactions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub category_id: i64,
    /// Named `Parent › Name` in the device's language.
    pub category: String,
    /// The rows it is proposed for.
    pub rows: Vec<i64>,
}

/// A transaction to review, by its row on its account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReviewRow {
    /// The row's id, as its account's list has it.
    pub id: i64,
    pub account_id: i64,
    pub account_name: String,
    pub date: String,
    /// In the account's currency.
    pub amount: i64,
    pub currency: String,
    pub statement_text: Option<String>,
    /// The id of the category proposed, if one is.
    pub proposed: Option<i64>,
}

/// Confirms the category proposed for these rows, if it is still
/// `category_id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReviewConfirmation {
    pub category_id: i64,
    pub rows: Vec<i64>,
}

/// The proposed transfers (US-47): a `GET` answers [`ProposedTransfers`].
pub const PROPOSED_TRANSFERS_PATH: &str = "/api/transfers/proposed";

/// The legs the app could not match by themselves, as more than one
/// candidate fits, or two currencies only roughly: each with its
/// candidates, the newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProposedTransfers {
    pub transfers: Vec<ProposedTransfer>,
}

/// A leg and the legs on other accounts that may be its other side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProposedTransfer {
    pub leg: TransferLeg,
    /// The closest in date first.
    pub candidates: Vec<TransferLeg>,
}

/// One side of a transfer, by its row on its account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransferLeg {
    /// The row's id, as its account's list has it.
    pub id: i64,
    pub account_id: i64,
    pub account_name: String,
    pub date: String,
    /// In the account's currency: negative for money going out.
    pub amount: i64,
    pub currency: String,
    pub statement_text: Option<String>,
}

/// The open transfers (US-48): a `GET` answers [`OpenTransfers`].
pub const OPEN_TRANSFERS_PATH: &str = "/api/transfers/open";

/// The legs known to be transfers to or from another of the owner's
/// accounts whose other leg is not imported yet: the oldest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenTransfers {
    pub transfers: Vec<OpenTransfer>,
}

/// A leg and the account its other leg is to be found on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenTransfer {
    pub leg: TransferLeg,
    pub to: AccountName,
    /// Booked more than two weeks ago: counted in the things to do.
    pub old: bool,
}

/// Where a row's transaction is made a transfer by the owner (US-47): a
/// `POST` of a [`TransferJoin`] joins it with the other row named into
/// one, confirming a proposal or joining two by hand; a `DELETE` undoes
/// the transfer it is in, each leg then income or spending. Answered
/// `204`; `404` if there is no such row, `422` if the rows cannot be
/// joined (not imported, already in a transfer, on one account, both going
/// out or both coming in) or the transfer cannot be undone (from
/// KMyMoney's history, or none).
pub const TRANSFER_ROUTE: &str = "/api/rows/{row_id}/transfer";

/// [`TRANSFER_ROUTE`] for one row.
pub fn transfer_path(row_id: i64) -> String {
    TRANSFER_ROUTE.replace("{row_id}", &row_id.to_string())
}

/// The other row to join a row with into a transfer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransferJoin {
    pub other: i64,
}

/// Where a proposed leg is rejected as a transfer (US-47): a `POST`,
/// answered `204`; the leg then goes to the review list. `404` if there is
/// no such row, `422` if it is no imported transaction of its own.
pub const NOT_TRANSFER_ROUTE: &str = "/api/rows/{row_id}/not-transfer";

/// [`NOT_TRANSFER_ROUTE`] for one row.
pub fn not_transfer_path(row_id: i64) -> String {
    NOT_TRANSFER_ROUTE.replace("{row_id}", &row_id.to_string())
}

/// Where a row is set to a transfer to another of the owner's accounts
/// instead of a category (US-47): a `PUT` of a [`TransferTo`], answered
/// `204`. Remembered for the payee, so its next transactions in the same
/// direction are such transfers too. `404` if there is no such row or
/// account, or the account is the row's own; `422` if it is no imported
/// transaction of its own.
pub const TRANSFER_TO_ROUTE: &str = "/api/rows/{row_id}/transfer-to";

/// [`TRANSFER_TO_ROUTE`] for one row.
pub fn transfer_to_path(row_id: i64) -> String {
    TRANSFER_TO_ROUTE.replace("{row_id}", &row_id.to_string())
}

/// The account a row's transaction is a transfer to or from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransferTo {
    pub account_id: i64,
}

/// The rows a row may be joined with into a transfer by hand (US-47): a
/// `GET` answers [`TransferCandidates`]; `404` if there is no such row.
pub const TRANSFER_CANDIDATES_ROUTE: &str = "/api/rows/{row_id}/transfer-candidates";

/// [`TRANSFER_CANDIDATES_ROUTE`] for one row.
pub fn transfer_candidates_path(row_id: i64) -> String {
    TRANSFER_CANDIDATES_ROUTE.replace("{row_id}", &row_id.to_string())
}

/// Imported transactions of their own on the owner's other accounts, in
/// the other direction, booked at most two weeks apart: the closest in
/// date first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransferCandidates {
    pub rows: Vec<TransferLeg>,
}

/// [`TRANSACTIONS_ROUTE`] for one account.
pub fn transactions_path(account_id: i64) -> String {
    TRANSACTIONS_ROUTE.replace("{account_id}", &account_id.to_string())
}

/// A language of the app. German until the device switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "de")]
    German,
    #[serde(rename = "nb")]
    Norwegian,
}

/// An amount the owner typed, in minor units, as either language writes
/// it or with a point for the decimals: "-12,50", "−1 234,5", "12.50",
/// "1.234". `None` if it is no amount, or has more than two decimals.
pub fn parse_amount(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, text) = match text.strip_prefix(['-', '\u{2212}']) {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    // A comma is the decimals'; else a last point before one or two
    // digits is. Any other point or space groups the digits.
    let (whole, fraction) = match text.split_once(',') {
        Some(split) => split,
        None => match text.rsplit_once('.') {
            Some((whole, fraction)) if (1..=2).contains(&fraction.len()) => (whole, fraction),
            _ => (text, ""),
        },
    };
    let whole: String = whole
        .chars()
        .filter(|c| !matches!(c, '.' | ' ' | '\u{a0}' | '\u{202f}'))
        .collect();
    let digits = |part: &str| part.chars().all(|c| c.is_ascii_digit());
    if fraction.len() > 2
        || !digits(&whole)
        || !digits(fraction)
        || (whole.is_empty() && fraction.is_empty())
    {
        return None;
    }
    let cents = format!("{fraction:0<2}").parse::<i64>().ok()?;
    let units = if whole.is_empty() {
        0
    } else {
        whole.parse::<i64>().ok()?
    };
    let amount = units.checked_mul(100)?.checked_add(cents)?;
    Some(if negative { -amount } else { amount })
}

impl Language {
    /// The language's tag in HTML's `lang` and in the cookie.
    pub fn code(self) -> &'static str {
        match self {
            Language::German => "de",
            Language::Norwegian => "nb",
        }
    }

    /// The language with the tag `code`, if it is one of the app's.
    pub fn from_code(code: &str) -> Option<Language> {
        match code {
            "de" => Some(Language::German),
            "nb" => Some(Language::Norwegian),
            _ => None,
        }
    }

    /// The language's name in itself, as the switch offers it.
    pub fn name(self) -> &'static str {
        match self {
            Language::German => "Deutsch",
            Language::Norwegian => "Norsk",
        }
    }

    /// The app's other language: the one to switch to.
    pub fn other(self) -> Language {
        match self {
            Language::German => Language::Norwegian,
            Language::Norwegian => Language::German,
        }
    }

    /// A number given as `units` of `10^-scale`, e.g. an amount in cents
    /// with `scale` 2, as the language writes it.
    pub fn format_decimal(self, units: i64, scale: u32) -> String {
        let (minus, group_separator) = match self {
            Language::German => ("-", '.'),
            Language::Norwegian => ("\u{2212}", '\u{a0}'),
        };
        let digits = units.unsigned_abs().to_string();
        let scale = scale as usize;
        let digits = format!("{digits:0>width$}", width = scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - scale);

        let mut formatted = String::new();
        if units < 0 {
            formatted.push_str(minus);
        }
        for (i, digit) in whole.chars().enumerate() {
            if i > 0 && (whole.len() - i) % 3 == 0 {
                formatted.push(group_separator);
            }
            formatted.push(digit);
        }
        if !fraction.is_empty() {
            formatted.push(',');
            formatted.push_str(fraction);
        }
        formatted
    }

    /// An amount in minor units with its currency: "-1.234,50 EUR",
    /// "−1 234,50 NOK". Every currency the owner has counts in hundredths.
    pub fn format_money(self, amount: i64, currency: &str) -> String {
        format!("{}\u{a0}{currency}", self.format_decimal(amount, 2))
    }

    /// A date given as `YYYY-MM-DD`, as the language writes it: the same in
    /// both, 17.12.2026. Anything else is shown as it is.
    pub fn format_date(self, date: &str) -> String {
        match (date.get(0..4), date.get(5..7), date.get(8..10)) {
            (Some(year), Some(month), Some(day)) if date.len() == 10 => {
                format!("{day}.{month}.{year}")
            }
            _ => date.to_string(),
        }
    }

    /// A moment given in UTC as RFC 3339 to the second, as the server keeps
    /// it (`2026-12-17T14:03:59Z`), written to the minute with the
    /// language's word for at: "17.12.2026 um 14:03 UTC", "17.12.2026 kl.
    /// 14:03 UTC". Anything else is shown as it is.
    pub fn format_moment(self, moment: &str) -> String {
        let at = match self {
            Language::German => "um",
            Language::Norwegian => "kl.",
        };
        match (moment.get(0..10), moment.get(10..11), moment.get(11..16)) {
            (Some(date), Some("T"), Some(minute)) if moment.ends_with('Z') => {
                format!("{} {at} {minute} UTC", self.format_date(date))
            }
            _ => moment.to_string(),
        }
    }
}

/// The version of the app a build was made from (US-77, US-78): the commit
/// and its date, which the build is given in `MY_MONEY_COMMIT` and
/// `MY_MONEY_COMMIT_DATE` (by `scripts/deploy.sh`). The server and the SPA
/// are built together, so both know the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// The commit's full hash.
    pub commit: String,
    /// When it was committed, in UTC as RFC 3339 to the second, for
    /// [`Language::format_moment`].
    pub date: String,
}

impl Version {
    /// The version this was built from; `None` for a build that was not told,
    /// as on the notebook.
    pub fn built() -> Option<Version> {
        match (
            option_env!("MY_MONEY_COMMIT"),
            option_env!("MY_MONEY_COMMIT_DATE"),
        ) {
            (Some(commit), Some(date)) if !commit.is_empty() => Some(Version {
                commit: commit.to_string(),
                date: date.to_string(),
            }),
            _ => None,
        }
    }

    /// The commit's hash as git shortens it: its first seven characters.
    pub fn short(&self) -> &str {
        self.commit.get(..7).unwrap_or(&self.commit)
    }
}

/// How the deployed version compares to the default branch on GitHub
/// (US-78).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Upstream {
    /// The deployed commit is the branch's newest.
    Same,
    /// The deployed commit has all of the branch's, and more.
    Newer,
    /// The branch has `commits` the deployed version lacks; a commit off the
    /// branch counts so too.
    Behind { commits: u64 },
    /// GitHub does not have the deployed commit: it was never pushed.
    NotOnGitHub,
    /// GitHub could not be asked.
    Unknown,
}

/// What the app tells the server as it asks for the things to do.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThingsToDoQuery {
    /// The commit the app in the browser was built from, if it knows it
    /// (US-77).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// A kind of task among the things to do (US-11), in the order the panel
/// lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TaskKind {
    /// The server runs a newer version than the app in the browser (US-77).
    #[serde(rename = "reload")]
    Reload,
    /// Documents the app could not file by itself wait in the list (US-19).
    #[serde(rename = "to-file")]
    ToFile,
    /// Statements an importer could not read in full are filed only
    /// (US-23).
    #[serde(rename = "not-imported")]
    NotImported,
    /// Statements read by an older recognizer or importer are to be read
    /// again (US-28).
    #[serde(rename = "read-again")]
    ReadAgain,
    /// Statements most likely not uploaded yet (US-30).
    #[serde(rename = "missing")]
    Missing,
    /// Statements are flagged (US-34).
    #[serde(rename = "flagged")]
    Flagged,
    /// Documents of a depot say what the ledger does not hold (US-94).
    #[serde(rename = "depot-mismatches")]
    DepotMismatches,
    /// Transfers are proposed, to confirm or reject (US-47).
    #[serde(rename = "proposed-transfers")]
    ProposedTransfers,
    /// Open transfers are older than two weeks (US-48).
    #[serde(rename = "open-transfers")]
    OpenTransfers,
    /// Transactions are to review (US-40).
    #[serde(rename = "to-review")]
    ToReview,
    /// Transfers between currencies wait for exchange rates Norges Bank
    /// could not be asked for (US-46).
    #[serde(rename = "no-exchange-rate")]
    NoExchangeRate,
    /// Securities whose prices could not be fetched online (US-59).
    #[serde(rename = "no-prices")]
    NoPrices,
    /// The last backup is too old, or there has been none (US-12).
    #[serde(rename = "backup")]
    Backup,
    /// The default branch has commits not deployed (US-78).
    #[serde(rename = "deploy")]
    Deploy,
}

impl TaskKind {
    /// The kind as the dismiss route names it.
    pub fn code(self) -> &'static str {
        match self {
            TaskKind::Reload => "reload",
            TaskKind::ToFile => "to-file",
            TaskKind::NotImported => "not-imported",
            TaskKind::ReadAgain => "read-again",
            TaskKind::Missing => "missing",
            TaskKind::Flagged => "flagged",
            TaskKind::DepotMismatches => "depot-mismatches",
            TaskKind::ProposedTransfers => "proposed-transfers",
            TaskKind::OpenTransfers => "open-transfers",
            TaskKind::ToReview => "to-review",
            TaskKind::NoExchangeRate => "no-exchange-rate",
            TaskKind::NoPrices => "no-prices",
            TaskKind::Backup => "backup",
            TaskKind::Deploy => "deploy",
        }
    }

    /// Whether its line can be dismissed. Not a reload's: dismissing is for
    /// every device, and each app still running an old version needs it
    /// (US-77).
    pub fn dismissable(self) -> bool {
        self != TaskKind::Reload
    }

    /// The kind named `code`, if there is one.
    pub fn from_code(code: &str) -> Option<TaskKind> {
        match code {
            "reload" => Some(TaskKind::Reload),
            "to-file" => Some(TaskKind::ToFile),
            "not-imported" => Some(TaskKind::NotImported),
            "read-again" => Some(TaskKind::ReadAgain),
            "missing" => Some(TaskKind::Missing),
            "flagged" => Some(TaskKind::Flagged),
            "depot-mismatches" => Some(TaskKind::DepotMismatches),
            "proposed-transfers" => Some(TaskKind::ProposedTransfers),
            "open-transfers" => Some(TaskKind::OpenTransfers),
            "to-review" => Some(TaskKind::ToReview),
            "no-exchange-rate" => Some(TaskKind::NoExchangeRate),
            "no-prices" => Some(TaskKind::NoPrices),
            "backup" => Some(TaskKind::Backup),
            "deploy" => Some(TaskKind::Deploy),
            _ => None,
        }
    }
}

/// One line of the things to do: a kind of task that is due, with what it
/// says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThingToDo {
    /// The server runs another version than the app in the browser: a
    /// reload brings it (US-77).
    Reload,
    /// This many documents wait in the list to file (US-19).
    ToFile { documents: u64 },
    /// This many statements are filed but not imported (US-23).
    NotImported { statements: u64 },
    /// This many statements were read by an older recognizer or importer of
    /// these banks, and are to be read again (US-28).
    ReadAgain(ToReadAgain),
    /// This many statements are most likely not uploaded yet (US-30).
    Missing { statements: u64 },
    /// This many statements fail a check and are flagged (US-34).
    Flagged { statements: u64 },
    /// This many documents of a depot say what the ledger does not hold
    /// (US-94).
    DepotMismatches { documents: u64 },
    /// This many transfers are proposed (US-47).
    ProposedTransfers { transfers: u64 },
    /// This many open transfers were booked more than two weeks ago
    /// (US-48).
    OpenTransfers { transfers: u64 },
    /// This many transactions are to review (US-40).
    ToReview { transactions: u64 },
    /// Exchange rates could not be fetched, so transfers between currencies
    /// are not matched until they can be (US-46).
    NoExchangeRate,
    /// These securities' prices could not be fetched online, each with why
    /// (US-59).
    NoPrices { securities: Vec<NoPrice> },
    /// The last confirmed backup is `days_ago` whole days old; `None` if no
    /// backup has been confirmed yet (US-12).
    Backup { days_ago: Option<i64> },
    /// The default branch on GitHub has `commits` the deployed version
    /// lacks (US-78).
    Deploy { commits: u64 },
}

impl ThingToDo {
    /// The kind of task the line is for: what dismissing it names.
    pub fn kind(&self) -> TaskKind {
        match self {
            ThingToDo::Reload => TaskKind::Reload,
            ThingToDo::ToFile { .. } => TaskKind::ToFile,
            ThingToDo::NotImported { .. } => TaskKind::NotImported,
            ThingToDo::ReadAgain(_) => TaskKind::ReadAgain,
            ThingToDo::Missing { .. } => TaskKind::Missing,
            ThingToDo::Flagged { .. } => TaskKind::Flagged,
            ThingToDo::DepotMismatches { .. } => TaskKind::DepotMismatches,
            ThingToDo::ProposedTransfers { .. } => TaskKind::ProposedTransfers,
            ThingToDo::OpenTransfers { .. } => TaskKind::OpenTransfers,
            ThingToDo::ToReview { .. } => TaskKind::ToReview,
            ThingToDo::NoExchangeRate => TaskKind::NoExchangeRate,
            ThingToDo::NoPrices { .. } => TaskKind::NoPrices,
            ThingToDo::Backup { .. } => TaskKind::Backup,
            ThingToDo::Deploy { .. } => TaskKind::Deploy,
        }
    }
}

/// The things to do (US-11): one line per kind of task that is due and has
/// not been dismissed, in the order of [`TaskKind`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThingsToDo {
    /// At most one line per kind.
    pub lines: Vec<ThingToDo>,
}

/// The settings screen's data: moments in UTC as RFC 3339 to the second,
/// for [`Language::format_moment`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// When the API key was made (US-8), never the key itself.
    pub api_key_made_at: Option<String>,
    /// When the backup binary last confirmed a complete backup (US-12).
    pub backup_confirmed_at: Option<String>,
    /// The version the server runs (US-78); `None` if it was not told.
    pub deployed: Option<Version>,
    /// How it compares to the default branch on GitHub (US-78).
    pub upstream: Upstream,
}

/// What the SPA needs to know about the device before it shows anything.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub language: Language,
    /// The currency the overview and the reports are shown in (US-53).
    #[serde(default)]
    pub reporting_currency: ReportingCurrency,
    /// The categories whose trends it shows (US-52).
    #[serde(default)]
    pub trend_choice: TrendChoice,
}

/// Where the device switches its reporting currency (US-53): a `PUT` of a
/// [`ReportingCurrency`], answered `204` with the cookie that keeps it.
pub const REPORTING_CURRENCY_PATH: &str = "/api/reporting-currency";

/// The currency the overview and the reports are shown in (US-53), every
/// amount in another converted into it. NOK until the device switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ReportingCurrency {
    #[default]
    #[serde(rename = "NOK")]
    Nok,
    #[serde(rename = "EUR")]
    Eur,
}

impl ReportingCurrency {
    /// Every one, in the order the switch offers them.
    pub const ALL: [ReportingCurrency; 2] = [ReportingCurrency::Nok, ReportingCurrency::Eur];

    /// The currency's code, as amounts carry it.
    pub fn code(self) -> &'static str {
        match self {
            ReportingCurrency::Nok => "NOK",
            ReportingCurrency::Eur => "EUR",
        }
    }

    /// The reporting currency with the code `code`, if it is one.
    pub fn from_code(code: &str) -> Option<ReportingCurrency> {
        ReportingCurrency::ALL
            .into_iter()
            .find(|currency| currency.code() == code)
    }
}

/// Which reporting currency the overview is asked in (US-53); NOK without.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OverviewQuery {
    #[serde(default)]
    pub currency: ReportingCurrency,
}

/// The net worth in the reporting currency (US-53), and the currencies left
/// out of it, as their rate is missing, in alphabetical order.
#[derive(Clone, Debug, PartialEq)]
pub struct Total {
    pub amount: Money,
    pub missing: Vec<String>,
}

/// The start screen's data (US-70): the owner's accounts with their
/// balances, grouped, and the net worth in each currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overview {
    /// The banks, those with the most transactions in the last three months
    /// first and by name among equals, then the accounts without a bank
    /// (US-75). A group has at least one account.
    pub groups: Vec<Group>,
    /// The net worth in each currency, in alphabetical order: every
    /// account's balance added up, a loan's being negative, a depot's being
    /// the value of its securities (US-61).
    pub net_worth: Vec<Money>,
    /// The currency asked for (US-53).
    #[serde(default)]
    pub reporting_currency: ReportingCurrency,
    /// The net worth of each currency, by its code, in the reporting
    /// currency at the latest rate (US-53); a currency whose rate is missing
    /// is not in it.
    #[serde(default)]
    pub converted: std::collections::BTreeMap<String, i64>,
}

impl Overview {
    /// Every account of every group, closed ones included.
    pub fn accounts(&self) -> impl Iterator<Item = &AccountSummary> {
        self.groups.iter().flat_map(|group| &group.accounts)
    }

    /// The net worth in the currencies an open account is in, or, `with_closed`
    /// accounts shown, in all of them (US-76).
    pub fn net_worth_shown(&self, with_closed: bool) -> Vec<&Money> {
        self.net_worth
            .iter()
            .filter(|total| {
                with_closed
                    || self
                        .accounts()
                        .any(|account| !account.closed && account.currency == total.currency)
            })
            .collect()
    }

    /// The net worth shown, `with_closed` accounts or not, as one total in
    /// the reporting currency (US-53), without the currencies whose rate is
    /// missing, which it names.
    pub fn total(&self, with_closed: bool) -> Total {
        let mut amount = 0;
        let mut missing = Vec::new();
        for net_worth in self.net_worth_shown(with_closed) {
            match self.converted.get(&net_worth.currency) {
                Some(converted) => amount += converted,
                None => missing.push(net_worth.currency.clone()),
            }
        }
        Total {
            amount: Money {
                currency: self.reporting_currency.code().to_string(),
                amount,
            },
            missing,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub kind: GroupKind,
    /// Those with the most transactions in the last three months first,
    /// among equals the higher balance, then by name; closed ones included.
    pub accounts: Vec<AccountSummary>,
}

/// What a group of the overview holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "name", rename_all = "snake_case")]
pub enum GroupKind {
    /// The accounts at one bank, its loans included.
    Bank(String),
    /// The accounts at no bank.
    NoBank,
}

/// One account with its current balance: the sum of all its transactions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountSummary {
    pub id: i64,
    pub name: String,
    pub currency: String,
    pub closed: bool,
    pub balance: i64,
    /// Its number and its IBAN (US-18), as on its page.
    #[serde(default)]
    pub number: Option<String>,
    #[serde(default)]
    pub iban: Option<String>,
    /// Its statements are not imported (US-80), as on its page.
    #[serde(default)]
    pub without_statements: bool,
    /// The closing date the owner set (US-80, US-82), as on its page; one
    /// set closes the account.
    #[serde(default)]
    pub closing_date: Option<String>,
    /// Its result booked at closing (US-80), as on its page.
    #[serde(default)]
    pub result: Option<AccountResult>,
    /// The id of the depot whose cash account it is (ADR-0013), as on its
    /// page (US-92).
    #[serde(default)]
    pub depot: Option<i64>,
    /// It is a depot: its balance is the market value of its securities, and it
    /// leads to the table of securities (US-61).
    #[serde(default)]
    pub securities: bool,
}

/// Whether an account's statements are imported (US-80).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WithoutStatements {
    /// Its statements are not imported: transfers to and from it book its
    /// legs, derived from the other account's statement.
    pub without: bool,
}

/// The day an account was closed, as the owner sets it (US-80, US-82).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Closing {
    /// `YYYY-MM-DD`, which closes the account: transfers to and from it
    /// after its last imported statement, up to that day, book its legs,
    /// derived from the other account's statement, and one without
    /// imported statements has its remainder booked as its result that
    /// day. `None` takes it away: the account is open again, unless
    /// KMyMoney had it closed, and such an account's result is then booked
    /// on the day of its last transfer out.
    pub closing_date: Option<String>,
}

/// An account's remainder at closing, booked as its result (US-80).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountResult {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// In the account's currency: a gain is positive.
    pub amount: i64,
    /// The category chosen for every result, named in the device's
    /// language; `None` until the owner chooses one.
    pub category: Option<AccountName>,
}

/// An account's number and IBAN, as the owner corrects them (US-22): either
/// may be none, and a blank one is none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountNumber {
    pub number: Option<String>,
    pub iban: Option<String>,
}

/// An account's new name (US-92).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountRename {
    pub name: String,
}

/// Why an account was not renamed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameProblem {
    /// Another account has the name already.
    Taken,
    /// No name at all.
    Empty,
}

/// The depot whose cash account an account is, or none (US-92).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DepotChoice {
    pub depot: Option<i64>,
}

/// Why an account's number was not changed (US-22).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberProblem {
    /// The account named here has the number already: a statement would be
    /// filed under one of the two.
    Taken { account: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Money {
    pub currency: String,
    pub amount: i64,
}

/// Which page of an account's transactions to send (US-16). Newest first;
/// without `before` or `at`, from the newest on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransactionQuery {
    /// The page after the row with this id: the rows older than it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    /// The rows from the one with this id on, it included: where a transfer
    /// leads from the other account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    /// The rows from this day (`YYYY-MM-DD`) back: a chosen month's or
    /// year's last day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// Only the rows whose payee or statement text holds this, or whose
    /// amount it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    /// Only the rows whose category was set automatically (US-38), which
    /// the review list leaves out (US-40).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
}

/// One page of an account's transactions (US-16).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransactionPage {
    pub account: AccountSummary,
    /// The ledger's depots, by name: to choose the one whose cash account
    /// it is (US-92).
    #[serde(default)]
    pub depots: Vec<AccountName>,
    /// The years the account has transactions in, newest first: to jump to.
    pub years: Vec<i32>,
    /// Newest first.
    pub rows: Vec<TransactionRow>,
    /// Whether older rows follow: the next page is `before` the last row.
    pub more: bool,
}

/// What one transaction does to the account: a row of its list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransactionRow {
    /// The row's own id, to page and to lead to it.
    pub id: i64,
    pub date: String,
    pub payee: Option<String>,
    /// Whether the payee is an intermediary, Vipps or PayPal, the statement
    /// text naming no party behind it (US-36).
    #[serde(default)]
    pub payee_intermediary: bool,
    /// In the account's currency.
    pub amount: i64,
    /// The account's balance once this transaction is counted.
    pub balance: i64,
    pub category: Categorized,
    /// Whether the category was taken over from KMyMoney (US-29), until
    /// the owner changes it.
    #[serde(default)]
    pub category_from_kmymoney: bool,
    /// Whether the category was set automatically (US-38) or only proposed
    /// (US-39), until the owner changes or confirms it.
    #[serde(default)]
    pub category_guess: Option<Guess>,
    /// For a transfer: the other account's side of it.
    pub transfer: Option<OtherSide>,
    /// For an open transfer, a transaction set to be a transfer to another
    /// of the owner's accounts (US-47), or with the IBAN of one (US-48),
    /// whose other side is not matched yet: that account.
    #[serde(default)]
    pub transfer_to: Option<AccountName>,
    /// Whether it was imported from a statement.
    #[serde(default)]
    pub imported: bool,
    /// Whether it is derived (US-80): the leg of a transfer on an account
    /// without imported statements, from the other leg's statement, or
    /// such an account's result at closing.
    #[serde(default)]
    pub derived: bool,
    /// What it is as part of a transfer (ADR-0010).
    #[serde(default)]
    pub status: LegStatus,
    /// What the owner may do with it, as the server says (ADR-0010): the
    /// app offers nothing else.
    #[serde(default)]
    pub may: May,
    /// The details, shown when the row is tapped.
    pub statement_text: Option<String>,
    pub splits: Vec<SplitLine>,
    /// What an imported statement prints of it besides (US-23).
    #[serde(default)]
    pub facts: Facts,
    /// Whether it may still change: its statement does not add up, and
    /// will be read again with a fixed importer (US-34).
    #[serde(default)]
    pub possibly_changing: bool,
    /// For a buy, a sale or a distribution on a depot's cash account: its
    /// security, and the units (US-82).
    #[serde(default)]
    pub trade: Option<TradeLine>,
}

/// A trade a transaction on a depot's cash account is (US-82).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TradeLine {
    pub security: String,
    /// Millionths of a unit, negative for units sold; `None` for a
    /// distribution, or a trade whose units are not known.
    pub units: Option<i64>,
    /// Whether the units are worked out from the change in units the
    /// statements print, not read from a notice or a report.
    #[serde(default)]
    pub worked_out: bool,
}

/// What a statement prints of a transaction besides its booking date,
/// amount and text (US-23), where present: none for the history from
/// KMyMoney.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    /// `YYYY-MM-DD`: when the card was used.
    pub date_of_use: Option<String>,
    /// `YYYY-MM-DD`: from when interest counts.
    pub value_date: Option<String>,
    /// The other party's name, as printed: a shop, a person, a company.
    pub other_party: Option<String>,
    /// The kind of transaction, as the bank names it: "Lastschriften",
    /// "Mastercard".
    pub kind: Option<String>,
    /// The bank's own category of a card payment: "Lebensmittel".
    pub bank_category: Option<String>,
    /// The other party's.
    pub iban: Option<String>,
    pub bic: Option<String>,
    pub reference: Option<String>,
    /// The amount in the currency it was paid in, where that is another.
    pub original: Option<Money>,
    /// The account's currency for one unit of the other, as a decimal
    /// number with a point: "12.1454" NOK for one euro. A bank printing it
    /// the other way round has it turned around by its importer.
    pub exchange_rate: Option<String>,
    /// In the account's currency.
    pub card_fee: Option<i64>,
    /// The bank's own reference of the transaction.
    pub archive_reference: Option<String>,
    /// The security a trade or a distribution is of, by the WKN the
    /// statement prints with it (US-82).
    #[serde(default)]
    pub security: Option<String>,
}

impl Facts {
    /// Whether the statement printed nothing besides: as for the history.
    pub fn is_empty(&self) -> bool {
        *self == Facts::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Categorized {
    /// In no category, such as a transfer.
    None,
    /// In one category, named `Parent › Name` in the device's language.
    One { name: String },
    /// Split into this many parts.
    Split { parts: usize },
}

/// The other account's side of a transfer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OtherSide {
    pub account_id: i64,
    pub account_name: String,
    /// The other account's row for the same transfer.
    pub row_id: i64,
    /// In the other account's currency.
    pub amount: i64,
    pub currency: String,
    /// Whether the app matched the two legs by itself (US-44), each from
    /// its own statement.
    #[serde(default)]
    pub automatic: bool,
}

/// One part of a transaction in one category.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplitLine {
    /// The category's id, to change the split by (US-42).
    #[serde(default)]
    pub category_id: i64,
    pub category: String,
    pub amount: i64,
    pub currency: String,
    /// The part's own note (US-42), if it has one.
    #[serde(default)]
    pub note: Option<String>,
}

/// How the app came to a category the owner has not set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guess {
    /// The payee has always had it (US-38).
    Automatic,
    /// The payee has had it most often, or last on a tie (US-39): not
    /// reviewed until the owner confirms it.
    Proposed,
}

/// What a leg is as part of a transfer (ADR-0010).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegStatus {
    /// Income or spending, nothing said of it.
    #[default]
    Plain,
    /// A leg of a transfer taken over from KMyMoney.
    History,
    /// A leg of a transfer the app matched.
    Matched,
    /// A leg of a transfer the owner confirmed or joined.
    Joined,
    /// A leg of a proposed transfer, for the owner to confirm or reject.
    Proposed,
    /// An open transfer: one to another of the owner's accounts, whose
    /// other leg is not matched yet.
    Open,
    /// One the owner said is no transfer.
    NotTransfer,
}

impl LegStatus {
    pub const ALL: [LegStatus; 7] = [
        LegStatus::Plain,
        LegStatus::History,
        LegStatus::Matched,
        LegStatus::Joined,
        LegStatus::Proposed,
        LegStatus::Open,
        LegStatus::NotTransfer,
    ];

    /// As the ledger stores it.
    pub fn as_str(self) -> &'static str {
        match self {
            LegStatus::Plain => "plain",
            LegStatus::History => "history",
            LegStatus::Matched => "matched",
            LegStatus::Joined => "joined",
            LegStatus::Proposed => "proposed",
            LegStatus::Open => "open",
            LegStatus::NotTransfer => "not_transfer",
        }
    }

    /// The status the ledger stores as `stored`.
    pub fn parse(stored: &str) -> Option<LegStatus> {
        LegStatus::ALL
            .into_iter()
            .find(|status| status.as_str() == stored)
    }

    /// Whether the leg is in a transaction with another: a transfer, with
    /// no category, payee or parts of its own.
    pub fn in_transfer(self) -> bool {
        matches!(
            self,
            LegStatus::History | LegStatus::Matched | LegStatus::Joined
        )
    }
}

/// What the owner may do with a row (ADR-0010), as the server says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct May {
    /// Set its category, one in place of any other (US-41): not on a
    /// split, changed as parts.
    pub category: bool,
    /// Split it into parts (US-42).
    pub split: bool,
    /// Set its payee (US-36).
    pub payee: bool,
    /// Join it with another into a transfer, or set it to be one to
    /// another account (US-47).
    pub join: bool,
    /// Undo the transfer it is in (US-47).
    pub undo: bool,
}

/// What a transaction's details show that its line does not (US-73): a tap
/// opens them only if there is something.
#[derive(Clone, Debug, PartialEq)]
pub struct Details<'a> {
    /// Unless it is the payee's name over again, or on the line already.
    pub statement_text: Option<&'a str>,
    /// The parts of a split, with their amounts; one category alone is on
    /// the line already.
    pub splits: &'a [SplitLine],
    /// The other side of a transfer, unless the line shows it already:
    /// the other account, and in the same currency the line's amount
    /// turned around.
    pub other_side: Option<&'a OtherSide>,
    /// What the statement prints besides (US-23).
    pub facts: Option<&'a Facts>,
    /// Whether it may still change (US-34), which the line marks too.
    pub possibly_changing: bool,
    /// The category, if it was set automatically (US-38) or proposed
    /// (US-39), which the line marks too: the details say why.
    pub guessed_category: Option<(&'a str, Guess)>,
}

impl Details<'_> {
    pub fn is_empty(&self) -> bool {
        self.statement_text.is_none()
            && self.splits.is_empty()
            && self.other_side.is_none()
            && self.facts.is_none()
            && !self.possibly_changing
            && self.guessed_category.is_none()
    }
}

/// Which line a transaction has: the phone's leaves out what a wider
/// screen has room for (US-74).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// Date, payee, amount, category or number of parts, balance.
    Narrow,
    /// Also the statement text, and a split's categories in place of their
    /// number.
    Wide,
}

impl TransactionRow {
    /// The statement text, unless it is the payee's name over again.
    pub fn statement_text_of_its_own(&self) -> Option<&str> {
        self.statement_text.as_deref().filter(|text| {
            self.payee
                .as_deref()
                .is_none_or(|payee| !same_words(text, payee))
        })
    }

    /// What the details add to the `line`, on an account in `currency`.
    pub fn details(&self, currency: &str, line: Line) -> Details<'_> {
        let narrow = line == Line::Narrow;
        Details {
            statement_text: self.statement_text_of_its_own().filter(|_| narrow),
            splits: match self.category {
                // The wide line names the parts, but leaves out their amounts.
                Categorized::Split { .. } => &self.splits,
                _ => &[],
            },
            // The line shows the other account in place of a category; its
            // amount is then the line's turned around, unless in another
            // currency.
            other_side: self.transfer.as_ref().filter(|other| {
                !(self.category == Categorized::None
                    && other.currency == currency
                    && other.amount == -self.amount)
            }),
            facts: Some(&self.facts).filter(|facts| !facts.is_empty()),
            possibly_changing: self.possibly_changing,
            guessed_category: match (&self.category, self.category_guess) {
                (Categorized::One { name }, Some(guess)) => Some((name, guess)),
                _ => None,
            },
        }
    }
}

/// The same words, whatever their case and the spaces between them.
fn same_words(a: &str, b: &str) -> bool {
    a.split_whitespace()
        .map(str::to_lowercase)
        .eq(b.split_whitespace().map(str::to_lowercase))
}

/// What became of a batch of uploaded files (US-17): one line per file, in
/// the order they were sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Upload {
    pub lines: Vec<UploadLine>,
}

/// One uploaded file, and what became of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UploadLine {
    /// The file's name, as the device had it.
    pub file: String,
    pub outcome: Outcome,
    /// The transactions of a statement it replaced (US-27) that are gone
    /// from the ledger, carrying what the owner had set on them (US-41).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<GoneTransaction>,
}

/// A transaction gone from the ledger, and what the owner had set on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GoneTransaction {
    pub transaction: ReadTransaction,
    pub interpretation: Interpretation,
}

/// What became of one uploaded file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Recognized and filed in the statement archive (US-18, US-21).
    Filed(Filing),
    /// A statement filed and imported (US-23): it added this many
    /// transactions.
    Imported { filing: Filing, transactions: u64 },
    /// A statement filed, but not imported: its importer could not read all
    /// of it (US-23).
    NotImported {
        filing: Filing,
        problem: ImportProblem,
    },
    /// A statement filed, but not imported: a later issued statement of the
    /// account, `by`, covers its whole period and replaces it (US-27).
    Replaced { filing: Filing, by: OtherStatement },
    /// Kept whole, in the list of documents to file (US-19): what the app
    /// read of it, if it is a statement or bank document whose number
    /// belongs to no account.
    ToFile(Option<ReadDocument>),
    /// The same file, or a statement of the same account and period, is
    /// kept already: this one, uploaded as `file`, is not kept.
    AlreadyThere { place: Place, file: String },
    /// Not kept, for this reason.
    Refused(Refusal),
}

/// Where a document is: filed, or in the list to file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Filed(Filing),
    /// In the list, with what the app read of it, if anything.
    ToFile(Option<ReadDocument>),
}

/// Why an importer could not read a statement in full (US-23).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportProblem {
    /// Its layout is not the one the importer knows.
    Layout,
    /// A line the importer does not understand, as printed.
    Line(String),
    /// Its period overlaps in part that of this statement of the account,
    /// which is imported (US-27).
    Overlaps(OtherStatement),
}

/// Another statement of the same account (US-27), to name and lead to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherStatement {
    /// The document's id, to open it in the archive.
    pub id: i64,
    pub period: Period,
}

/// The statements filed but not imported (US-23), oldest period first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NotImported {
    pub statements: Vec<StatementNotImported>,
}

/// The statements most likely not uploaded yet (US-30), by bank and
/// account, then by when they are missing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MissingStatements {
    /// Gaps and overdue statements alike.
    pub missing: Vec<MissingStatement>,
}

/// Where an account's statements most likely miss some.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MissingStatement {
    /// The account's id, to lead to its documents in the archive.
    pub account_id: i64,
    pub bank: String,
    pub account: String,
    /// How many statements are probably missing here: at least one.
    pub statements: u64,
    pub missing: Missing,
}

/// What of an account's statements is missing (US-30), from 1.1.2025 on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "missing", rename_all = "snake_case")]
pub enum Missing {
    /// Between two statements: the days that no statement covers, if any,
    /// and the statement numbers skipped, if any; at least one of them.
    Gap {
        days: Option<Period>,
        numbers: Option<Numbers>,
    },
    /// The last statement ended longer ago than the account's usual
    /// interval between statements, plus two weeks: none covers the days
    /// from `since` on (`YYYY-MM-DD`).
    Overdue { since: String },
}

/// Statement numbers from `first` to `last`, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Numbers {
    pub first: i64,
    pub last: i64,
}

/// A security whose prices could not be fetched online (US-59), and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoPrice {
    /// The security's name.
    pub security: String,
    pub reason: NoPriceReason,
}

/// Why a security's prices could not be fetched online (US-59).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoPriceReason {
    /// The security has no ISIN to look it up by.
    NoIsin,
    /// Yahoo Finance knows no security of its ISIN.
    NotFound,
    /// Yahoo Finance could not be asked, or its answer not read.
    Failed,
}

/// The statements to read again (US-28): read by an older version of the
/// recognizer or the importer of their bank than the app has now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToReadAgain {
    /// The banks whose recognizer or importer changed, by name, as the app
    /// shows them.
    pub banks: Vec<String>,
    pub statements: u64,
}

/// What reading the statements again changed (US-28): the statements that
/// changed, oldest period first. Those that did not change are not listed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadAgain {
    pub statements: Vec<StatementChanged>,
}

/// A statement that changed on reading it again, and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatementChanged {
    /// The document's id, to open it in the archive.
    pub id: i64,
    /// How it is filed now; `None` if it waits in the list to file.
    pub filing: Option<Filing>,
    pub changes: Vec<StatementChange>,
}

/// One change to a statement on reading it again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
// Sent once as JSON, never kept in numbers: its size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum StatementChange {
    /// Recognized with another account or period: it was filed so before;
    /// `None` if it waited in the list to file.
    Refiled { was: Option<Filing> },
    /// Imported now, which it was not before: its transactions came in.
    NowImported,
    /// Imported no longer: its transactions left the ledger.
    NoLongerImported,
    /// A transaction it prints that was not in the ledger.
    Added { transaction: ReadTransaction },
    /// A transaction that is gone from the ledger, with what the owner had
    /// set on it, if anything.
    Gone {
        transaction: ReadTransaction,
        interpretation: Option<Interpretation>,
    },
    /// A transaction still there, its facts corrected: as it `was`, and as
    /// it is `now`. What the owner set on it stays.
    Changed {
        was: ReadTransaction,
        now: ReadTransaction,
    },
}

/// A transaction's facts, as read from its statement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadTransaction {
    /// The booking date, `YYYY-MM-DD`.
    pub date: String,
    /// In `currency`, the account's.
    pub amount: i64,
    pub currency: String,
    pub statement_text: Option<String>,
    #[serde(default)]
    pub facts: Facts,
}

/// What the owner set on a transaction: its payee and its categories, named
/// `Parent › Name` in the device's language.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Interpretation {
    pub payee: Option<String>,
    pub categories: Vec<String>,
}

/// A statement filed but not imported, and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatementNotImported {
    /// The document's id, to open it in the archive.
    pub id: i64,
    pub filing: Filing,
    pub problem: ImportProblem,
}

/// Why an uploaded file was not kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    NotPdf,
    /// A file in an uploaded zip that is not a PDF (US-91): not read.
    NotPdfInZip,
    /// A zip in an uploaded zip (US-91): not read.
    ZipInZip,
    /// A zip, or a file in one, that cannot be read (US-91).
    BrokenZip,
    /// It could not be stored, for a fault of the app's: worth sending again.
    NotStored,
}

/// Where a document is filed: its bank, account, and period or date.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Filing {
    /// The bank's name, as recognized or as the owner chose it.
    pub bank: String,
    /// The account's name; `None` for a document filed under no account.
    pub account: Option<String>,
    pub kind: Kind,
}

/// What a document is, with when it is of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Statement(Period),
    /// Any other document of a bank, of one day (`YYYY-MM-DD`), of a type
    /// (US-21) if the app recognized it or the owner gave one.
    BankDocument {
        date: String,
        #[serde(default)]
        document_type: Option<DocumentType>,
    },
}

impl Kind {
    /// A bank document of `date` and `document_type`.
    pub fn bank_document(date: &str, document_type: Option<DocumentType>) -> Kind {
        Kind::BankDocument {
            date: date.into(),
            document_type,
        }
    }
}

/// What a bank document is about (US-21), as found in the owner's folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentType {
    /// What the bank reports to the tax authorities for a year:
    /// Steuerbescheinigung, årsoppgave.
    TaxSummary,
    /// The fees and interest of a year or quarter: Entgeltaufstellung,
    /// gebyroppgave.
    FeeStatement,
    /// What a depot holds: Halvårsoppgave, Beholdningsoversikt.
    DepotReport,
    /// One payment in or out, or a trade: Melding om kreditering.
    TransactionNotice,
    /// A change of an account's or a loan's interest rate.
    InterestChange,
    /// A change of the terms, prices or conditions of the bank's services.
    ChangeOfTerms,
    /// Terms, price lists and information sheets as such.
    TermsAndConditions,
    /// Anything else the bank wrote.
    Letter,
}

impl DocumentType {
    /// Every type, in the order the app offers them.
    pub const ALL: [DocumentType; 8] = [
        DocumentType::TaxSummary,
        DocumentType::FeeStatement,
        DocumentType::DepotReport,
        DocumentType::TransactionNotice,
        DocumentType::InterestChange,
        DocumentType::ChangeOfTerms,
        DocumentType::TermsAndConditions,
        DocumentType::Letter,
    ];

    /// Its name in code and in the ledger: `tax_summary`.
    pub fn code(self) -> &'static str {
        match self {
            DocumentType::TaxSummary => "tax_summary",
            DocumentType::FeeStatement => "fee_statement",
            DocumentType::DepotReport => "depot_report",
            DocumentType::TransactionNotice => "transaction_notice",
            DocumentType::InterestChange => "interest_change",
            DocumentType::ChangeOfTerms => "change_of_terms",
            DocumentType::TermsAndConditions => "terms_and_conditions",
            DocumentType::Letter => "letter",
        }
    }

    /// The type with this [`DocumentType::code`].
    pub fn from_code(code: &str) -> Option<DocumentType> {
        DocumentType::ALL.into_iter().find(|t| t.code() == code)
    }
}

/// What the app read of a recognized document whose number belongs to no
/// account: a statement (US-18) or a bank document (US-21).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadDocument {
    /// The bank's name, as the app recognizes its documents.
    pub bank: String,
    /// The account's number, as the document prints it.
    pub number: String,
    pub kind: Kind,
}

/// The list of documents to file (US-19), with what filing one offers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToFile {
    /// Oldest upload first.
    pub documents: Vec<DocumentToFile>,
    /// The ledger's banks, by name.
    pub banks: Vec<String>,
    /// Every account but the depots, by name.
    pub accounts: Vec<AccountChoice>,
}

/// A document waiting to be filed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocumentToFile {
    pub id: i64,
    /// The file's name, as the device had it.
    pub file: String,
    /// In UTC as RFC 3339 to the second.
    pub uploaded_at: String,
    /// A recognized document whose number belongs to no account: what the
    /// app read.
    pub read: Option<ReadDocument>,
    /// How it was filed: by hand, under an account the ledger has no more;
    /// or until it was sent back to the list (US-22).
    pub was: Option<Filing>,
    /// A recognized statement whose accounts the ledger does not have: the
    /// accounts proposed for it, filled in from the statement (US-92).
    #[serde(default)]
    pub proposed: Option<ProposedAccounts>,
}

/// The accounts a statement is proposed to be filed under (US-92): its own
/// account and, for a statement of a depot's cash account, the depot
/// (ADR-0013), each new or one the ledger has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProposedAccounts {
    pub account: Proposed,
    pub depot: Option<Proposed>,
}

/// An account proposed for a statement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proposed {
    /// One the ledger has, by its name: taken as it is.
    Existing { name: String },
    /// A new one, as the statement fills it in.
    New(NewAccountDetails),
}

/// A new account, as proposed from a statement or as the owner changed it
/// before confirming it (US-92).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewAccountDetails {
    pub name: String,
    pub bank: String,
    pub number: Option<String>,
    pub iban: Option<String>,
    pub currency: String,
    /// In minor units: the balance it starts at, that of its first
    /// statement; `None` where it could not be read. A depot holds no
    /// money and has none.
    pub opening: Option<i64>,
}

/// An account a document can be filed under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountChoice {
    pub name: String,
    /// The bank it is at, if any: what filing by hand offers it under.
    pub bank: Option<String>,
    /// Whether it has a number or an IBAN: one without can take a
    /// statement's.
    pub numbered: bool,
}

/// How the owner files a document of the list (US-19).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum FileAs {
    /// A document the app did not recognize, as the owner says: under the
    /// bank and account, or none, as this kind.
    ByHand {
        bank: String,
        account: Option<String>,
        kind: Kind,
    },
    /// A statement whose number belongs to no account: under this account,
    /// which has no number and takes the statement's.
    UnderAccount { account: String },
    /// A statement whose accounts the ledger does not have: under the
    /// accounts proposed for it (US-92), as the owner changed them; `None`
    /// for one proposed that the ledger has, taken as it is.
    NewAccount {
        account: Option<NewAccountDetails>,
        depot: Option<NewAccountDetails>,
    },
}

/// Several documents of the list to file, filed together (US-90): under
/// one bank and account, or none, as one kind, each dated by its file's
/// name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileMany {
    pub documents: Vec<i64>,
    pub bank: String,
    pub account: Option<String>,
    pub kind: KindOfMany,
}

/// What documents filed together are, the date coming from each one's
/// name: a statement's period ends on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindOfMany {
    Statement,
    BankDocument {
        #[serde(default)]
        document_type: Option<DocumentType>,
    },
}

impl KindOfMany {
    /// Of the day `date`.
    pub fn of(&self, date: String) -> Kind {
        match self {
            KindOfMany::Statement => Kind::Statement(Period {
                start: None,
                end: date,
            }),
            KindOfMany::BankDocument { document_type } => Kind::BankDocument {
                date,
                document_type: *document_type,
            },
        }
    }
}

/// What came of documents filed together: the names of those left in the
/// list, as their file's name has no date.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FiledMany {
    pub not_dated: Vec<String>,
}

/// Why a document could not be filed as asked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilingProblem {
    /// Another account has the name already.
    NameTaken,
    /// The statement's opening balance could not be read, which a new
    /// account would start at.
    NoOpeningBalance,
    /// A new account's number and IBAN, or a new depot's number, that are
    /// not the statement's: it would not be filed under it (US-92).
    NotItsNumber,
    /// Another account has a new account's number or IBAN.
    NumberTaken { account: String },
    /// The form does not fit the document: no such account, one with a
    /// number already, no bank, a date that is none.
    Invalid,
}

/// The statement archive (US-20): every filed document, by bank, then by
/// account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Archive {
    /// By name.
    pub banks: Vec<ArchiveBank>,
}

/// A bank's documents in the archive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArchiveBank {
    pub name: String,
    /// The accounts at the bank with documents, closed ones included, by
    /// name.
    pub accounts: Vec<ArchiveAccount>,
    /// The bank's documents that concern no account, newest first.
    pub documents: Vec<ArchiveEntry>,
}

/// An account's documents in the archive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArchiveAccount {
    pub id: i64,
    pub name: String,
    pub closed: bool,
    /// Newest first.
    pub documents: Vec<ArchiveEntry>,
}

/// A document as the archive lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArchiveEntry {
    pub id: i64,
    pub kind: Kind,
}

/// A filed document, opened in the archive (US-20).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArchivedDocument {
    pub id: i64,
    /// The file's name, as the device had it.
    pub file: String,
    /// In UTC as RFC 3339 to the second.
    pub uploaded_at: String,
    pub filing: Filing,
    /// The account's id, if it is filed under one.
    pub account_id: Option<i64>,
    /// Whether the app recognized it and read its filing from it; else the
    /// owner filed it by hand.
    pub recognized: bool,
    /// Whether it can be refiled by hand or sent back to the list (US-22):
    /// any but a statement the app recognized, filed as it reads it.
    pub refilable: bool,
    /// For a statement an importer read: what it read of it (US-23).
    #[serde(default)]
    pub import: Option<StatementImport>,
}

/// A security a month of a depot does not add up for (US-82): its trades
/// that month, as the statement of the cash account prints them, leave
/// units unexplained, or have none from any source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unreconciled {
    pub security: String,
    pub isin: String,
    /// The units held at the month end beyond what the trades explain, in
    /// millionths of a unit; negative for fewer.
    pub difference: i64,
    /// How many of its trades that month have no units.
    pub unknown: u64,
}

/// What an importer made of a statement (US-23).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
// Sent as JSON, a few at a time: the size of a variant does not matter.
#[allow(clippy::large_enum_variant)]
pub enum StatementImport {
    /// Read in full: its number, as printed, its balances, and how many of
    /// its transactions are in the ledger.
    Imported {
        number: Option<i64>,
        opening: Money,
        closing: Money,
        transactions: u64,
        /// The importer and its version that read it (US-28).
        importer: String,
        /// How its transactions miss its closing balance; `None` if they
        /// add up (US-31).
        incomplete: Option<Incomplete>,
        /// How its opening balance misses the closing balance of the
        /// account's statement before it; `None` if it is that, or if no
        /// statement comes before it (US-32).
        discontinuity: Option<Discontinuity>,
        /// For the account's first statement, by period: how its balance
        /// on 31.12.2024 misses the account's balance in the ledger that
        /// day, from KMyMoney; `None` if it is that, if it is not the
        /// first, or if the account has no history from KMyMoney (US-33).
        against_kmymoney: Option<AgainstKmymoney>,
        /// For a statement of a depot's cash account: the securities whose
        /// trades that month do not add up to the change in their units
        /// (US-82), until a document gives the units that are missing.
        #[serde(default)]
        unreconciled: Vec<Unreconciled>,
    },
    /// Not imported, and why.
    NotImported {
        problem: ImportProblem,
        importer: String,
    },
    /// Not imported: this later issued statement of the account covers its
    /// whole period and replaces it (US-27).
    Replaced(OtherStatement),
    /// Not imported: its period overlaps in part that of this statement of
    /// the account, which is imported (US-27).
    Overlaps(OtherStatement),
}

impl StatementImport {
    /// Whether it is flagged (US-34): it does not add up, or it fails
    /// another check and the owner has not accepted that.
    pub fn flagged(&self) -> bool {
        match self {
            StatementImport::Imported {
                incomplete,
                discontinuity,
                against_kmymoney,
                unreconciled,
                ..
            } => {
                !unreconciled.is_empty()
                    || incomplete.is_some()
                    || discontinuity.as_ref().is_some_and(|d| d.accepted.is_none())
                    || against_kmymoney
                        .as_ref()
                        .is_some_and(|a| a.accepted.is_none())
            }
            _ => false,
        }
    }
}

/// A statement whose transactions do not add up to its closing balance
/// (US-31). It cannot be accepted: its importer is wrong.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Incomplete {
    /// Its closing balance less its opening balance and all its
    /// transactions, those before the cutover too.
    pub difference: Money,
    /// Why, most likely (US-34); `None` if not worked out yet: an older
    /// importer read it, and it is to be read again.
    pub likely: Option<Misread>,
}

/// Why a statement most likely does not add up (US-34), from the
/// difference alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "likely", rename_all = "snake_case")]
pub enum Misread {
    /// Off by twice this transaction: read with the wrong sign.
    WrongSign(Suspect),
    /// Off by this transaction: read twice.
    ReadTwice(Suspect),
    /// Neither: a transaction not read.
    NotRead,
}

/// A transaction a check names as the likely reason it failed (US-34).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suspect {
    /// Its booking date, `YYYY-MM-DD`.
    pub date: String,
    pub statement_text: Option<String>,
    pub amount: Money,
}

/// A statement whose opening balance is not the closing balance of the
/// account's statement before it (US-32).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Discontinuity {
    /// The statement before it, by period.
    pub previous: OtherStatement,
    /// Its opening balance less the previous one's closing balance.
    pub difference: Money,
    /// Why, most likely (US-34); `None` if neither reason fits.
    pub likely: Option<Gap>,
    /// The owner's reason, if they accepted it (US-34): it is not flagged.
    pub accepted: Option<String>,
}

/// Why a statement most likely does not continue the one before (US-34).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    /// A statement is missing between them: these days no statement
    /// covers, or these numbers skipped, or both.
    Missing {
        days: Option<Period>,
        numbers: Option<Numbers>,
    },
    /// Their periods overlap.
    Overlap,
}

/// The account's first statement, whose balance on 31.12.2024 is not the
/// account's in the ledger then, from KMyMoney (US-33).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgainstKmymoney {
    /// Its balance then less the ledger's.
    pub difference: Money,
    /// The transaction of the account's last month in KMyMoney that makes
    /// the difference, if one does: probably one KMyMoney has that the
    /// bank booked after the cutover (US-34).
    pub in_kmymoney: Option<Suspect>,
    /// The owner's reason, if they accepted it (US-34): it is not flagged.
    pub accepted: Option<String>,
}

/// The days a statement covers, `YYYY-MM-DD`, both included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    /// `None` for an account's first statement, which names no previous
    /// balance.
    pub start: Option<String>,
    pub end: String,
}

/// An IBAN in groups of four, as banks print it: "NO12 1234 5678 903",
/// however it was written.
pub fn iban_in_groups(iban: &str) -> String {
    let plain: Vec<char> = iban.chars().filter(|c| !c.is_whitespace()).collect();
    plain
        .chunks(4)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_amount_is_read_as_either_language_writes_it_or_with_a_point() {
        let read = parse_amount;
        assert_eq!(read("12,50"), Some(12_50));
        assert_eq!(read("-12,5"), Some(-12_50));
        assert_eq!(read("\u{2212}3,00"), Some(-3_00));
        assert_eq!(read(" 1.234,56 "), Some(1_234_56));
        assert_eq!(read("1\u{a0}234,56"), Some(1_234_56));
        assert_eq!(read("1 234"), Some(1_234_00));
        assert_eq!(read("+7"), Some(7_00));
        // A point before one or two digits at the end is the decimals'.
        assert_eq!(read("12.5"), Some(12_50));
        assert_eq!(read("12.50"), Some(12_50));
        assert_eq!(read("1.234"), Some(1_234_00));
        assert_eq!(read(",5"), Some(50));
        for no in [
            "",
            "-",
            "abc",
            "1,234",
            "1,2,3",
            "12,5x",
            "1.2.3,4.5",
            "--1",
            ",",
        ] {
            assert_eq!(read(no), None, "{no:?}");
        }
    }

    #[test]
    fn a_moment_is_written_to_the_minute_with_the_languages_word_for_at() {
        let moment = "2026-12-17T14:03:59Z";
        assert_eq!(
            Language::German.format_moment(moment),
            "17.12.2026 um 14:03 UTC"
        );
        assert_eq!(
            Language::Norwegian.format_moment(moment),
            "17.12.2026 kl. 14:03 UTC"
        );
    }

    fn account(currency: &str, closed: bool) -> AccountSummary {
        AccountSummary {
            id: 1,
            name: "Konto".into(),
            currency: currency.into(),
            closed,
            balance: 0,
            number: None,
            iban: None,
            without_statements: false,
            closing_date: None,
            result: None,
            depot: None,
            securities: false,
        }
    }

    fn money(currency: &str, amount: i64) -> Money {
        Money {
            currency: currency.into(),
            amount,
        }
    }

    #[test]
    fn the_net_worth_leaves_out_a_currency_only_closed_accounts_are_in_until_they_are_shown() {
        let overview = Overview {
            groups: vec![
                Group {
                    kind: GroupKind::Bank("DNB".into()),
                    accounts: vec![account("NOK", false), account("USD", true)],
                },
                Group {
                    kind: GroupKind::NoBank,
                    accounts: vec![account("EUR", true), account("EUR", false)],
                },
            ],
            net_worth: vec![money("EUR", 20_00), money("NOK", 5_00), money("USD", 0)],
            reporting_currency: ReportingCurrency::Nok,
            converted: Default::default(),
        };

        assert_eq!(
            overview.net_worth_shown(false),
            vec![&money("EUR", 20_00), &money("NOK", 5_00)]
        );
        assert_eq!(
            overview.net_worth_shown(true),
            vec![&money("EUR", 20_00), &money("NOK", 5_00), &money("USD", 0)]
        );
    }

    #[test]
    fn the_total_adds_up_the_net_worth_shown_and_names_the_currencies_missing() {
        let overview = Overview {
            groups: vec![Group {
                kind: GroupKind::NoBank,
                accounts: vec![
                    account("NOK", false),
                    account("EUR", false),
                    account("SEK", false),
                    account("USD", true),
                    account("DKK", true),
                ],
            }],
            net_worth: vec![
                money("DKK", 10_00),
                money("EUR", 20_00),
                money("NOK", 5_00),
                money("SEK", 1_00),
                money("USD", 3_00),
            ],
            reporting_currency: ReportingCurrency::Eur,
            converted: [("EUR", 20_00), ("NOK", 43), ("USD", 2_50)]
                .into_iter()
                .map(|(currency, amount)| (currency.to_string(), amount))
                .collect(),
        };

        assert_eq!(
            overview.total(false),
            Total {
                amount: money("EUR", 20_43),
                missing: vec!["SEK".into()],
            }
        );
        assert_eq!(
            overview.total(true),
            Total {
                amount: money("EUR", 22_93),
                missing: vec!["DKK".into(), "SEK".into()],
            }
        );
    }

    #[test]
    fn the_reporting_currency_is_nok_until_switched_and_written_by_its_code() {
        assert_eq!(ReportingCurrency::default(), ReportingCurrency::Nok);
        assert_eq!(
            serde_json::to_string(&ReportingCurrency::Eur).unwrap(),
            r#""EUR""#
        );
        for currency in ReportingCurrency::ALL {
            assert_eq!(
                ReportingCurrency::from_code(currency.code()),
                Some(currency)
            );
        }
        assert_eq!(ReportingCurrency::from_code("SEK"), None);
    }

    fn row(payee: Option<&str>, statement_text: Option<&str>) -> TransactionRow {
        TransactionRow {
            id: 1,
            date: "2020-04-30".into(),
            payee: payee.map(Into::into),
            payee_intermediary: false,
            amount: -100_00,
            balance: 0,
            category: Categorized::None,
            category_from_kmymoney: false,
            category_guess: None,
            transfer: None,
            transfer_to: None,
            imported: false,
            derived: false,
            status: LegStatus::Plain,
            may: May::default(),
            statement_text: statement_text.map(Into::into),
            splits: vec![],
            facts: Facts::default(),
            possibly_changing: false,
            trade: None,
        }
    }

    #[test]
    fn a_guessed_category_opens_the_details_on_either_line_and_is_named_there() {
        for guess in [Guess::Automatic, Guess::Proposed] {
            let guessed = TransactionRow {
                category: Categorized::One {
                    name: "Strom".into(),
                },
                category_guess: Some(guess),
                ..row(Some("Ishavskraft AS"), Some("Ishavskraft AS"))
            };
            for line in [Line::Narrow, Line::Wide] {
                assert_eq!(
                    guessed.details("NOK", line).guessed_category,
                    Some(("Strom", guess))
                );
                assert!(!guessed.details("NOK", line).is_empty());
            }
            let set = TransactionRow {
                category_guess: None,
                ..guessed
            };
            assert!(set.details("NOK", Line::Wide).is_empty());
        }
    }

    #[test]
    fn a_transaction_that_may_still_change_opens_the_details_on_either_line() {
        let changing = TransactionRow {
            possibly_changing: true,
            ..row(Some("Rema 1000"), Some("Rema 1000"))
        };
        for line in [Line::Narrow, Line::Wide] {
            assert!(changing.details("NOK", line).possibly_changing);
            assert!(!changing.details("NOK", line).is_empty());
        }
    }

    #[test]
    fn what_a_statement_prints_besides_opens_the_details_on_either_line() {
        let imported = TransactionRow {
            facts: Facts {
                archive_reference: Some("785113779".into()),
                ..Facts::default()
            },
            ..row(Some("Rema 1000"), Some("Rema 1000"))
        };
        for line in [Line::Narrow, Line::Wide] {
            assert_eq!(
                imported.details("NOK", line).facts,
                Some(&imported.facts),
                "{line:?}"
            );
        }
        // The history from KMyMoney has none.
        let converted = row(Some("Rema 1000"), Some("Rema 1000"));
        assert!(converted.details("NOK", Line::Wide).is_empty());
    }

    #[test]
    fn a_statement_text_that_only_repeats_the_payee_adds_nothing() {
        let same = row(Some("Arbeitgeber AS"), Some("ARBEITGEBER  AS "));
        assert!(same.details("NOK", Line::Narrow).is_empty());

        let other = row(Some("Rema 1000"), Some("REMA 1000 OSLO"));
        assert_eq!(
            other.details("NOK", Line::Narrow).statement_text,
            Some("REMA 1000 OSLO")
        );
        let no_payee = row(None, Some("Overføring"));
        assert_eq!(
            no_payee.details("NOK", Line::Narrow).statement_text,
            Some("Overføring")
        );
    }

    fn part(category: &str, amount: i64) -> SplitLine {
        SplitLine {
            category_id: 0,
            category: category.into(),
            amount,
            currency: "NOK".into(),
            note: None,
        }
    }

    #[test]
    fn only_a_split_adds_its_parts() {
        let one = TransactionRow {
            category: Categorized::One {
                name: "Haushalt › Lebensmittel".into(),
            },
            splits: vec![part("Haushalt › Lebensmittel", -100_00)],
            ..row(Some("Rema 1000"), None)
        };
        assert!(one.details("NOK", Line::Narrow).is_empty());

        let parts = vec![
            part("Haushalt › Lebensmittel", -200_00),
            part("Haushalt", -100_00),
        ];
        let split = TransactionRow {
            category: Categorized::Split { parts: 2 },
            splits: parts.clone(),
            ..row(Some("Kiwi"), None)
        };
        assert_eq!(split.details("NOK", Line::Narrow).splits, parts.as_slice());
    }

    #[test]
    fn only_a_transfer_between_currencies_adds_the_other_side() {
        let other = |amount, currency: &str| OtherSide {
            account_id: 2,
            account_name: "N26 Konto".into(),
            row_id: 9,
            amount,
            currency: currency.into(),
            automatic: false,
        };
        let same_currency = TransactionRow {
            transfer: Some(other(100_00, "NOK")),
            ..row(None, None)
        };
        assert!(same_currency.details("NOK", Line::Narrow).is_empty());

        let between = TransactionRow {
            transfer: Some(other(-500_00, "EUR")),
            ..row(None, None)
        };
        assert_eq!(
            between.details("NOK", Line::Narrow).other_side,
            Some(&other(-500_00, "EUR"))
        );
    }

    #[test]
    fn a_transfer_the_line_does_not_show_whole_adds_the_other_side() {
        // 1,000 NOK across and a 10 NOK fee: the line shows the fee's
        // category, not the other account.
        let with_fee = TransactionRow {
            amount: -1_010_00,
            category: Categorized::One {
                name: "Gebühren".into(),
            },
            splits: vec![part("Gebühren", -10_00)],
            transfer: Some(OtherSide {
                account_id: 2,
                account_name: "DNB sparekonto".into(),
                row_id: 9,
                amount: 1_000_00,
                currency: "NOK".into(),
                automatic: false,
            }),
            ..row(None, None)
        };
        assert_eq!(
            with_fee
                .details("NOK", Line::Narrow)
                .other_side
                .map(|other| other.amount),
            Some(1_000_00)
        );
    }

    #[test]
    fn the_wide_line_leaves_only_the_amounts_to_the_details() {
        let purchase = row(Some("Rema 1000"), Some("REMA 1000 OSLO"));
        assert!(purchase.details("NOK", Line::Wide).is_empty());

        let split = TransactionRow {
            category: Categorized::Split { parts: 2 },
            splits: vec![
                part("Haushalt › Lebensmittel", -200_00),
                part("Haushalt", -100_00),
            ],
            ..row(Some("Kiwi"), Some("KIWI MAJORSTUEN"))
        };
        // The line names the parts, but not what each one is.
        let details = split.details("NOK", Line::Wide);
        assert_eq!(details.statement_text, None);
        assert_eq!(details.splits.len(), 2);

        let between = TransactionRow {
            transfer: Some(OtherSide {
                account_id: 3,
                account_name: "N26 Konto".into(),
                row_id: 9,
                amount: -500_00,
                currency: "EUR".into(),
                automatic: false,
            }),
            ..row(None, Some("Overføring fra N26"))
        };
        let details = between.details("NOK", Line::Wide);
        assert_eq!(details.statement_text, None);
        assert_eq!(details.other_side.map(|other| other.amount), Some(-500_00));
    }

    #[test]
    fn an_iban_is_shown_in_groups_of_four() {
        assert_eq!(iban_in_groups("NO1212345678903"), "NO12 1234 5678 903");
        assert_eq!(
            iban_in_groups("DE11 1001 1001 2600 0000 01"),
            "DE11 1001 1001 2600 0000 01"
        );
    }
}
