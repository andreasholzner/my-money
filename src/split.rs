//! A transaction's parts (ADR-0012), each with a category, an amount and a
//! note of its own, written by this module alone: what the owner sets or
//! splits (US-41, US-42), what the app guesses (US-38, US-39), what is taken
//! over from KMyMoney (US-29) and what the history brought. One category is a
//! single part. The parts always add up to the statement's amount, which never
//! changes. Who made them is this module's to know: the owner beats KMyMoney,
//! and KMyMoney beats the app's guess. Readers ask by the conditions it
//! exports ([`NOT_GUESSED`], [`ONLY_GUESSED`] and the others) and by [`By`].

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};

use my_money_types::{CategorySet, Guess, SplitLine, SplitParts, SplitSet};

use crate::language::Language;
use crate::ledger::{Changing, Ledger};
use crate::transfer::IN_TRANSFER;

/// A part's `origin` when the app set its category automatically (US-38).
const AUTOMATIC_ORIGIN: &str = "automatic";
/// A part's `origin` when the app only proposes its category (US-39).
const PROPOSED_ORIGIN: &str = "proposed";
/// A part's `origin` when its category was taken over from KMyMoney (US-29).
/// A part without one is the owner's, or the history's.
const KMYMONEY_ORIGIN: &str = "kmymoney";

/// The SQL for a part, a row `split`, that is not the app's guess: the
/// owner's, the history's or KMyMoney's.
macro_rules! not_guessed {
    () => {
        "(split.origin IS NULL OR split.origin NOT IN ('automatic', 'proposed'))"
    };
}

/// A part, a row `split`, that is not the app's guess: the owner's, the
/// history's or KMyMoney's.
pub(crate) const NOT_GUESSED: &str = not_guessed!();
/// A part, a row `split`, that is the app's guess (US-38, US-39).
pub(crate) const GUESSED: &str = "split.origin IN ('automatic', 'proposed')";
/// A part, a row `split`, whose category the app proposes (US-39).
pub(crate) const PROPOSED: &str = "split.origin = 'proposed'";
/// A part, a row `split`, whose category the app set automatically (US-38).
pub(crate) const AUTOMATIC: &str = "split.origin = 'automatic'";
/// A transaction, a row `txn`, without parts, or with none but the app's
/// guesses.
pub(crate) const ONLY_GUESSED: &str = concat!(
    "NOT EXISTS (SELECT 1 FROM split WHERE split.txn_id = txn.id AND ",
    not_guessed!(),
    ")"
);
/// A transaction, a row `txn`, without parts, or with none but one whose
/// category the app proposes.
pub(crate) const ONLY_PROPOSED: &str = "NOT EXISTS (SELECT 1 FROM split \
     WHERE split.txn_id = txn.id AND (split.origin IS NULL OR split.origin <> 'proposed'))";

/// Who made a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// The owner, or the history.
    Owner,
    /// Taken over from KMyMoney (US-29).
    KMyMoney,
    /// The app's guess.
    App(Guess),
}

impl By {
    /// Who made a part of this `origin`.
    pub(crate) fn of(origin: Option<&str>) -> By {
        match origin {
            Some(AUTOMATIC_ORIGIN) => By::App(Guess::Automatic),
            Some(PROPOSED_ORIGIN) => By::App(Guess::Proposed),
            Some(KMYMONEY_ORIGIN) => By::KMyMoney,
            _ => By::Owner,
        }
    }
}

/// The `origin` of a part the app guessed so.
fn origin(guess: Guess) -> &'static str {
    match guess {
        Guess::Automatic => AUTOMATIC_ORIGIN,
        Guess::Proposed => PROPOSED_ORIGIN,
    }
}

