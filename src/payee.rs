//! The payee of an imported transaction (US-35), derived from its statement
//! text, which stays as printed: the text is cleaned by rules for each bank
//! of what tells one branch, card or day from another, and what is left
//! names the other party.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{
    PayeeChoice, PayeeGeneric, PayeeList, PayeeMerge, PayeeName, PayeeSummary, Payees,
};
use regex::Regex;
use sqlx::SqliteConnection;

use crate::ledger::{Changing, Ledger};
use crate::recognition::Bank;
use crate::transfer::IN_TRANSFER;

/// The statement text as printed by `bank`, cleaned of card numbers, dates
/// and times, terminal and branch numbers and prefixes such as "Visa" or
/// "Kartenzahlung", and of the place where it can be told apart. Never
/// empty for a text that is not.
pub fn clean(bank: Bank, statement_text: &str) -> String {
    let lines: Vec<&str> = statement_text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let Some(&first) = lines.first() else {
        return String::new();
    };
    let cleaned = match bank {
        Bank::Dnb => dnb(&lines),
        Bank::N26 => n26(&lines),
        Bank::Dkb => dkb(&lines),
        // BHW's statements name no other party, only what was booked
        // (US-81): its first line, as it is.
        Bank::Bhw => String::new(),
        // No importer reads its statements (US-63): its first line.
        Bank::IngDiba
        | Bank::Hvb
        | Bank::Direkt1822
        | Bank::UnionInvestment
        | Bank::BankOfScotland
        | Bank::Atb
        | Bank::Storebrand
        | Bank::Postbank
        | Bank::Wuestenrot => String::new(),
        Bank::Minveo => minveo(first),
    };
    match cleaned.split_whitespace().collect::<Vec<_>>().join(" ") {
        empty if empty.is_empty() => first.to_string(),
        cleaned => cleaned,
    }
}

/// A payment service standing between the owner and the party paid (US-36).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intermediary {
    Vipps,
    PayPal,
}

impl Intermediary {
    /// The intermediary of the payee `name`, whatever its case.
    pub fn named(name: &str) -> Option<Intermediary> {
        [Intermediary::Vipps, Intermediary::PayPal]
            .into_iter()
            .find(|intermediary| key(intermediary.name()) == key(name))
    }

    /// Its name as a payee.
    pub fn name(self) -> &'static str {
        match self {
            Intermediary::Vipps => "Vipps",
            Intermediary::PayPal => "PayPal",
        }
    }
}

/// Who a statement text says was paid, or paid the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Party {
    /// The cleaned text naming the party, looked through an intermediary
    /// where the text names the party behind it.
    Named(String),
    /// An intermediary, the text naming no party behind it.
    Intermediary(Intermediary),
}

/// PayPal's party, after "Ihr Einkauf bei", to the end of the text.
static PAYPAL_PURCHASE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\bIhr Einkauf bei\s+(.+)$"));

/// The party `statement_text`, as printed by `bank`, names (US-36): its
/// cleaned text, unless that is Vipps's or PayPal's, which is looked
/// through to the party behind it where the text names one: DNB's
/// "Vipps:<shop>" is what the cleaned text keeps; PayPal's "Ihr Einkauf bei
/// <shop>" is in the reference, which cleaning drops, so it is looked for
/// in the whole text.
pub fn party(bank: Bank, statement_text: &str) -> Party {
    let cleaned = clean(bank, statement_text);
    let vipps = Intermediary::Vipps.name();
    let vipps = cleaned
        .get(..vipps.len())
        .filter(|start| start.eq_ignore_ascii_case(vipps))
        .map(|start| &cleaned[start.len()..]);
    if let Some(rest) = vipps {
        if let Some(behind) = rest.strip_prefix([':', '*']).map(str::trim) {
            return match behind {
                "" => Party::Intermediary(Intermediary::Vipps),
                behind => Party::Named(behind.to_string()),
            };
        }
        if rest.is_empty() || rest.starts_with(' ') {
            return Party::Intermediary(Intermediary::Vipps);
        }
    }
    if cleaned.to_lowercase().contains("paypal") {
        let whole = statement_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        return match PAYPAL_PURCHASE.captures(&whole) {
            Some(behind) => Party::Named(behind[1].trim().to_string()),
            None => Party::Intermediary(Intermediary::PayPal),
        };
    }
    Party::Named(cleaned)
}

/// The key two cleaned texts, or payees' names, are the same by: whatever
/// their case and the spaces between their words.
pub use my_money_types::payee_key as key;

/// The keys of the names of the generic payees (US-83), their own and
/// those they had or that were merged into them: KMyMoney's pairs naming
/// one teach nothing.
async fn generic_names(tx: &mut SqliteConnection) -> sqlx::Result<HashSet<String>> {
    let mut names: HashSet<String> =
        sqlx::query_scalar::<_, String>("SELECT name FROM payee WHERE generic = 1")
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|name| key(name))
            .collect();
    names.extend(
        sqlx::query_scalar::<_, String>(
            "SELECT former.key FROM payee_former_name AS former \
             JOIN payee ON payee.id = former.payee_id WHERE payee.generic = 1",
        )
        .fetch_all(&mut *tx)
        .await?,
    );
    Ok(names)
}

/// The payee each name leads to, by its key: its own name, and a name it
/// had or one merged into it (US-37).
pub(crate) async fn by_key(tx: &mut SqliteConnection) -> sqlx::Result<HashMap<String, i64>> {
    leading(tx, "1").await
}

/// The payee the name `name` leads to among `payees`, as [`by_key`] gives
/// them, else one made of that name, which `payees` then leads to.
pub(crate) async fn find_or_make(
    tx: &mut SqliteConnection,
    payees: &mut HashMap<String, i64>,
    name: &str,
) -> sqlx::Result<i64> {
    if let Some(&id) = payees.get(&key(name)) {
        return Ok(id);
    }
    let id = sqlx::query("INSERT INTO payee (name) VALUES (?)")
        .bind(name)
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
    payees.insert(key(name), id);
    Ok(id)
}

/// As [`by_key`], for deriving a payee: a generic payee (US-83) is led to
/// by its own name alone, not by the names it had or that were merged into
/// it.
async fn deriving_by_key(tx: &mut SqliteConnection) -> sqlx::Result<HashMap<String, i64>> {
    leading(tx, "payee.generic = 0").await
}

/// The payee each name leads to, its former names only where the condition
/// `formers` holds of the payee.
async fn leading(tx: &mut SqliteConnection, formers: &str) -> sqlx::Result<HashMap<String, i64>> {
    let mut payees: HashMap<String, i64> = HashMap::new();
    for (id, name) in sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM payee ORDER BY id")
        .fetch_all(&mut *tx)
        .await?
    {
        payees.entry(key(&name)).or_insert(id);
    }
    for (former, id) in sqlx::query_as::<_, (String, i64)>(&format!(
        "SELECT former.key, former.payee_id FROM payee_former_name AS former \
         JOIN payee ON payee.id = former.payee_id WHERE {formers}",
    ))
    .fetch_all(&mut *tx)
    .await?
    {
        payees.insert(former, id);
    }
    Ok(payees)
}

/// An imported transaction whose payee is derived, or none yet.
#[derive(sqlx::FromRow)]
struct Deriving {
    txn_id: i64,
    bank: String,
    statement_text: Option<String>,
    payee_id: Option<i64>,
}

/// Gives every imported transaction whose payee the owner has not set the
/// payee its statement text leads to, looked through an intermediary where
/// the text names the party behind it, else the intermediary, marked as one
/// (US-36), and takes the payees no transaction has any more out of the
/// ledger. A transaction with legs on two of the owner's accounts, a
/// transfer, gets none.
pub(crate) async fn derive(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    let mut payees = deriving_by_key(tx).await?;
    let generic = generic_names(tx).await?;
    // What KMyMoney's pairs teach: by the key of their cleaned text, the
    // payee of the latest.
    let mut taught: HashMap<String, String> = HashMap::new();
    for (bank, statement_text, payee) in sqlx::query_as::<_, (String, String, String)>(
        "SELECT bank, statement_text, payee FROM kmymoney_pair \
         WHERE bank IS NOT NULL AND payee IS NOT NULL ORDER BY date, id",
    )
    .fetch_all(&mut *tx)
    .await?
    {
        // A text naming no party behind an intermediary teaches nothing:
        // whom KMyMoney had as its payee is not in the text. Nor does the
        // intermediary as KMyMoney's payee: the party behind it is.
        // Nor does a generic payee (US-83): it lumps many parties together.
        if Intermediary::named(&payee).is_some() || generic.contains(&key(&payee)) {
            continue;
        }
        if let Some(Party::Named(named)) =
            Bank::named(&bank).map(|bank| party(bank, &statement_text))
        {
            taught.insert(key(&named), payee);
        }
    }
    let deriving: Vec<Deriving> = sqlx::query_as(&format!(
        "SELECT leg.txn_id, document.bank, leg.statement_text, txn.payee_id \
         FROM leg JOIN txn ON txn.id = leg.txn_id JOIN document ON document.id = leg.document_id \
         WHERE (txn.payee_derived = 1 OR txn.payee_id IS NULL) \
           AND leg.status NOT IN {IN_TRANSFER} \
         ORDER BY txn.date, leg.id",
    ))
    .fetch_all(&mut *tx)
    .await?;
    for transaction in deriving {
        let Some(bank) = Bank::named(&transaction.bank) else {
            continue;
        };
        let (name, intermediary) = match party(
            bank,
            transaction.statement_text.as_deref().unwrap_or_default(),
        ) {
            Party::Named(named) if named.is_empty() => continue,
            Party::Named(named) => (taught.get(&key(&named)).cloned().unwrap_or(named), false),
            Party::Intermediary(intermediary) => (intermediary.name().to_string(), true),
        };
        let payee = find_or_make(tx, &mut payees, &name).await?;
        if intermediary {
            sqlx::query("UPDATE payee SET intermediary = 1 WHERE id = ?")
                .bind(payee)
                .execute(&mut *tx)
                .await?;
        }
        if transaction.payee_id != Some(payee) {
            sqlx::query("UPDATE txn SET payee_id = ?, payee_derived = 1 WHERE id = ?")
                .bind(payee)
                .bind(transaction.txn_id)
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query(&format!(
        "UPDATE txn SET payee_id = NULL, payee_derived = 0 \
         WHERE payee_derived = 1 \
           AND EXISTS (SELECT 1 FROM leg WHERE leg.txn_id = txn.id \
                       AND leg.status IN {IN_TRANSFER})",
    ))
    .execute(&mut *tx)
    .await?;
    // Such as a payee made of a cleaned text before KMyMoney's pairs taught
    // another for it: the ledger keeps no payee of no transaction, unless
    // the owner renamed it or merged another into it (US-37), or set its
    // transactions to be transfers (US-47): its own become transfers and
    // have no payee; or marked it as generic (US-83), which would otherwise
    // be taught again.
    sqlx::query(
        "DELETE FROM payee \
         WHERE generic = 0 \
           AND NOT EXISTS (SELECT 1 FROM txn WHERE txn.payee_id = payee.id) \
           AND NOT EXISTS (SELECT 1 FROM payee_former_name AS former \
                           WHERE former.payee_id = payee.id) \
           AND NOT EXISTS (SELECT 1 FROM payee_transfer WHERE payee_id = payee.id)",
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The payees, for choosing one by hand (US-36).
pub async fn list(State(ledger): State<Ledger>) -> Response {
    match sqlx::query_scalar::<_, String>("SELECT name FROM payee")
        .fetch_all(ledger.pool())
        .await
    {
        Ok(mut names) => {
            names.sort_by_key(|name| name.to_lowercase());
            Json(Payees { names }).into_response()
        }
        Err(error) => {
            tracing::error!("Listing the payees failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Sets the payee of the transaction of the row `row_id` by hand (US-36).
pub async fn choose(
    State(ledger): State<Ledger>,
    Path(row_id): Path<i64>,
    Json(choice): Json<PayeeChoice>,
) -> Response {
    match ledger
        .change(async |ledger| set(ledger, row_id, &choice.name).await)
        .await
    {
        Ok(Ok(name)) => Json(PayeeChoice { name }).into_response(),
        Ok(Err(NotSet::NoSuchRow)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(NotSet::NoName | NotSet::Transfer)) => {
            StatusCode::UNPROCESSABLE_ENTITY.into_response()
        }
        Err(error) => {
            tracing::error!("Setting the payee of the row {row_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Why a payee was not set by hand.
#[derive(Debug, PartialEq)]
pub enum NotSet {
    NoSuchRow,
    NoName,
    /// A transfer between the owner's accounts has no payee.
    Transfer,
}

/// Gives the transaction of the row `row_id` the payee `name`, trimmed: the
/// one there is whatever its case, else a new one. An interpretation, the
/// owner's: derived no more, and teaching nothing for other transactions of
/// the same text. The payee's name as set.
pub async fn set(
    ledger: &Changing<'_>,
    row_id: i64,
    name: &str,
) -> anyhow::Result<Result<String, NotSet>> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut tx = ledger.pool().begin().await?;
    let Some(txn_id) = sqlx::query_scalar::<_, i64>("SELECT txn_id FROM leg WHERE id = ?")
        .bind(row_id)
        .fetch_optional(&mut *tx)
        .await?
    else {
        return Ok(Err(NotSet::NoSuchRow));
    };
    if name.is_empty() {
        return Ok(Err(NotSet::NoName));
    }
    if !crate::transfer::may_of(&mut tx, row_id)
        .await?
        .is_some_and(|may| may.payee)
    {
        return Ok(Err(NotSet::Transfer));
    }
    let existing = sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM payee ORDER BY id")
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .find(|(_, other)| key(other) == key(&name));
    let (payee, name) = match existing {
        Some(existing) => existing,
        None => {
            let id = sqlx::query("INSERT INTO payee (name) VALUES (?)")
                .bind(&name)
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
            (id, name)
        }
    };
    sqlx::query("UPDATE txn SET payee_id = ?, payee_derived = 0 WHERE id = ?")
        .bind(payee)
        .bind(txn_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ok(name))
}

/// The payees with their number of transactions, for the payee screen
/// (US-37).
pub async fn with_transactions(State(ledger): State<Ledger>) -> Response {
    match sqlx::query_as::<_, (i64, String, i64, bool, bool)>(
        "SELECT payee.id, payee.name, \
                (SELECT count(*) FROM txn WHERE txn.payee_id = payee.id), payee.intermediary, \
                payee.generic \
         FROM payee",
    )
    .fetch_all(ledger.pool())
    .await
    {
        Ok(rows) => {
            let mut payees: Vec<PayeeSummary> = rows
                .into_iter()
                .map(
                    |(id, name, transactions, intermediary, generic)| PayeeSummary {
                        id,
                        name,
                        transactions: transactions as u64,
                        intermediary,
                        generic,
                    },
                )
                .collect();
            payees.sort_by_key(|payee| payee.name.to_lowercase());
            Json(PayeeList { payees }).into_response()
        }
        Err(error) => {
            tracing::error!("Listing the payees with their transactions failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Renames the payee `payee_id` (US-37).
pub async fn rename(
    State(ledger): State<Ledger>,
    Path(payee_id): Path<i64>,
    Json(renamed): Json<PayeeName>,
) -> Response {
    match ledger
        .change(async |ledger| rename_payee(ledger, payee_id, &renamed.name).await)
        .await
    {
        Ok(Ok(name)) => Json(PayeeName { name }).into_response(),
        Ok(Err(NotChanged::NoSuchPayee)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(NotChanged::Taken)) => StatusCode::CONFLICT.into_response(),
        Ok(Err(_)) => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Err(error) => {
            tracing::error!("Renaming the payee {payee_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Merges the payee `payee_id` into another (US-37).
pub async fn merge(
    State(ledger): State<Ledger>,
    Path(payee_id): Path<i64>,
    Json(merge): Json<PayeeMerge>,
) -> Response {
    match ledger
        .change(async |ledger| merge_payee(ledger, payee_id, merge.into).await)
        .await
    {
        Ok(Ok(())) => StatusCode::OK.into_response(),
        Ok(Err(NotChanged::NoSuchPayee)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(_)) => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Err(error) => {
            tracing::error!(
                "Merging the payee {payee_id} into {} failed: {error:#}",
                merge.into
            );
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Why a payee was not renamed or merged (US-37).
#[derive(Debug, PartialEq)]
pub enum NotChanged {
    NoSuchPayee,
    NoName,
    /// Another payee has the name, whatever its case, or had it before:
    /// merge it instead.
    Taken,
    /// A payee merged into itself.
    Same,
    /// Vipps or PayPal naming no party behind it (US-36) is never merged:
    /// its transactions are another party's each.
    Intermediary,
    /// A generic payee (US-83) is never merged, nor another into it: the
    /// names it had lead nothing to it.
    Generic,
}

/// Gives the payee `payee_id` the name `name`, trimmed, and keeps its name
/// before as a former one, so a transaction whose text leads to that name
/// gets this payee (US-35). The name as set.
async fn rename_payee(
    ledger: &Changing<'_>,
    payee_id: i64,
    name: &str,
) -> anyhow::Result<Result<String, NotChanged>> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut tx = ledger.pool().begin().await?;
    let Some(before) = sqlx::query_scalar::<_, String>("SELECT name FROM payee WHERE id = ?")
        .bind(payee_id)
        .fetch_optional(&mut *tx)
        .await?
    else {
        return Ok(Err(NotChanged::NoSuchPayee));
    };
    if name.is_empty() {
        return Ok(Err(NotChanged::NoName));
    }
    // Another payee's name, or one that leads to another payee, whose
    // statement texts it would take.
    let taken = sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM payee")
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .any(|(id, other)| id != payee_id && key(&other) == key(&name))
        || sqlx::query_scalar::<_, i64>(
            "SELECT payee_id FROM payee_former_name WHERE key = ? AND payee_id <> ?",
        )
        .bind(key(&name))
        .bind(payee_id)
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
    if taken {
        return Ok(Err(NotChanged::Taken));
    }
    // A former name of its own is its name again.
    sqlx::query("DELETE FROM payee_former_name WHERE key = ?")
        .bind(key(&name))
        .execute(&mut *tx)
        .await?;
    if key(&before) != key(&name) {
        sqlx::query("INSERT OR REPLACE INTO payee_former_name (key, payee_id) VALUES (?, ?)")
            .bind(key(&before))
            .bind(payee_id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE payee SET name = ? WHERE id = ?")
        .bind(&name)
        .bind(payee_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ok(name))
}

/// Merges the payee `payee_id` into the payee `into`: its transactions, the
/// history's included, and the names that led to it, its own and its
/// former ones, go to `into`, which remains; it is gone.
async fn merge_payee(
    ledger: &Changing<'_>,
    payee_id: i64,
    into: i64,
) -> anyhow::Result<Result<(), NotChanged>> {
    let mut tx = ledger.pool().begin().await?;
    let payee = async |tx: &mut SqliteConnection, id: i64| {
        sqlx::query_as::<_, (String, bool, bool)>(
            "SELECT name, intermediary, generic FROM payee WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(tx)
        .await
    };
    let (
        Some((merged, merged_intermediary, merged_generic)),
        Some((_, into_intermediary, into_generic)),
    ) = (payee(&mut tx, payee_id).await?, payee(&mut tx, into).await?)
    else {
        return Ok(Err(NotChanged::NoSuchPayee));
    };
    if payee_id == into {
        return Ok(Err(NotChanged::Same));
    }
    if merged_intermediary || into_intermediary {
        return Ok(Err(NotChanged::Intermediary));
    }
    if merged_generic || into_generic {
        return Ok(Err(NotChanged::Generic));
    }
    for statement in [
        "UPDATE txn SET payee_id = ?1 WHERE payee_id = ?2",
        "UPDATE payee_former_name SET payee_id = ?1 WHERE payee_id = ?2",
    ] {
        sqlx::query(statement)
            .bind(into)
            .bind(payee_id)
            .execute(&mut *tx)
            .await?;
    }
    // What the owner set for its transactions as transfers (US-47): that
    // set for the remaining payee stays.
    sqlx::query(
        "INSERT OR IGNORE INTO payee_transfer (payee_id, out, account_id) \
         SELECT ?1, out, account_id FROM payee_transfer WHERE payee_id = ?2",
    )
    .bind(into)
    .bind(payee_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT OR REPLACE INTO payee_former_name (key, payee_id) VALUES (?, ?)")
        .bind(key(&merged))
        .bind(into)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM payee WHERE id = ?")
        .bind(payee_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ok(()))
}

/// Marks the payee `payee_id` as generic, or takes the mark back (US-83).
pub async fn mark_generic(
    State(ledger): State<Ledger>,
    Path(payee_id): Path<i64>,
    Json(marked): Json<PayeeGeneric>,
) -> Response {
    match ledger
        .change(async |ledger| set_generic(ledger, payee_id, marked.generic).await)
        .await
    {
        Ok(Ok(())) => Json(marked).into_response(),
        Ok(Err(NotChanged::NoSuchPayee)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(_)) => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Err(error) => {
            tracing::error!("Marking the payee {payee_id} as generic failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Marks the payee `payee_id` as generic, or takes the mark back. An
/// intermediary (US-36) is never marked, as it teaches nothing anyway. Its imported transactions get
/// the payee their text leads to when the categorization is brought in
/// step, at the end of the change.
async fn set_generic(
    ledger: &Changing<'_>,
    payee_id: i64,
    generic: bool,
) -> anyhow::Result<Result<(), NotChanged>> {
    let mut tx = ledger.pool().begin().await?;
    let Some(intermediary) =
        sqlx::query_scalar::<_, bool>("SELECT intermediary FROM payee WHERE id = ?")
            .bind(payee_id)
            .fetch_optional(&mut *tx)
            .await?
    else {
        return Ok(Err(NotChanged::NoSuchPayee));
    };
    if intermediary {
        return Ok(Err(NotChanged::Intermediary));
    }
    sqlx::query("UPDATE payee SET generic = ? WHERE id = ?")
        .bind(generic)
        .bind(payee_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ok(()))
}

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

/// A DNB line saying nothing of the other party: a reference, an exchange
/// rate, a card terminal's time and authorization, an amount, a number
/// alone, or how the payment was made.
static DNB_NOISE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)^(ref:.*|valutakurs:.*|kl\. \d.*|.*\d,\d\d|\d+|avtalegiro|fast oppdrag|tpp: .*)$")
});
/// An amount in another currency before a card payment's shop: "Eur 20,22 ".
static DNB_AMOUNT_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[A-Z][a-z]{2} [\d.]+,\d\d "));
/// A dividend's ISIN before the company: "Utb No0000000000 ".
static DNB_ISIN_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)^utb [a-z]{2}[0-9a-z]{10} "));
/// A year or a long number at the end: " - 2025", " 04097998979".
static DNB_NUMBER_AFTER: LazyLock<Regex> = LazyLock::new(|| pattern(r"( - \d{4}| \d{5,})$"));
/// A company's name up to its legal form, with what follows: a branch's
/// place and street, or what was paid for.
static DNB_COMPANY: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^(.*?\s(?:as|asa))\s.*$"));
/// The number after the kind of transaction: "Giro nr. 326".
static DNB_NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\s*nr\.\s*\d+$"));

/// DNB prints the kind of transaction on the first line, the other party
/// on the first of the lines below that says something of it.
fn dnb(lines: &[&str]) -> String {
    let named = lines[1..].iter().find(|line| !DNB_NOISE.is_match(line));
    let Some(named) = named else {
        return DNB_NUMBER.replace(lines[0], "").into_owned();
    };
    let named = DNB_AMOUNT_BEFORE.replace(named, "");
    let named = DNB_ISIN_BEFORE.replace(&named, "");
    let named = DNB_NUMBER_AFTER.replace(&named, "");
    DNB_COMPANY.replace(&named, "$1").into_owned()
}

/// N26 prints the other party first, over the lines down to the kind of
/// transaction, as its importer picks it out.
fn n26(lines: &[&str]) -> String {
    crate::import::n26_other_party(lines)
        .trim_matches('"')
        .to_string()
}

/// A field of DKB's older statements: "SVWZ+…".
static DKB_FIELD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Z]{4}\+"));
/// When a transfer was made, and a card used: " DATUM 30.07.2023, …",
/// " 2023-08-19T16:42".
static DKB_WHEN: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(\s+DATUM\s.*|\s*\d{4}-\d\d-\d\dT\d\d:\d\d.*)$"));

/// DKB prints the kind of transaction on the first line, the other party on
/// the second; a card payment's with the place after a slash:
/// "EDEKA BEISPIEL/MUENCHEN//DE".
fn dkb(lines: &[&str]) -> String {
    let Some(named) = lines.get(1).filter(|line| !DKB_FIELD.is_match(line)) else {
        return lines[0].to_string();
    };
    let named = DKB_WHEN.replace(named, "");
    let named = if lines[0].starts_with("Kartenzahlung") {
        named.split('/').next().unwrap_or_default()
    } else {
        &named
    };
    named.to_string()
}

/// Minveo's statements name the other party on the first line, or for a
/// trade or a distribution the security, its WKN after it (US-82): the
/// security, without it.
fn minveo(first: &str) -> String {
    match first.rsplit_once(' ') {
        Some((security, wkn))
            if wkn.len() == 6
                && wkn
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && wkn.bytes().any(|b| b.is_ascii_digit()) =>
        {
            security.to_string()
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::sample;

    #[test]
    fn minveo_names_the_other_party_or_the_security_traded_without_its_wkn() {
        let cleaned = cleaned(Bank::Minveo, "minveo");
        assert_eq!(
            cleaned,
            [
                "BNP Paribas S.A. Niederlass",
                "BNP Paribas S.A. Niederlass",
                "Max Mustermann",
                "BEISPIEL MSCI WORLD ETF",
                "BEISPIEL GOLD ZERTIFIKAT",
                "BEISPIEL ASIA ETF",
                "Steueroptimierung WP-Geschäft",
                "BEISPIEL ASIA ETF",
                "Minveo AG",
                "Max Mustermann",
                "DAB BNP PARIBAS",
                "MAX MUSTERMANN",
            ]
        );
    }

    /// Each transaction of the sample `name`, cleaned.
    fn cleaned(bank: Bank, name: &str) -> Vec<String> {
        let reading = crate::import::read(&sample(name)).expect("an importer for it");
        let read = reading.result.expect("read in full");
        read.transactions
            .iter()
            .map(|t| clean(bank, &t.statement_text))
            .collect()
    }

    #[test]
    fn dnb_drops_the_kind_and_keeps_the_line_naming_the_other_party() {
        assert_eq!(
            cleaned(Bank::Dnb, "dnb-current"),
            [
                "Vipps:troms Billett",
                "Årspris Kort Med Visa",
                "Backstube Storgata Tromso",
                "Blaa Rock Cafe AS",
                "Telenor Norge AS",
                "Ola Hansen",
                "Honorar Fond - Plattformhonorar",
                "Overføring Mellom Egne Konti",
                "Telenor Norge AS",
                "Ticketingpayments",
                "Eksempel Arbeid AS",
                "Eksempel a",
                "Kari Hansen",
                "Kari Nordmann",
                "Lån 1234.09.08731",
                "Jula Tromsø AS",
                "Gebyr For Transaksjon",
                "Ishavskraft AS",
            ]
        );
    }

    #[test]
    fn dnb_names_a_transaction_with_nothing_but_its_kind_by_the_kind() {
        assert_eq!(
            cleaned(Bank::Dnb, "dnb-savings"),
            [
                "Mobil Overføring",
                "Lån",
                "Eksempel Eiendomsmegling AS",
                "Renter"
            ]
        );
        assert_eq!(
            cleaned(Bank::Dnb, "dnb-sparekonto"),
            [
                "Overføring Mellom Egne Konti",
                "DNB Bank Asa",
                "Kari Nordmann",
                "Renter"
            ]
        );
        assert_eq!(
            cleaned(Bank::Dnb, "dnb-fastrente"),
            ["Kari Nordmann", "Renter"]
        );
        assert_eq!(clean(Bank::Dnb, "Giro nr. 326"), "Giro");
    }

    #[test]
    fn n26_keeps_the_other_party_over_its_lines() {
        assert_eq!(
            cleaned(Bank::N26, "n26"),
            [
                "Sektion Musterstadt des Deutschen Alpenvereins (DAV) e. V.",
                "REWE Markt GmbH",
                "REMA 1000 TROMSO",
                "Max Mustermann",
                "Erika Musterfrau",
                "PayPal Europe S.a.r.l. et Cie S.C.A",
                "TransferWise Europe SA",
                "Bausparkasse Beispiel AG",
            ]
        );
    }

    #[test]
    fn dkb_drops_the_kind_the_time_the_card_and_a_card_payments_place() {
        assert_eq!(
            cleaned(Bank::Dkb, "dkb-new"),
            [
                "Max Mustermann Umbuchung",
                "Erika Musterfrau Unterkunft Lofoten",
                "ROVERETO SUD",
                "BEISPIEL.COM",
                "BEISPIEL.SHOP...PRAHA",
            ]
        );
        assert_eq!(
            cleaned(Bank::Dkb, "dkb-old"),
            [
                "Esso Station Muenchen8",
                "Max Mustermann",
                "EBOK.NO AS",
                "DEUTSCHE KREDITBANK AG",
                "P-HOTELS BEISPIEL AS",
                "Visa-Card Geldanlage",
                "Beispiel Mobilfunk GmbH",
            ]
        );
        assert_eq!(
            cleaned(Bank::Dkb, "dkb-turn"),
            ["Max Mustermann Umschichtung", "EDEKA BEISPIEL"]
        );
        // Without the other party, the kind alone.
        assert_eq!(clean(Bank::Dkb, "Abschluss\nSVWZ+Zinsen"), "Abschluss");
    }

    #[test]
    fn the_party_behind_vipps_or_paypal_is_looked_through_to_where_the_text_names_it() {
        assert_eq!(
            party(Bank::Dnb, "Visa\nVipps:troms Billett"),
            Party::Named("troms Billett".into())
        );
        assert_eq!(
            party(
                Bank::N26,
                "PayPal Europe S.a.r.l. et Cie S.C.A\nLastschriften\n\
                 IBAN: LU00999000123456789X • BIC: PPLXLUL2\n\
                 1000000000001/PP.1234.PP/. Beispiel Laden, Ihr Einkauf bei\nBeispiel Laden"
            ),
            Party::Named("Beispiel Laden".into())
        );
        assert_eq!(
            party(
                Bank::Dkb,
                "Basislastschrift\nPayPal Europe S.a.r.l. et Cie S.C.A\n\
                 1040000000002 PP.5678.PP . Ihr Einkauf bei Beispiel Shop"
            ),
            Party::Named("Beispiel Shop".into())
        );
        // A person paid through Vipps is named on a line of its own.
        assert_eq!(
            party(Bank::Dnb, "Overføring\nOla Hansen\nTpp: Vipps Mobilepay AS"),
            Party::Named("Ola Hansen".into())
        );
        // Any other payee is the cleaned text.
        assert_eq!(
            party(Bank::Dnb, "Visa\nBackstube Storgata Tromso"),
            Party::Named("Backstube Storgata Tromso".into())
        );
    }

    #[test]
    fn vipps_or_paypal_naming_no_party_is_the_intermediary() {
        assert_eq!(
            party(Bank::Dnb, "Visa\nVipps"),
            Party::Intermediary(Intermediary::Vipps)
        );
        assert_eq!(
            party(Bank::Dnb, "Overføring\nVipps Mobilepay AS"),
            Party::Intermediary(Intermediary::Vipps)
        );
        assert_eq!(
            party(Bank::Dnb, "Vipps:"),
            Party::Intermediary(Intermediary::Vipps)
        );
        assert_eq!(
            party(
                Bank::N26,
                "PayPal Europe S.a.r.l. et Cie S.C.A\nLastschriften\n\
                 IBAN: LU00999000123456789X • BIC: PPLXLUL2\n1000000000003/PP.1234.PP/. Abbuchung"
            ),
            Party::Intermediary(Intermediary::PayPal)
        );
        assert_eq!(
            party(Bank::Dkb, "Basislastschrift\nPAYPAL EUROPE"),
            Party::Intermediary(Intermediary::PayPal)
        );
        assert_eq!(Intermediary::Vipps.name(), "Vipps");
        assert_eq!(Intermediary::PayPal.name(), "PayPal");
    }

    #[test]
    fn texts_alike_but_for_case_and_spaces_have_one_key() {
        assert_eq!(key("REMA 1000  Tromso"), key("Rema 1000 TROMSO"));
        assert_ne!(key("Rema 1000"), key("Rema 1000 Tromso"));
    }
}

/// Through the app: statements uploaded, KMyMoney's pairs sent, and the
/// payees read back from the transaction list.
#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod in_the_app {
    use my_money_types::{
        PAYEE_LIST_PATH, PAYEES_PATH, PayeeChoice, PayeeGeneric, PayeeList, PayeeMerge, PayeeName,
        Payees, TransactionPage, TransactionRow, payee_generic_path, payee_merge_path,
        payee_name_path, payee_path, transactions_path,
    };

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};

    use crate::config::Password;
    use crate::history::{History, Leg, Transaction};
    use crate::kmymoney_pairs::{PATH, Pair, Pairs};
    use crate::test_app::{self, App, sample};

    /// The owner's accounts, and the savings account of the sample.
    async fn app() -> App {
        let mut accounts = test_app::accounts();
        accounts.push(test_app::account(
            "DNB Sparekonto",
            "DNB",
            Some("1234.60.33334"),
        ));
        test_app::app(&History {
            accounts,
            ..History::default()
        })
        .await
    }

    /// The rows of the account `name`, newest first.
    async fn rows(app: &App, name: &str) -> Vec<TransactionRow> {
        let id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
            .bind(name)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
        assert!(!page.more);
        page.rows
    }

    /// The payee of the row of `amount` on the account `name`.
    async fn payee(app: &App, name: &str, amount: i64) -> Option<String> {
        rows(app, name)
            .await
            .into_iter()
            .find(|row| row.amount == amount)
            .expect("a row of the amount")
            .payee
    }

    #[tokio::test]
    async fn every_imported_transaction_gets_its_cleaned_text_as_payee_and_keeps_its_text() {
        let app = app().await;

        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let rows = rows(&app, "DNB brukskonto").await;
        assert_eq!(rows.len(), 18);
        assert!(rows.iter().all(|row| row.payee.is_some()));
        let card = rows.iter().find(|row| row.amount == -209_70).unwrap();
        assert_eq!(card.payee.as_deref(), Some("Jula Tromsø AS"));
        assert_eq!(
            card.statement_text.as_deref(),
            Some("Varekjøp\nKl. 14.34 Versjon 2 Aut. 234560\nJula Tromsø AS Karlsøyvegen Tromsø")
        );
    }

    /// A pair of KMyMoney's payee `payee` with the DNB current account's
    /// transaction of `date`, `amount` and `statement_text`.
    fn pair(date: &str, amount: i64, statement_text: &str, payee: &str) -> Pair {
        Pair {
            account: "DNB brukskonto".into(),
            bank: "DNB".into(),
            date: date.into(),
            amount,
            statement_text: statement_text.into(),
            payee: Some(payee.into()),
            splits: Vec::new(),
            take_over: false,
        }
    }

    /// Sends `pairs` as the check command does, in place of those before.
    async fn send_pairs(app: &App, pairs: Vec<Pair>) {
        let auth = crate::auth::Auth::new(app.ledger.clone(), Password::new("x".into()).unwrap());
        let key = auth.make_api_key().await.unwrap().as_str().to_string();
        let request = Request::post(PATH)
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&Pairs { pairs }).unwrap()))
            .unwrap();
        let response = test_app::send(&app.router, request).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn kmymoneys_payee_of_the_same_cleaned_text_is_taken_also_by_transactions_imported_before()
     {
        let app = app().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        // Of 2024, another branch and number than in January 2025.
        send_pairs(
            &app,
            vec![pair(
                "2024-11-04",
                -899_00,
                "Giro nr. 112\nTelenor Norge AS Mobil\nAvtalegiro",
                "Telenor",
            )],
        )
        .await;

        // The payment and the refund: one payee.
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Telenor")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", 898_00).await.as_deref(),
            Some("Telenor")
        );
        // Others keep their cleaned text.
        assert_eq!(
            payee(&app, "DNB brukskonto", -472_91).await.as_deref(),
            Some("Ishavskraft AS")
        );
    }

    #[tokio::test]
    async fn a_transaction_imported_later_gets_the_payee_of_the_latest_pair_of_its_text() {
        let app = app().await;
        send_pairs(
            &app,
            vec![
                pair(
                    "2024-12-01",
                    -100_00,
                    "Overføring innland nr. 5\nKari Nordmann",
                    "Kari",
                ),
                pair(
                    "2024-03-01",
                    -100_00,
                    "Overføring innland nr. 2\nKari Nordmann",
                    "K. Nordmann",
                ),
            ],
        )
        .await;

        test_app::upload(&app, &[("sparekonto.pdf", &sample("dnb-sparekonto"))]).await;

        assert_eq!(
            payee(&app, "DNB Sparekonto", -120_000_00).await.as_deref(),
            Some("Kari")
        );
    }

    #[tokio::test]
    async fn a_transfer_between_the_owners_accounts_has_no_payee() {
        let app = app().await;
        test_app::upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("sparekonto.pdf", &sample("dnb-sparekonto")),
            ],
        )
        .await;

        // The savings account's transfer out joined with the current
        // account's transfer in (US-47).
        test_app::join(&app, 11_500_00, -120_000_00).await;

        assert_eq!(payee(&app, "DNB brukskonto", 11_500_00).await, None);
        assert_eq!(payee(&app, "DNB Sparekonto", -120_000_00).await, None);
    }

    #[tokio::test]
    async fn the_party_behind_vipps_or_paypal_is_the_payee() {
        let app = app().await;

        test_app::upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("n26.pdf", &sample("n26")),
            ],
        )
        .await;

        let vipps = row(&app, "DNB brukskonto", -43_00).await;
        assert_eq!(vipps.payee.as_deref(), Some("troms Billett"));
        assert!(!vipps.payee_intermediary);
        assert_eq!(
            payee(&app, "N26 Konto", -34_90).await.as_deref(),
            Some("Beispiel Laden")
        );
    }

    #[tokio::test]
    async fn vipps_naming_no_party_is_the_payee_marked_as_an_intermediary_whatever_kmymoney_had() {
        let app = app().await;
        // KMyMoney had a shop for such a payment: the text does not say so.
        send_pairs(
            &app,
            vec![pair("2024-12-01", -50_00, "Visa\nVipps", "Troms Billett")],
        )
        .await;

        test_app::upload(
            &app,
            &[(
                "januar.pdf",
                &test_app::changed("dnb-current", "Vipps:troms Billett", "Vipps              "),
            )],
        )
        .await;

        let vipps = row(&app, "DNB brukskonto", -43_00).await;
        assert_eq!(vipps.payee.as_deref(), Some("Vipps"));
        assert!(vipps.payee_intermediary);
        // No other payee is one.
        assert!(
            rows(&app, "DNB brukskonto")
                .await
                .iter()
                .filter(|row| row.amount != -43_00)
                .all(|row| !row.payee_intermediary)
        );
    }

    /// The row of `amount` on the account `name`.
    async fn row(app: &App, name: &str, amount: i64) -> TransactionRow {
        rows(app, name)
            .await
            .into_iter()
            .find(|row| row.amount == amount)
            .expect("a row of the amount")
    }

    /// Sets the payee of the row `id` to `name` by hand: how it was
    /// answered, and the payee's name as set if it was.
    async fn set_payee(app: &App, id: i64, name: &str) -> (StatusCode, Option<String>) {
        let response = test_app::request(
            app,
            "PUT",
            &payee_path(id),
            Some(&serde_json::to_value(PayeeChoice { name: name.into() }).unwrap()),
        )
        .await;
        let status = response.status();
        if status != StatusCode::OK {
            return (status, None);
        }
        let chosen: PayeeChoice = serde_json::from_str(&test_app::text(response).await).unwrap();
        (status, Some(chosen.name))
    }

    #[tokio::test]
    async fn a_transactions_payee_set_by_hand_to_an_existing_one_stays_and_teaches_nothing() {
        let app = app().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let payees: Payees = test_app::get_json(&app, PAYEES_PATH).await;
        assert!(payees.names.iter().any(|name| name == "Ishavskraft AS"));
        assert!(payees.names.is_sorted_by_key(|name| name.to_lowercase()));

        let payment = row(&app, "DNB brukskonto", -898_00).await;
        assert_eq!(
            set_payee(&app, payment.id, "ishavskraft as").await,
            (StatusCode::OK, Some("Ishavskraft AS".into()))
        );

        // The payee there, whatever the case it was chosen in.
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Ishavskraft AS")
        );
        // The refund, of the same text, keeps the payee the text leads to,
        // also once derived anew.
        app.ledger.change(async |_| Ok(())).await.unwrap();
        assert_eq!(
            payee(&app, "DNB brukskonto", 898_00).await.as_deref(),
            Some("Telenor Norge AS")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Ishavskraft AS")
        );
    }

    #[tokio::test]
    async fn an_intermediarys_transaction_gets_a_new_payee_set_by_hand() {
        let app = app().await;
        test_app::upload(
            &app,
            &[(
                "januar.pdf",
                &test_app::changed("dnb-current", "Vipps:troms Billett", "Vipps              "),
            )],
        )
        .await;
        let vipps = row(&app, "DNB brukskonto", -43_00).await;

        assert_eq!(
            set_payee(&app, vipps.id, "  Troms  fylkestrafikk ").await,
            (StatusCode::OK, Some("Troms fylkestrafikk".into()))
        );

        let vipps = row(&app, "DNB brukskonto", -43_00).await;
        assert_eq!(vipps.payee.as_deref(), Some("Troms fylkestrafikk"));
        assert!(!vipps.payee_intermediary);
        let payees: Payees = test_app::get_json(&app, PAYEES_PATH).await;
        assert!(
            payees
                .names
                .iter()
                .any(|name| name == "Troms fylkestrafikk")
        );
        // Vipps is the payee of no transaction any more.
        assert!(!payees.names.iter().any(|name| name == "Vipps"));
    }

    #[tokio::test]
    async fn no_payee_is_set_without_a_name_on_a_transfer_or_on_no_transaction() {
        let app = app().await;
        test_app::upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("sparekonto.pdf", &sample("dnb-sparekonto")),
            ],
        )
        .await;
        let payment = row(&app, "DNB brukskonto", -898_00).await;
        assert_eq!(
            set_payee(&app, payment.id, "  ").await,
            (StatusCode::UNPROCESSABLE_ENTITY, None)
        );
        assert_eq!(
            set_payee(&app, 999_999, "Telenor").await,
            (StatusCode::NOT_FOUND, None)
        );

        test_app::join(&app, 11_500_00, -120_000_00).await;
        let transfer = row(&app, "DNB brukskonto", 11_500_00).await;
        assert_eq!(
            set_payee(&app, transfer.id, "Kari").await,
            (StatusCode::UNPROCESSABLE_ENTITY, None)
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Telenor Norge AS")
        );
    }

    #[tokio::test]
    async fn kmymoneys_intermediary_as_payee_of_a_text_naming_the_party_teaches_nothing() {
        let app = app().await;
        // KMyMoney had the intermediary for a payment the text names the
        // shop of.
        send_pairs(
            &app,
            vec![pair(
                "2024-12-01",
                -50_00,
                "Visa\nVipps:troms Billett",
                "Vipps",
            )],
        )
        .await;

        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let vipps = row(&app, "DNB brukskonto", -43_00).await;
        assert_eq!(vipps.payee.as_deref(), Some("troms Billett"));
        assert!(!vipps.payee_intermediary);
    }

    #[tokio::test]
    async fn a_payee_the_ledger_has_already_is_reused_whatever_its_case() {
        let mut accounts = test_app::accounts();
        accounts.push(test_app::account(
            "DNB Sparekonto",
            "DNB",
            Some("1234.60.33334"),
        ));
        let app = test_app::app(&History {
            accounts,
            transactions: vec![Transaction {
                date: "2024-12-02".into(),
                payee: Some("ISHAVSKRAFT AS".into()),
                legs: vec![Leg {
                    account: 0,
                    amount: -401_00,
                    statement_text: None,
                }],
                splits: Vec::new(),
                trades: Vec::new(),
                opening: false,
            }],
            ..History::default()
        })
        .await;

        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert_eq!(
            payee(&app, "DNB brukskonto", -472_91).await.as_deref(),
            Some("ISHAVSKRAFT AS")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", -401_00).await.as_deref(),
            Some("ISHAVSKRAFT AS")
        );
    }

    /// The history's payments to KMyMoney's generic payee "Supermarked" and
    /// to "Telenor", on the DNB current account, besides the accounts of
    /// [`app`].
    async fn app_with_history() -> App {
        let mut accounts = test_app::accounts();
        accounts.push(test_app::account(
            "DNB Sparekonto",
            "DNB",
            Some("1234.60.33334"),
        ));
        test_app::app(&History {
            accounts,
            transactions: vec![
                Transaction {
                    date: "2024-12-02".into(),
                    payee: Some("Supermarked".into()),
                    legs: vec![Leg {
                        account: 0,
                        amount: -333_00,
                        statement_text: None,
                    }],
                    splits: Vec::new(),
                    trades: Vec::new(),
                    opening: false,
                },
                Transaction {
                    date: "2024-12-03".into(),
                    payee: Some("Telenor".into()),
                    legs: vec![Leg {
                        account: 0,
                        amount: -444_00,
                        statement_text: None,
                    }],
                    splits: Vec::new(),
                    trades: Vec::new(),
                    opening: false,
                },
            ],
            ..History::default()
        })
        .await
    }

    /// The payees as the payee screen lists them: name and number of
    /// transactions.
    async fn listed(app: &App) -> Vec<(String, u64)> {
        let list: PayeeList = test_app::get_json(app, PAYEE_LIST_PATH).await;
        list.payees
            .into_iter()
            .map(|payee| (payee.name, payee.transactions))
            .collect()
    }

    /// The id of the payee `name`, as the payee screen lists it.
    async fn payee_id(app: &App, name: &str) -> i64 {
        let list: PayeeList = test_app::get_json(app, PAYEE_LIST_PATH).await;
        list.payees
            .into_iter()
            .find(|payee| payee.name == name)
            .expect("the payee listed")
            .id
    }

    /// Renames the payee `id` to `name`: how it was answered, and the name
    /// as set if it was.
    async fn rename(app: &App, id: i64, name: &str) -> (StatusCode, Option<String>) {
        let response = test_app::request(
            app,
            "PUT",
            &payee_name_path(id),
            Some(&serde_json::to_value(PayeeName { name: name.into() }).unwrap()),
        )
        .await;
        let status = response.status();
        if status != StatusCode::OK {
            return (status, None);
        }
        let named: PayeeName = serde_json::from_str(&test_app::text(response).await).unwrap();
        (status, Some(named.name))
    }

    /// Merges the payee `id` into the payee `into`: how it was answered.
    async fn merge(app: &App, id: i64, into: i64) -> StatusCode {
        test_app::request(
            app,
            "POST",
            &payee_merge_path(id),
            Some(&serde_json::to_value(PayeeMerge { into }).unwrap()),
        )
        .await
        .status()
    }

    #[tokio::test]
    async fn the_payees_are_listed_alphabetically_with_their_number_of_transactions() {
        let app = app_with_history().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let listed = listed(&app).await;

        assert!(listed.contains(&("Telenor Norge AS".into(), 2)));
        assert!(listed.contains(&("Telenor".into(), 1)));
        assert!(listed.contains(&("Supermarked".into(), 1)));
        assert!(listed.contains(&("Ishavskraft AS".into(), 1)));
        assert!(listed.is_sorted_by_key(|(name, _)| name.to_lowercase()));
    }

    #[tokio::test]
    async fn a_renamed_payee_names_its_transactions_and_those_imported_later() {
        let app = app_with_history().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let telenor = payee_id(&app, "Telenor Norge AS").await;
        assert_eq!(
            rename(&app, telenor, "  Telenor  Mobil ").await,
            (StatusCode::OK, Some("Telenor Mobil".into()))
        );
        let supermarked = payee_id(&app, "Supermarked").await;
        assert_eq!(
            rename(&app, supermarked, "Rema 1000").await,
            (StatusCode::OK, Some("Rema 1000".into()))
        );

        // The history's transaction too.
        assert_eq!(
            payee(&app, "DNB brukskonto", -333_00).await.as_deref(),
            Some("Rema 1000")
        );
        // Derived anew, as for a statement imported later, the text leads
        // to the renamed payee.
        app.ledger.change(async |_| Ok(())).await.unwrap();
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Telenor Mobil")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", 898_00).await.as_deref(),
            Some("Telenor Mobil")
        );
        let listed = listed(&app).await;
        assert!(listed.contains(&("Telenor Mobil".into(), 2)));
        assert!(!listed.iter().any(|(name, _)| name == "Telenor Norge AS"));
    }

    #[tokio::test]
    async fn a_merged_payees_transactions_and_texts_go_to_the_remaining_payee() {
        let app = app_with_history().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let derived = payee_id(&app, "Telenor Norge AS").await;
        let history = payee_id(&app, "Telenor").await;
        assert_eq!(merge(&app, derived, history).await, StatusCode::OK);

        for amount in [-898_00, 898_00, -444_00] {
            assert_eq!(
                payee(&app, "DNB brukskonto", amount).await.as_deref(),
                Some("Telenor")
            );
        }
        let payees = listed(&app).await;
        assert!(payees.contains(&("Telenor".into(), 3)));
        assert!(!payees.iter().any(|(name, _)| name == "Telenor Norge AS"));

        // Renamed after, the remaining payee keeps the texts merged into it.
        assert_eq!(
            rename(&app, history, "Telenor Mobil").await,
            (StatusCode::OK, Some("Telenor Mobil".into()))
        );
        app.ledger.change(async |_| Ok(())).await.unwrap();
        for amount in [-898_00, 898_00, -444_00] {
            assert_eq!(
                payee(&app, "DNB brukskonto", amount).await.as_deref(),
                Some("Telenor Mobil")
            );
        }
        assert!(listed(&app).await.contains(&("Telenor Mobil".into(), 3)));
    }

    #[tokio::test]
    async fn a_payee_renamed_back_keeps_its_transactions() {
        let app = app_with_history().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let jula = payee_id(&app, "Jula Tromsø AS").await;

        assert_eq!(rename(&app, jula, "Jula").await.0, StatusCode::OK);
        assert_eq!(
            rename(&app, jula, "Jula Tromsø AS").await,
            (StatusCode::OK, Some("Jula Tromsø AS".into()))
        );
        // Only the case changed.
        assert_eq!(
            rename(&app, jula, "JULA TROMSØ AS").await,
            (StatusCode::OK, Some("JULA TROMSØ AS".into()))
        );

        app.ledger.change(async |_| Ok(())).await.unwrap();
        assert_eq!(
            payee(&app, "DNB brukskonto", -209_70).await.as_deref(),
            Some("JULA TROMSØ AS")
        );
    }

    #[tokio::test]
    async fn no_payee_is_renamed_to_another_ones_name_or_none_nor_merged_into_itself_or_with_an_intermediary()
     {
        let app = app_with_history().await;
        test_app::upload(
            &app,
            &[(
                "januar.pdf",
                &test_app::changed("dnb-current", "Vipps:troms Billett", "Vipps              "),
            )],
        )
        .await;
        let jula = payee_id(&app, "Jula Tromsø AS").await;
        let vipps = payee_id(&app, "Vipps").await;

        assert_eq!(
            rename(&app, jula, "telenor").await,
            (StatusCode::CONFLICT, None)
        );
        assert_eq!(
            rename(&app, jula, "  ").await,
            (StatusCode::UNPROCESSABLE_ENTITY, None)
        );
        assert_eq!(
            rename(&app, 999_999, "Jula").await,
            (StatusCode::NOT_FOUND, None)
        );
        assert_eq!(
            merge(&app, jula, jula).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            merge(&app, vipps, jula).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            merge(&app, jula, vipps).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(merge(&app, jula, 999_999).await, StatusCode::NOT_FOUND);
        assert_eq!(merge(&app, 999_999, jula).await, StatusCode::NOT_FOUND);

        let listed = listed(&app).await;
        assert!(listed.contains(&("Telenor".into(), 1)));
        assert!(listed.contains(&("Jula Tromsø AS".into(), 1)));
        assert!(listed.contains(&("Vipps".into(), 1)));
    }

    #[tokio::test]
    async fn converting_again_clears_the_payees_renamed() {
        let app = app_with_history().await;
        let supermarked = payee_id(&app, "Supermarked").await;
        assert_eq!(
            rename(&app, supermarked, "Rema 1000").await.0,
            StatusCode::OK
        );

        crate::conversion::put(&app.ledger, &History::default())
            .await
            .unwrap();

        assert!(listed(&app).await.is_empty());
    }

    #[tokio::test]
    async fn no_payee_is_renamed_to_a_name_merged_into_another() {
        let app = app_with_history().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let derived = payee_id(&app, "Telenor Norge AS").await;
        let telenor = payee_id(&app, "Telenor").await;
        assert_eq!(merge(&app, derived, telenor).await, StatusCode::OK);
        let jula = payee_id(&app, "Jula Tromsø AS").await;

        assert_eq!(
            rename(&app, jula, "telenor norge as").await,
            (StatusCode::CONFLICT, None)
        );

        app.ledger.change(async |_| Ok(())).await.unwrap();
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Telenor")
        );
    }

    /// Marks the payee `id` as generic, or takes the mark back: how it was
    /// answered.
    async fn mark_generic(app: &App, id: i64, generic: bool) -> StatusCode {
        test_app::request(
            app,
            "PUT",
            &payee_generic_path(id),
            Some(&serde_json::to_value(PayeeGeneric { generic }).unwrap()),
        )
        .await
        .status()
    }

    /// Whether the payee screen lists the payee `name` as generic.
    async fn generic(app: &App, name: &str) -> bool {
        let list: PayeeList = test_app::get_json(app, PAYEE_LIST_PATH).await;
        list.payees
            .into_iter()
            .find(|payee| payee.name == name)
            .expect("the payee listed")
            .generic
    }

    /// KMyMoney's pair of the Jula purchase's text, of 2024, with the
    /// payee `payee`.
    fn jula_pair(payee: &str) -> Pair {
        pair(
            "2024-11-20",
            -150_00,
            "Varekjøp\nKl. 10.02 Versjon 2 Aut. 111111\nJula Tromsø AS Karlsøyvegen Tromsø",
            payee,
        )
    }

    #[tokio::test]
    async fn a_payee_is_marked_as_generic_and_the_mark_taken_back() {
        let app = app_with_history().await;
        let supermarked = payee_id(&app, "Supermarked").await;
        assert!(!generic(&app, "Supermarked").await);

        assert_eq!(mark_generic(&app, supermarked, true).await, StatusCode::OK);
        assert!(generic(&app, "Supermarked").await);

        assert_eq!(mark_generic(&app, supermarked, false).await, StatusCode::OK);
        assert!(!generic(&app, "Supermarked").await);

        assert_eq!(
            mark_generic(&app, 999_999, true).await,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn kmymoneys_generic_payee_teaches_nothing_and_the_history_keeps_it() {
        let app = app_with_history().await;
        send_pairs(&app, vec![jula_pair("Supermarked")]).await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        assert_eq!(
            payee(&app, "DNB brukskonto", -209_70).await.as_deref(),
            Some("Supermarked")
        );

        let supermarked = payee_id(&app, "Supermarked").await;
        assert_eq!(mark_generic(&app, supermarked, true).await, StatusCode::OK);

        assert_eq!(
            payee(&app, "DNB brukskonto", -209_70).await.as_deref(),
            Some("Jula Tromsø AS")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", -333_00).await.as_deref(),
            Some("Supermarked")
        );

        // Taken back, the pair teaches again.
        assert_eq!(mark_generic(&app, supermarked, false).await, StatusCode::OK);
        assert_eq!(
            payee(&app, "DNB brukskonto", -209_70).await.as_deref(),
            Some("Supermarked")
        );
    }

    #[tokio::test]
    async fn a_generic_payee_stays_without_transactions_so_the_pairs_keep_teaching_nothing() {
        let app = app().await;
        send_pairs(&app, vec![jula_pair("Supermarked")]).await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let supermarked = payee_id(&app, "Supermarked").await;

        assert_eq!(mark_generic(&app, supermarked, true).await, StatusCode::OK);
        // Statements imported since: derived anew.
        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(
            payee(&app, "DNB brukskonto", -209_70).await.as_deref(),
            Some("Jula Tromsø AS")
        );
        assert!(listed(&app).await.contains(&("Supermarked".into(), 0)));
        assert!(generic(&app, "Supermarked").await);
    }

    #[tokio::test]
    async fn a_generic_payee_leads_nothing_to_itself_by_its_former_names() {
        let app = app_with_history().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        // Merged into it while it was not generic, then renamed.
        let jula = payee_id(&app, "Jula Tromsø AS").await;
        let supermarked = payee_id(&app, "Supermarked").await;
        assert_eq!(merge(&app, jula, supermarked).await, StatusCode::OK);
        assert_eq!(rename(&app, supermarked, "Butikk").await.0, StatusCode::OK);
        // KMyMoney's pair names it by its name before.
        send_pairs(
            &app,
            vec![pair(
                "2024-11-04",
                -899_00,
                "Giro nr. 112\nTelenor Norge AS Mobil\nAvtalegiro",
                "Supermarked",
            )],
        )
        .await;
        assert_eq!(
            payee(&app, "DNB brukskonto", -209_70).await.as_deref(),
            Some("Butikk")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Butikk")
        );

        assert_eq!(mark_generic(&app, supermarked, true).await, StatusCode::OK);

        assert_eq!(
            payee(&app, "DNB brukskonto", -209_70).await.as_deref(),
            Some("Jula Tromsø AS")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Telenor Norge AS")
        );
        // The history's transaction keeps it, by its new name.
        assert_eq!(
            payee(&app, "DNB brukskonto", -333_00).await.as_deref(),
            Some("Butikk")
        );
    }

    #[tokio::test]
    async fn a_generic_payee_is_never_merged_nor_an_intermediary_marked() {
        let app = app_with_history().await;
        test_app::upload(
            &app,
            &[(
                "januar.pdf",
                &test_app::changed("dnb-current", "Vipps:troms Billett", "Vipps              "),
            )],
        )
        .await;
        let supermarked = payee_id(&app, "Supermarked").await;
        let telenor = payee_id(&app, "Telenor").await;
        let vipps = payee_id(&app, "Vipps").await;
        assert_eq!(mark_generic(&app, supermarked, true).await, StatusCode::OK);

        assert_eq!(
            merge(&app, supermarked, telenor).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            merge(&app, telenor, supermarked).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            mark_generic(&app, vipps, true).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        let listed = listed(&app).await;
        assert!(listed.contains(&("Supermarked".into(), 1)));
        assert!(listed.contains(&("Telenor".into(), 1)));
        assert!(!generic(&app, "Vipps").await);
    }

    #[tokio::test]
    async fn a_statement_imported_after_marking_gets_the_payees_of_its_texts() {
        let app = app_with_history().await;
        send_pairs(&app, vec![jula_pair("Supermarked")]).await;
        let supermarked = payee_id(&app, "Supermarked").await;
        assert_eq!(mark_generic(&app, supermarked, true).await, StatusCode::OK);

        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert_eq!(
            payee(&app, "DNB brukskonto", -209_70).await.as_deref(),
            Some("Jula Tromsø AS")
        );
    }
}