/// PUT [`my_money_types::SPLIT_ROUTE`]: splits the transaction of the row
/// `row_id` into `parts`, in place of any category or split it had.
pub async fn split(
    State(ledger): State<Ledger>,
    Path(row_id): Path<i64>,
    language: Language,
    Json(parts): Json<SplitParts>,
) -> Response {
    match ledger
        .change(async |ledger| set(ledger, row_id, &parts).await)
        .await
    {
        Ok(Ok(parts)) => match crate::category::names(&ledger, language).await {
            Ok(names) => Json(SplitSet {
                parts: parts
                    .into_iter()
                    .map(|(category_id, amount, currency, note)| SplitLine {
                        category_id,
                        category: names
                            .get(&category_id)
                            .map(|(name, _)| name.clone())
                            .unwrap_or_default(),
                        amount,
                        currency,
                        note,
                    })
                    .collect(),
            })
            .into_response(),
            Err(error) => {
                tracing::error!("Naming the categories failed: {error:#}");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        },
        Err(error) => {
            tracing::error!("Splitting the row {row_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Ok(Err(not)) => not.into_response(),
    }
}

/// Why a transaction was not split, or its split not undone.
#[derive(Debug, PartialEq)]
enum NotSplit {
    NoSuchRow,
    NoSuchCategory,
    /// A transfer between the owner's accounts has no category, nor a
    /// trade of a security, nor an account's opening balance (ADR-0010).
    Transfer,
    /// Fewer than two parts, or a part of nothing.
    Parts,
    /// Undoing a split of what is not split.
    Whole,
}

impl IntoResponse for NotSplit {
    fn into_response(self) -> Response {
        match self {
            NotSplit::NoSuchRow | NotSplit::NoSuchCategory => StatusCode::NOT_FOUND,
            NotSplit::Transfer | NotSplit::Parts | NotSplit::Whole => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
        }
        .into_response()
    }
}

/// A part as stored: its category, amount, currency and note.
type Part = (i64, i64, String, Option<String>);

/// The transaction of the row `row_id`, if it may be split: its id, the
/// amount and currency of its one leg.
async fn splittable(
    tx: &mut sqlx::SqliteConnection,
    row_id: i64,
) -> anyhow::Result<Result<(i64, i64, String), NotSplit>> {
    let Some((txn_id, amount, currency)) = sqlx::query_as::<_, (i64, i64, String)>(
        "SELECT leg.txn_id, leg.amount, account.currency \
         FROM leg JOIN account ON account.id = leg.account_id WHERE leg.id = ?",
    )
    .bind(row_id)
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(Err(NotSplit::NoSuchRow));
    };
    if !crate::transfer::may_of(tx, row_id)
        .await?
        .is_some_and(|may| may.split)
    {
        return Ok(Err(NotSplit::Transfer));
    }
    Ok(Ok((txn_id, amount, currency)))
}

/// Splits the transaction of the row `row_id` into `parts`, the owner's:
/// in place of any category or split it had, guessed, taken over from
/// KMyMoney or set before. The parts as stored.
async fn set(
    ledger: &Changing<'_>,
    row_id: i64,
    parts: &SplitParts,
) -> anyhow::Result<Result<Vec<Part>, NotSplit>> {
    let mut tx = ledger.pool().begin().await?;
    let (txn_id, amount, currency) = match splittable(&mut tx, row_id).await? {
        Ok(splittable) => splittable,
        Err(not) => return Ok(Err(not)),
    };
    let Some((last, before)) = parts.parts.split_last() else {
        return Ok(Err(NotSplit::Parts));
    };
    if before.is_empty() {
        return Ok(Err(NotSplit::Parts));
    }
    for part in &parts.parts {
        let category: Option<i64> = sqlx::query_scalar("SELECT id FROM category WHERE id = ?")
            .bind(part.category_id)
            .fetch_optional(&mut *tx)
            .await?;
        if category.is_none() {
            return Ok(Err(NotSplit::NoSuchCategory));
        }
    }
    let left = before
        .iter()
        .try_fold(amount, |left, part| left.checked_sub(part.amount));
    let Some(left) = left else {
        return Ok(Err(NotSplit::Parts));
    };
    let stored: Vec<Part> = before
        .iter()
        .map(|part| (part.category_id, part.amount, &part.note))
        .chain([(last.category_id, left, &last.note)])
        .map(|(category, amount, note)| {
            let note = note
                .as_deref()
                .map(str::trim)
                .filter(|note| !note.is_empty())
                .map(String::from);
            (category, amount, currency.clone(), note)
        })
        .collect();
    if stored.iter().any(|(_, amount, _, _)| *amount == 0) {
        return Ok(Err(NotSplit::Parts));
    }
    owners(&mut tx, row_id, txn_id, &stored).await?;
    tx.commit().await?;
    Ok(Ok(stored))
}

/// DELETE [`my_money_types::SPLIT_ROUTE`]: undoes the split of the
/// transaction of the row `row_id`, its first part's category then the
/// whole transaction's, the owner's.
pub async fn undo(
    State(ledger): State<Ledger>,
    Path(row_id): Path<i64>,
    language: Language,
) -> Response {
    match ledger
        .change(async |ledger| undo_split(ledger, row_id).await)
        .await
    {
        Ok(Ok(category_id)) => match crate::category::names(&ledger, language).await {
            Ok(names) => Json(CategorySet {
                name: names
                    .get(&category_id)
                    .map(|(name, _)| name.clone())
                    .unwrap_or_default(),
            })
            .into_response(),
            Err(error) => {
                tracing::error!("Naming the categories failed: {error:#}");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        },
        Ok(Err(not)) => not.into_response(),
        Err(error) => {
            tracing::error!("Undoing the split of the row {row_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Gives the split transaction of the row `row_id` its first part's
/// category alone, for the whole amount: that category's id.
async fn undo_split(ledger: &Changing<'_>, row_id: i64) -> anyhow::Result<Result<i64, NotSplit>> {
    let mut tx = ledger.pool().begin().await?;
    let (txn_id, amount, currency) = match splittable(&mut tx, row_id).await? {
        Ok(splittable) => splittable,
        Err(not) => return Ok(Err(not)),
    };
    let parts: Vec<i64> =
        sqlx::query_scalar("SELECT category_id FROM split WHERE txn_id = ? ORDER BY id")
            .bind(txn_id)
            .fetch_all(&mut *tx)
            .await?;
    let [first, _, ..] = parts.as_slice() else {
        return Ok(Err(NotSplit::Whole));
    };
    owners(&mut tx, row_id, txn_id, &[(*first, amount, currency, None)]).await?;
    tx.commit().await?;
    Ok(Ok(*first))
}

/// The owner set the category `category` for the whole transaction of the
/// leg `leg` (US-41), in place of any category or split it had.
pub(crate) async fn owner_sets(
    tx: &mut sqlx::SqliteConnection,
    leg: i64,
    category: i64,
) -> sqlx::Result<()> {
    let (txn_id, amount, currency): (i64, i64, String) = sqlx::query_as(
        "SELECT leg.txn_id, leg.amount, account.currency \
         FROM leg JOIN account ON account.id = leg.account_id WHERE leg.id = ?",
    )
    .bind(leg)
    .fetch_one(&mut *tx)
    .await?;
    owners(tx, leg, txn_id, &[(category, amount, currency, None)]).await
}

/// The owner confirmed the category `category` proposed for the
/// transaction of the leg `leg` (US-39): it becomes the owner's, if it is
/// still the one proposed.
pub(crate) async fn owner_confirms(
    tx: &mut sqlx::SqliteConnection,
    leg: i64,
    category: i64,
) -> sqlx::Result<()> {
    crate::transfer::categorized_by_owner(tx, leg).await?;
    sqlx::query(&format!(
        "UPDATE split SET origin = NULL \
         WHERE {PROPOSED} AND category_id = ? \
           AND txn_id = (SELECT txn_id FROM leg WHERE id = ?)"
    ))
    .bind(category)
    .bind(leg)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The app's guess for the transaction `txn_id`, of one leg: the category
/// set automatically (US-38) or proposed (US-39), `None` to forget the one
/// it had. In place of any guess it had, never in place of the owner's or
/// KMyMoney's parts.
pub(crate) async fn guess(
    tx: &mut sqlx::SqliteConnection,
    txn_id: i64,
    guess: Option<(i64, Guess)>,
) -> sqlx::Result<()> {
    sqlx::query(&format!("DELETE FROM split WHERE txn_id = ? AND {GUESSED}"))
        .bind(txn_id)
        .execute(&mut *tx)
        .await?;
    let Some((category, guess)) = guess else {
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO split (txn_id, category_id, amount, currency, origin) \
         SELECT leg.txn_id, ?, leg.amount, account.currency, ? \
         FROM leg JOIN account ON account.id = leg.account_id \
         WHERE leg.txn_id = ? \
           AND NOT EXISTS (SELECT 1 FROM split WHERE split.txn_id = leg.txn_id) \
         ORDER BY leg.id LIMIT 1",
    )
    .bind(category)
    .bind(origin(guess))
    .bind(txn_id)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The owner made the parts: they stay.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ByOwner;

/// KMyMoney's `parts` (category, amount, currency) taken over for the
/// transaction `txn_id` (US-29), in place of those taken over before and of
/// the app's guess. The owner's parts stay. No parts leave any guess.
pub(crate) async fn take_over(
    tx: &mut sqlx::SqliteConnection,
    txn_id: i64,
    parts: &[(i64, i64, String)],
) -> sqlx::Result<Result<(), ByOwner>> {
    let by_owner: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM split WHERE txn_id = ? AND origin IS NULL)",
    )
    .bind(txn_id)
    .fetch_one(&mut *tx)
    .await?;
    if by_owner {
        return Ok(Err(ByOwner));
    }
    let replaced = if parts.is_empty() {
        "split.origin = 'kmymoney'"
    } else {
        "split.origin IS NOT NULL"
    };
    sqlx::query(&format!(
        "DELETE FROM split WHERE txn_id = ? AND {replaced}"
    ))
    .bind(txn_id)
    .execute(&mut *tx)
    .await?;
    for (category, amount, currency) in parts {
        sqlx::query(
            "INSERT INTO split (txn_id, category_id, amount, currency, origin) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(txn_id)
        .bind(category)
        .bind(amount)
        .bind(currency)
        .bind(KMYMONEY_ORIGIN)
        .execute(&mut *tx)
        .await?;
    }
    Ok(Ok(()))
}

/// The `parts` (category, amount, currency) of the transaction `txn_id` of
/// the history (US-13), as converted from KMyMoney: as the owner's.
pub(crate) async fn of_history(
    tx: &mut sqlx::SqliteConnection,
    txn_id: i64,
    parts: &[(i64, i64, String)],
) -> sqlx::Result<()> {
    for (category, amount, currency) in parts {
        sqlx::query(
            "INSERT INTO split (txn_id, category_id, amount, currency) VALUES (?, ?, ?, ?)",
        )
        .bind(txn_id)
        .bind(category)
        .bind(amount)
        .bind(currency)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// The part of the result `txn_id` of an account without imported
/// statements (US-80): its whole amount in the category chosen for
/// results, as the owner's, or none until one is chosen.
pub(crate) async fn of_result(
    tx: &mut sqlx::SqliteConnection,
    txn_id: i64,
    part: Option<(i64, i64, String)>,
) -> sqlx::Result<()> {
    drop_parts(tx, &[txn_id]).await?;
    if let Some((category, amount, currency)) = part {
        of_history(tx, txn_id, &[(category, amount, currency)]).await?;
    }
    Ok(())
}

/// Takes away every part of the ledger, for converting the history anew.
pub(crate) async fn clear(tx: &mut sqlx::SqliteConnection) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM split").execute(&mut *tx).await?;
    Ok(())
}

/// Takes away the parts of the transactions `txns`, whoever made them:
/// for a transaction that goes, or becomes a transfer, which has none.
pub(crate) async fn drop_parts(tx: &mut sqlx::SqliteConnection, txns: &[i64]) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM split WHERE txn_id IN (SELECT value FROM json_each(?))")
        .bind(serde_json::to_string(txns).expect("ids serialize"))
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// The category `from` merged into `into` (US-43): its parts are in
/// `into`, whoever made them.
pub(crate) async fn category_merged(
    tx: &mut sqlx::SqliteConnection,
    from: i64,
    into: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE split SET category_id = ? WHERE category_id = ?")
        .bind(into)
        .bind(from)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// The category `category` deleted (US-43): a transaction with a part in
/// it is left without a category, all of its parts gone, a split's too.
pub(crate) async fn category_deleted(
    tx: &mut sqlx::SqliteConnection,
    category: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM split WHERE txn_id IN (SELECT txn_id FROM split WHERE category_id = ?)",
    )
    .bind(category)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The owner's `parts` for the transaction `txn_id` of the leg `leg`, in
/// place of any it had: it is no transfer any more (ADR-0010), and its
/// payee's transactions are no such transfers by it (US-47).
async fn owners(
    tx: &mut sqlx::SqliteConnection,
    leg: i64,
    txn_id: i64,
    parts: &[Part],
) -> sqlx::Result<()> {
    crate::transfer::categorized_by_owner(tx, leg).await?;
    sqlx::query("DELETE FROM split WHERE txn_id = ?")
        .bind(txn_id)
        .execute(&mut *tx)
        .await?;
    for (category, amount, currency, note) in parts {
        sqlx::query(
            "INSERT INTO split (txn_id, category_id, amount, currency, origin, note) \
             VALUES (?, ?, ?, ?, NULL, ?)",
        )
        .bind(txn_id)
        .bind(category)
        .bind(amount)
        .bind(currency)
        .bind(note)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Has the last part of the transaction of the row `row_id`, its one
/// category's alone if it is not split, hold what is left of its amount:
/// for when reading a statement again corrects the amount (US-28). A last
/// part left with nothing is taken away. A transfer, of more than one leg,
/// is left as it is.
pub(crate) async fn hold_what_is_left(
    tx: &mut sqlx::SqliteConnection,
    row_id: i64,
) -> sqlx::Result<()> {
    sqlx::query(&format!(
        "UPDATE split SET amount = amount + \
           (SELECT leg.amount FROM leg WHERE leg.id = ?1) - \
           (SELECT sum(other.amount) FROM split AS other WHERE other.txn_id = split.txn_id) \
         WHERE id = (SELECT max(last.id) FROM split AS last \
                     WHERE last.txn_id = (SELECT txn_id FROM leg WHERE id = ?1)) \
           AND NOT EXISTS (SELECT 1 FROM leg \
                           WHERE leg.txn_id = (SELECT txn_id FROM leg WHERE id = ?1) \
                             AND leg.status IN {IN_TRANSFER})",
    ))
    .bind(row_id)
    .execute(&mut *tx)
    .await?;
    // A last part left with nothing is gone, the one before it then last.
    sqlx::query(
        "DELETE FROM split WHERE amount = 0 \
           AND txn_id = (SELECT txn_id FROM leg WHERE id = ?1) \
           AND (SELECT count(*) FROM split AS other WHERE other.txn_id = split.txn_id) > 1",
    )
    .bind(row_id)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::http::StatusCode;
    use my_money_types::{
        Categorized, CategorySet, Guess, PartChoice, READ_AGAIN_PATH, REVIEW_PATH, Review,
        SplitLine, SplitParts, SplitSet, TransactionPage, TransactionRow, split_path,
        transactions_path,
    };

    use crate::history::{Category, History, Leg, Split, Transaction};
    use crate::test_app::{self, App, sample};

    /// The owner's accounts with three categories, and the DNB current
    /// account's statement of January 2025 imported.
    async fn app() -> App {
        app_with(Vec::new()).await
    }

    /// The same, with `transactions` as history.
    async fn app_with(transactions: Vec<Transaction>) -> App {
        let app = test_app::app(&History {
            transactions,
            accounts: test_app::accounts(),
            categories: ["Strom", "Telefon", "Lebensmittel"]
                .into_iter()
                .map(|name| Category {
                    name_de: name.into(),
                    name_no: format!("{name} (no)"),
                    parent: None,
                })
                .collect(),
            ..History::default()
        })
        .await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        app
    }

    /// The row of `amount` on the DNB current account.
    async fn row(app: &App, amount: i64) -> TransactionRow {
        let id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = 'DNB brukskonto'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
        page.rows
            .into_iter()
            .find(|row| row.amount == amount)
            .expect("a row of the amount")
    }

    async fn category_id(app: &App, name: &str) -> i64 {
        sqlx::query_scalar("SELECT id FROM category WHERE name_de = ?")
            .bind(name)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap()
    }

    /// The parts of the transaction `txn`, as seen inside `tx`: category,
    /// amount and who made them.
    async fn parts_of(tx: &mut sqlx::SqliteConnection, txn: i64) -> Vec<(i64, i64, super::By)> {
        let parts: Vec<(i64, i64, Option<String>)> = sqlx::query_as(
            "SELECT category_id, amount, origin FROM split WHERE txn_id = ? ORDER BY id",
        )
        .bind(txn)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
        parts
            .into_iter()
            .map(|(category, amount, origin)| (category, amount, super::By::of(origin.as_deref())))
            .collect()
    }

    /// The files under `dir`, its folders' too.
    fn sources(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .flat_map(|entry| {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    sources(&path)
                } else {
                    vec![path]
                }
            })
            .collect()
    }

    #[test]
    fn no_module_but_this_one_writes_parts() {
        let writes =
            regex::Regex::new(r"(?i)(INSERT\s+INTO|UPDATE|DELETE\s+FROM)\s+split\b").unwrap();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let writers: Vec<_> = sources(&src)
            .into_iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
            .filter(|path| path != &src.join("split.rs"))
            .filter(|path| writes.is_match(&std::fs::read_to_string(path).unwrap()))
            .collect();
        assert!(writers.is_empty(), "{writers:?} write split");
    }

    #[tokio::test]
    async fn kmymoneys_parts_replace_a_guess_at_once_and_a_guess_replaces_no_others() {
        use super::By;
        let app = app().await;
        let leg = row(&app, -100_00).await.id;
        let [strom, telefon, lebensmittel] = [
            category_id(&app, "Strom").await,
            category_id(&app, "Telefon").await,
            category_id(&app, "Lebensmittel").await,
        ];
        // Without the categorization, which a change would end with: each
        // operation leaves the parts adding up to the amount by itself.
        let mut tx = app.ledger.pool().begin().await.unwrap();
        let txn: i64 = sqlx::query_scalar("SELECT txn_id FROM leg WHERE id = ?")
            .bind(leg)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        super::guess(&mut tx, txn, Some((strom, Guess::Proposed)))
            .await
            .unwrap();
        assert_eq!(
            parts_of(&mut tx, txn).await,
            [(strom, -100_00, By::App(Guess::Proposed))]
        );

        let kmymoney = [
            (telefon, -60_00, "NOK".to_string()),
            (lebensmittel, -40_00, "NOK".to_string()),
        ];
        assert_eq!(
            super::take_over(&mut tx, txn, &kmymoney).await.unwrap(),
            Ok(())
        );
        let taken_over = [
            (telefon, -60_00, By::KMyMoney),
            (lebensmittel, -40_00, By::KMyMoney),
        ];
        assert_eq!(parts_of(&mut tx, txn).await, taken_over);

        // KMyMoney's beat the app's guess.
        super::guess(&mut tx, txn, Some((strom, Guess::Automatic)))
            .await
            .unwrap();
        super::guess(&mut tx, txn, None).await.unwrap();
        assert_eq!(parts_of(&mut tx, txn).await, taken_over);

        // The owner's beat both.
        super::owner_sets(&mut tx, leg, strom).await.unwrap();
        let owners = [(strom, -100_00, By::Owner)];
        assert_eq!(
            super::take_over(&mut tx, txn, &kmymoney).await.unwrap(),
            Err(super::ByOwner)
        );
        super::guess(&mut tx, txn, Some((telefon, Guess::Automatic)))
            .await
            .unwrap();
        assert_eq!(parts_of(&mut tx, txn).await, owners);
    }

    fn part(category_id: i64, amount: i64, note: Option<&str>) -> PartChoice {
        PartChoice {
            category_id,
            amount,
            note: note.map(Into::into),
        }
    }

    /// Splits the row `id` into `parts`: how it was answered, and the parts
    /// as set if they were.
    async fn split(app: &App, id: i64, parts: Vec<PartChoice>) -> (StatusCode, Option<SplitSet>) {
        let response = test_app::request(
            app,
            "PUT",
            &split_path(id),
            Some(&serde_json::to_value(SplitParts { parts }).unwrap()),
        )
        .await;
        let status = response.status();
        if status != StatusCode::OK {
            return (status, None);
        }
        (
            status,
            Some(serde_json::from_str(&test_app::text(response).await).unwrap()),
        )
    }

    /// A part as the account's list shows it, of the category named
    /// `category`, ids counted from 1 in the order of [`app_with`]'s.
    fn line(category: &str, amount: i64, note: Option<&str>) -> SplitLine {
        SplitLine {
            category_id: match category {
                "Strom" => 1,
                "Telefon" => 2,
                _ => 3,
            },
            category: category.into(),
            amount,
            currency: "NOK".into(),
            note: note.map(Into::into),
        }
    }

    #[tokio::test]
    async fn a_split_has_parts_of_their_own_the_last_holding_what_is_left() {
        let app = app().await;
        let payment = row(&app, -472_91).await;
        let (strom, telefon) = (
            category_id(&app, "Strom").await,
            category_id(&app, "Telefon").await,
        );

        // Opposite signs, the same category twice; the last part's amount
        // is what is left whatever is sent.
        let (status, set) = split(
            &app,
            payment.id,
            vec![
                part(strom, -500_00, Some("Strom Dezember")),
                part(telefon, 20_00, Some("Gutschrift")),
                part(strom, 0, None),
            ],
        )
        .await;

        let parts = vec![
            line("Strom", -500_00, Some("Strom Dezember")),
            line("Telefon", 20_00, Some("Gutschrift")),
            line("Strom", 7_09, None),
        ];
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            set,
            Some(SplitSet {
                parts: parts.clone()
            })
        );
        let split = row(&app, -472_91).await;
        assert_eq!(
            (
                split.amount,
                split.category,
                split.splits,
                split.category_guess
            ),
            (-472_91, Categorized::Split { parts: 3 }, parts, None)
        );
    }

    #[tokio::test]
    async fn no_split_of_a_transfer_of_fewer_than_two_parts_of_a_part_of_nothing_or_of_what_is_not_there()
     {
        let app = app().await;
        let payment = row(&app, -472_91).await;
        let (strom, telefon) = (
            category_id(&app, "Strom").await,
            category_id(&app, "Telefon").await,
        );
        let refused = async |id: i64, parts: Vec<PartChoice>| split(&app, id, parts).await.0;

        assert_eq!(
            refused(payment.id, vec![part(strom, -472_91, None)]).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            refused(payment.id, vec![]).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        // Nothing left for the last part, or a part of nothing before it.
        assert_eq!(
            refused(
                payment.id,
                vec![part(strom, -472_91, None), part(telefon, 0, None)]
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            refused(
                payment.id,
                vec![part(strom, 0, None), part(telefon, 0, None)]
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            refused(
                payment.id,
                vec![part(strom, -1_00, None), part(999_999, 0, None)]
            )
            .await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            refused(
                999_999,
                vec![part(strom, -1_00, None), part(telefon, 0, None)]
            )
            .await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(row(&app, -472_91).await.category, Categorized::None);

        // The money in, joined into a transfer from the savings account.
        test_app::upload(&app, &[("sparing.pdf", &sample("dnb-savings"))]).await;
        test_app::join(&app, 11_500_00, -1_250_000_00).await;
        let transfer = row(&app, 11_500_00).await;
        assert_eq!(
            refused(
                transfer.id,
                vec![part(strom, -1_00, None), part(telefon, 0, None)]
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    /// Undoes the split of the row `id`: how it was answered, and the
    /// category's name as it is then.
    async fn undo(app: &App, id: i64) -> (StatusCode, Option<String>) {
        let response = test_app::request(app, "DELETE", &split_path(id), None).await;
        let status = response.status();
        if status != StatusCode::OK {
            return (status, None);
        }
        let set: CategorySet = serde_json::from_str(&test_app::text(response).await).unwrap();
        (status, Some(set.name))
    }

    #[tokio::test]
    async fn undoing_a_split_brings_back_the_first_parts_category_for_the_whole_amount() {
        let app = app().await;
        let payment = row(&app, -472_91).await;
        let (strom, telefon) = (
            category_id(&app, "Strom").await,
            category_id(&app, "Telefon").await,
        );
        assert_eq!(
            undo(&app, payment.id).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        split(
            &app,
            payment.id,
            vec![part(telefon, -100_00, Some("Handy")), part(strom, 0, None)],
        )
        .await;

        assert_eq!(
            undo(&app, payment.id).await,
            (StatusCode::OK, Some("Telefon".into()))
        );

        let undone = row(&app, -472_91).await;
        assert_eq!(
            (undone.category, undone.splits, undone.category_guess),
            (
                Categorized::One {
                    name: "Telefon".into()
                },
                vec![line("Telefon", -472_91, None)],
                None
            )
        );
        assert_eq!(undo(&app, 999_999).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_split_stays_the_owners_where_the_app_would_categorize_it_automatically() {
        // Ishavskraft's bills, always electricity: the payment of January
        // is categorized automatically (US-38).
        let bill = |date: &str| Transaction {
            date: date.into(),
            payee: Some("Ishavskraft AS".into()),
            legs: vec![Leg {
                account: 0,
                amount: -400_00,
                statement_text: None,
            }],
            splits: vec![Split {
                category: 0,
                amount: -400_00,
                currency: "NOK".into(),
            }],
            trades: Vec::new(),
            opening: false,
        };
        let app = app_with(vec![bill("2024-10-31"), bill("2024-11-29")]).await;
        let payment = row(&app, -472_91).await;
        assert_eq!(payment.category_guess, Some(Guess::Automatic));
        let (strom, telefon) = (
            category_id(&app, "Strom").await,
            category_id(&app, "Telefon").await,
        );

        split(
            &app,
            payment.id,
            vec![part(strom, -400_00, None), part(telefon, 0, None)],
        )
        .await;
        // Whatever the app derives anew.
        app.ledger.change(async |_| Ok(())).await.unwrap();

        let split = row(&app, -472_91).await;
        assert_eq!(
            (split.category, split.category_guess),
            (Categorized::Split { parts: 2 }, None)
        );
        let review: Review = test_app::get_json(&app, REVIEW_PATH).await;
        assert!(
            review
                .groups
                .iter()
                .flat_map(|group| &group.rows)
                .all(|row| row.id != payment.id)
        );
    }

    #[tokio::test]
    async fn a_split_whose_amount_reading_again_corrects_has_its_last_part_hold_what_is_left_then()
    {
        let app = app().await;
        // As an older importer read January: the card payment of 43,00 as
        // 4,30.
        sqlx::query(
            "UPDATE leg SET amount = -430 WHERE amount = -4300; \
             UPDATE statement_import SET importer = 'dnb-1'",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap();
        let card = row(&app, -4_30).await;
        let (strom, telefon) = (
            category_id(&app, "Strom").await,
            category_id(&app, "Telefon").await,
        );
        split(
            &app,
            card.id,
            vec![
                part(strom, -1_00, Some("Bus")),
                part(telefon, 0, Some("Rest")),
            ],
        )
        .await;

        let response = test_app::request(&app, "POST", READ_AGAIN_PATH, None).await;
        assert_eq!(response.status(), StatusCode::OK);

        assert_eq!(
            row(&app, -43_00).await.splits,
            [
                line("Strom", -1_00, Some("Bus")),
                line("Telefon", -42_00, Some("Rest"))
            ]
        );
    }

    #[tokio::test]
    async fn a_last_part_reading_again_leaves_with_nothing_is_gone() {
        let app = app().await;
        // Read as 47,91 more than the statement says.
        sqlx::query(
            "UPDATE leg SET amount = -52082 WHERE amount = -47291; \
             UPDATE statement_import SET importer = 'dnb-1'",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap();
        let payment = row(&app, -520_82).await;
        let (strom, telefon, lebensmittel) = (
            category_id(&app, "Strom").await,
            category_id(&app, "Telefon").await,
            category_id(&app, "Lebensmittel").await,
        );
        split(
            &app,
            payment.id,
            vec![
                part(strom, -400_00, None),
                part(telefon, -72_91, None),
                part(lebensmittel, 0, None),
            ],
        )
        .await;
        assert_eq!(row(&app, -520_82).await.splits[2].amount, -47_91);

        let response = test_app::request(&app, "POST", READ_AGAIN_PATH, None).await;
        assert_eq!(response.status(), StatusCode::OK);

        assert_eq!(
            row(&app, -472_91).await.splits,
            [line("Strom", -400_00, None), line("Telefon", -72_91, None)]
        );
    }
}
