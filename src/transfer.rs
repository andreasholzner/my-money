//! The transfers (ADR-0010): what a leg is as part of a transfer, its
//! status, set here and nowhere else, and what the owner may do with a leg
//! ([`may`]).
//!
//! Matching transfers (US-44): money going out of one of the owner's
//! accounts and the same amount coming into another, in one currency, a few
//! days apart, is one transfer when nothing else fits either leg. In two
//! currencies (US-46), the amounts need only be close at the reference rate
//! of the day the money left (US-45). The owner confirms or rejects the
//! transfers proposed, joins and undoes transfers by hand, and sets legs to
//! be transfers to another account ([`review`], US-47); those whose other
//! leg is not matched yet are the open transfers ([`open`], US-48).

use std::collections::{BTreeSet, HashMap, HashSet};

use sqlx::SqliteConnection;

use my_money_types::{LegStatus, May};

use crate::exchange_rate::Rate;
use crate::ledger::Ledger;
use crate::split::ONLY_GUESSED;

pub mod derived;
pub mod open;
pub mod review;

/// Matches the transfers of the imported legs ([`match_legs`]), at the end
/// of each change, as a pass of the categorization
/// ([`crate::categorize::catch_up`]): so whenever a statement
/// is imported, replaced or read again. The two legs of a transfer are
/// joined into one transaction, of the day the money left, without a payee
/// or a category; the leg that came in keeps its own booking date. A
/// transfer matched before that no longer follows is taken apart again,
/// each leg a transaction of its own. The transfers proposed are recorded
/// anew, in place of those proposed before, and so are the `rates` that
/// were missing.
///
/// Open to matching are, besides KMyMoney's legs of a transfer whose other
/// leg gave way to the statements of its account (US-82), the legs
/// imported from statements that the owner
/// has neither categorized nor given a payee, nor KMyMoney a category
/// (US-29), nor said they are no transfer (US-47): what the owner set says
/// the transaction is income or spending. A leg the owner set to be a
/// transfer to another account is open whatever else it has. A leg that
/// is a transfer to another account ([`derive_transfer_to`]) is matched
/// only to a leg there. A transfer the owner confirmed or joined by hand
/// stays as it is, unless one of its legs has left the ledger: then it is
/// taken apart.
pub(crate) async fn match_transfers(
    tx: &mut SqliteConnection,
    rates: &Rates,
) -> anyhow::Result<()> {
    // What is left of a transfer the owner made, one leg gone: a
    // transaction of its own again, with its payee before it is matched.
    let left_alone: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT txn_id FROM leg WHERE status = 'joined' \
           AND (SELECT count(*) FROM leg AS other WHERE other.txn_id = leg.txn_id) < 2",
    )
    .fetch_all(&mut *tx)
    .await?;
    for txn in &left_alone {
        take_apart(tx, *txn).await?;
    }
    if !left_alone.is_empty() {
        crate::payee::derive(tx).await?;
    }
    derive_transfer_to(tx).await?;
    if derived::give_way(tx).await? {
        crate::payee::derive(tx).await?;
        derive_transfer_to(tx).await?;
    }
    let legs = open_legs(tx).await?;
    let matching = match_legs(&legs, rates);
    let mut to_join: HashSet<(i64, i64)> = matching.automatic.iter().copied().collect();

    // Those matched before: kept if they still follow, else taken apart.
    let matched: Vec<(i64, i64, i64)> = sqlx::query_as(&format!(
        "SELECT leg.txn_id, leg.id, leg.amount FROM leg JOIN txn ON txn.id = leg.txn_id \
             WHERE leg.status = 'matched' AND NOT {} ORDER BY leg.txn_id, leg.id",
        derived::HOLDS_DERIVED
    ))
    .fetch_all(&mut *tx)
    .await?;
    let mut by_txn: HashMap<i64, Vec<(i64, i64)>> = HashMap::new();
    for (txn, leg, amount) in matched {
        by_txn.entry(txn).or_default().push((leg, amount));
    }
    for (txn, legs) in by_txn {
        let pair = match legs.as_slice() {
            [(a, amount), (b, _)] if *amount < 0 => Some((*a, *b)),
            [(a, _), (b, _)] => Some((*b, *a)),
            _ => None,
        };
        if pair.is_some_and(|pair| to_join.remove(&pair)) {
            continue;
        }
        take_apart(tx, txn).await?;
    }
    let mut to_join: Vec<(i64, i64)> = to_join.into_iter().collect();
    to_join.sort();
    for (out, into) in to_join {
        join(tx, out, into).await?;
    }

    sqlx::query("DELETE FROM transfer_proposal")
        .execute(&mut *tx)
        .await?;
    for (out, into) in matching.proposed {
        sqlx::query("INSERT INTO transfer_proposal (out_leg_id, in_leg_id) VALUES (?, ?)")
            .bind(out)
            .bind(into)
            .execute(&mut *tx)
            .await?;
    }
    settle_status(tx).await?;
    derived::book(tx).await?;

    sqlx::query("DELETE FROM exchange_rate_missing")
        .execute(&mut *tx)
        .await?;
    for (currency, day) in &rates.missing {
        sqlx::query("INSERT INTO exchange_rate_missing (currency, day) VALUES (?, ?)")
            .bind(currency)
            .bind(day)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

/// A leg's status once its transfer to another account is set to `to` (an
/// expression), as a value for `leg.status` in the update that sets it:
/// a leg matched or proposed stays so, one in a transfer the owner made or
/// said to be none has none.
fn status_with_transfer_to(to: &str) -> String {
    format!(
        "CASE WHEN status IN ('plain', 'open') \
              THEN CASE WHEN {to} IS NULL THEN 'plain' ELSE 'open' END \
              ELSE status END"
    )
}

/// Sets the status of the legs neither in a transfer nor said to be none
/// anew from what matching leaves: proposed, an open transfer, a leg of the
/// history's transfers, or else plain.
async fn settle_status(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE leg SET status = CASE \
             WHEN EXISTS (SELECT 1 FROM transfer_proposal \
                          WHERE leg.id IN (out_leg_id, in_leg_id)) THEN 'proposed' \
             WHEN transfer_to IS NOT NULL THEN 'open' \
             WHEN source = 'history' \
                  AND EXISTS (SELECT 1 FROM leg AS other \
                              WHERE other.txn_id = leg.txn_id AND other.id <> leg.id) \
                  THEN 'history' \
             ELSE 'plain' END \
         WHERE status IN ('plain', 'open', 'proposed', 'history')",
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The imported legs open to matching (see [`match_transfers`]), as a
/// condition on `leg` and `txn`.
fn open() -> String {
    format!(
        "(leg.source = 'statement' \
         OR (leg.source = 'history' AND leg.transfer_to IS NOT NULL \
             AND leg.transfer_to_derived = 0)) \
    AND leg.status IN ('plain', 'open', 'proposed', 'matched') \
    AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id) \
    AND ((leg.transfer_to IS NOT NULL AND leg.transfer_to_derived = 0) \
         OR ((txn.payee_derived = 1 OR txn.payee_id IS NULL) AND {ONLY_GUESSED}))"
    )
}

/// The imported legs open to matching (see [`match_transfers`]).
async fn open_legs(tx: &mut SqliteConnection) -> sqlx::Result<Vec<Leg>> {
    let open: Vec<(i64, i64, String, String, i64, Option<i64>)> = sqlx::query_as(&format!(
        "SELECT leg.id, leg.account_id, account.currency, coalesce(leg.date, txn.date), \
                leg.amount, leg.transfer_to \
         FROM leg JOIN txn ON txn.id = leg.txn_id JOIN account ON account.id = leg.account_id \
         WHERE {} AND NOT {}",
        open(),
        derived::HOLDS_DERIVED
    ))
    .fetch_all(&mut *tx)
    .await?;
    Ok(open
        .into_iter()
        .map(|(id, account, currency, date, amount, to)| Leg {
            id,
            account,
            currency,
            date,
            amount,
            to,
        })
        .collect())
}

/// Works out anew which open legs are transfers to another of the owner's
/// accounts: because the other party's IBAN printed with it is one of
/// theirs (US-48), or else because the owner set the last of their payee's
/// in the same direction to be one (US-47); one the owner set itself
/// stays. A leg in a transfer the app matched has no payee: it keeps what
/// it had. A leg no longer open to matching is no such transfer by either.
async fn derive_transfer_to(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    let remembered: HashMap<(i64, bool), i64> = sqlx::query_as::<_, (i64, bool, i64)>(
        "SELECT payee_id, out, account_id FROM payee_transfer",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(payee, out, account)| ((payee, out), account))
    .collect();
    let own: Vec<(i64, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT id, number, iban FROM account")
            .fetch_all(&mut *tx)
            .await?;
    /// An open leg, with what its transfer to another account follows from.
    #[derive(sqlx::FromRow)]
    struct Open {
        id: i64,
        account_id: i64,
        amount: i64,
        payee_id: Option<i64>,
        /// The other party's, as printed with it.
        iban: Option<String>,
        transfer_to: Option<i64>,
        /// In a transfer the app matched: without a payee.
        matched: bool,
    }
    let open: Vec<Open> = sqlx::query_as(&format!(
        "SELECT leg.id, leg.account_id, leg.amount, txn.payee_id, leg.iban, leg.transfer_to, \
                leg.status = 'matched' AS matched \
         FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE {} AND (leg.transfer_to IS NULL OR leg.transfer_to_derived = 1)",
        open()
    ))
    .fetch_all(&mut *tx)
    .await?;
    let mut derived: HashMap<i64, Option<i64>> = HashMap::new();
    for leg in open {
        let by_iban = leg
            .iban
            .as_deref()
            .and_then(|iban| other_own_account(&own, leg.account_id, iban))
            .filter(|_| leg.amount != 0);
        let to = if let Some(to) = by_iban {
            Some(to)
        } else if leg.matched {
            leg.transfer_to
        } else {
            leg.payee_id
                .and_then(|payee| remembered.get(&(payee, leg.amount < 0)).copied())
                .filter(|&to| to != leg.account_id && leg.amount != 0)
        };
        derived.insert(leg.id, to);
    }
    let before: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM leg WHERE transfer_to IS NOT NULL AND transfer_to_derived = 1",
    )
    .fetch_all(&mut *tx)
    .await?;
    for leg in before {
        if !derived.contains_key(&leg) {
            sqlx::query(&format!(
                "UPDATE leg SET transfer_to = NULL, transfer_to_derived = 0, status = {} \
                 WHERE id = ?",
                status_with_transfer_to("NULL")
            ))
            .bind(leg)
            .execute(&mut *tx)
            .await?;
        }
    }
    for (leg, to) in derived {
        sqlx::query(&format!(
            "UPDATE leg SET transfer_to = ?1, transfer_to_derived = ?1 IS NOT NULL, status = {} \
             WHERE id = ?2 AND transfer_to IS NOT ?1",
            status_with_transfer_to("?1")
        ))
        .bind(to)
        .bind(leg)
        .execute(&mut *tx)
        .await?;
    }
    // A transfer that would need an amount no statement says (US-80).
    derived::refuse(tx).await?;
    Ok(())
}

/// Which of the owner's accounts `own` (id, number, IBAN), other than the
/// leg's own `account`, the other party's IBAN `iban` printed with a leg
/// belongs to, if any.
fn other_own_account(
    own: &[(i64, Option<String>, Option<String>)],
    account: i64,
    iban: &str,
) -> Option<i64> {
    if iban.trim().is_empty() {
        return None;
    }
    own.iter()
        .find(|(id, number, own_iban)| {
            // Printed as an IBAN, with no account number of its own.
            *id != account && crate::account_number::belongs(number, own_iban, "", iban)
        })
        .map(|(id, ..)| *id)
}

/// The reference rates matching the open legs needs (US-46), each kept in
/// the ledger or fetched now (US-45). Once Norges Bank cannot be reached,
/// only the rates kept are had, the others are missing, and the next change
/// asks for them again. A currency Norges Bank has no rate for is not
/// missing: no leg in it is matched to one in another currency.
pub(crate) async fn rates(ledger: &Ledger) -> anyhow::Result<Rates> {
    let legs = open_legs(&mut *ledger.pool().acquire().await?).await?;
    let needed = rates_needed(&legs)
        .into_iter()
        .filter_map(|(currency, day)| Some((currency, date(&day)?)));
    let looked_up = ledger.rates().look_up(needed).await;
    Ok(Rates {
        known: looked_up
            .known
            .into_iter()
            .map(|((currency, day), rate)| ((currency, day_text(day)), rate))
            .collect(),
        missing: looked_up
            .unreachable
            .into_iter()
            .map(|(currency, day)| (currency, day_text(day)))
            .collect(),
    })
}

/// Whether matching transfers between currencies missed a rate it could
/// not fetch the last time (US-46).
pub async fn rates_missing(ledger: &Ledger) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM exchange_rate_missing)")
        .fetch_one(ledger.pool())
        .await
}

/// The transfers proposed, each as its leg out and its leg in: what the
/// list of proposed transfers (US-47) shows.
async fn proposed(tx: &mut SqliteConnection) -> sqlx::Result<Vec<(i64, i64)>> {
    sqlx::query_as("SELECT out_leg_id, in_leg_id FROM transfer_proposal ORDER BY 1, 2")
        .fetch_all(&mut *tx)
        .await
}

/// Joins the leg `into` into the transaction of the leg `out`, as one
/// transfer the app matched: the leg keeps its booking date, its own
/// transaction goes, with the category guessed for it; so does that of
/// `out`, and its payee.
async fn join(tx: &mut SqliteConnection, out: i64, into: i64) -> sqlx::Result<()> {
    let (txn, date): (i64, String) = sqlx::query_as(
        "SELECT txn.id, txn.date FROM leg JOIN txn ON txn.id = leg.txn_id WHERE leg.id = ?",
    )
    .bind(into)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE leg SET txn_id = (SELECT txn_id FROM leg WHERE id = ?1), \
                        date = coalesce(date, ?2) \
         WHERE id = ?3",
    )
    .bind(out)
    .bind(&date)
    .bind(into)
    .execute(&mut *tx)
    .await?;
    let transfer: i64 = sqlx::query_scalar("SELECT txn_id FROM leg WHERE id = ?")
        .bind(out)
        .fetch_one(&mut *tx)
        .await?;
    crate::split::drop_parts(tx, &[txn, transfer]).await?;
    sqlx::query("DELETE FROM txn WHERE id = ?")
        .bind(txn)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE txn SET payee_id = NULL, payee_derived = 0 \
         WHERE id = (SELECT txn_id FROM leg WHERE id = ?)",
    )
    .bind(out)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE leg SET status = 'matched' WHERE id IN (?, ?)")
        .bind(out)
        .bind(into)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// Whether the owner made the transaction `txn` a transfer, or set a leg
/// of it to be one to another account (US-47).
pub(crate) async fn set_by_owner(tx: &mut SqliteConnection, txn: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM leg WHERE txn_id = ?1 AND status = 'joined') \
             OR EXISTS (SELECT 1 FROM leg WHERE txn_id = ?1 \
                        AND transfer_to IS NOT NULL AND transfer_to_derived = 0)",
    )
    .bind(txn)
    .fetch_one(&mut *tx)
    .await
}

/// Takes the transfer the app matched that the leg `leg` is in apart, if it
/// is in one, and gives the leg's transaction then.
pub(crate) async fn leave_transfer(tx: &mut SqliteConnection, leg: i64) -> sqlx::Result<i64> {
    let (txn, matched): (i64, bool) =
        sqlx::query_as("SELECT txn_id, status = 'matched' FROM leg WHERE id = ?")
            .bind(leg)
            .fetch_one(&mut *tx)
            .await?;
    if !matched {
        return Ok(txn);
    }
    take_apart(tx, txn).await?;
    sqlx::query_scalar("SELECT txn_id FROM leg WHERE id = ?")
        .bind(leg)
        .fetch_one(&mut *tx)
        .await
}

/// Takes the transfer `txn` the app matched apart: each leg of a booking
/// date of its own becomes a transaction of its own again, of that date,
/// and what is left is a transaction like any other.
async fn take_apart(tx: &mut SqliteConnection, txn: i64) -> sqlx::Result<()> {
    // A derived leg (US-80) is only there as part of its transfer.
    sqlx::query("DELETE FROM leg WHERE txn_id = ? AND source = 'derived'")
        .bind(txn)
        .execute(&mut *tx)
        .await?;
    // Each leg as it was before the transfer: one the owner said is none
    // stays so, the others are open to matching again.
    sqlx::query(
        "UPDATE leg SET status = CASE \
             WHEN status = 'not_transfer' THEN status \
             WHEN transfer_to IS NOT NULL THEN 'open' ELSE 'plain' END \
         WHERE txn_id = ?",
    )
    .bind(txn)
    .execute(&mut *tx)
    .await?;
    let own: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, date FROM leg WHERE txn_id = ? AND date IS NOT NULL")
            .bind(txn)
            .fetch_all(&mut *tx)
            .await?;
    for (leg, date) in own {
        let own_txn = sqlx::query("INSERT INTO txn (date, payee_id) VALUES (?, NULL)")
            .bind(&date)
            .execute(&mut *tx)
            .await?
            .last_insert_rowid();
        sqlx::query("UPDATE leg SET txn_id = ?, date = NULL WHERE id = ?")
            .bind(own_txn)
            .bind(leg)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "DELETE FROM txn WHERE id = ? AND NOT EXISTS (SELECT 1 FROM leg WHERE leg.txn_id = txn.id)",
    )
    .bind(txn)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// An account, a row `account`, a leg may be set to be a transfer to
/// (US-47): no depot, and open, unless its statements are not imported or
/// the owner set its closing date, as its transfers then book its legs, up
/// to its closing (US-80, US-82).
pub(crate) const TRANSFER_TARGET: &str = "NOT account.depot AND (NOT account.closed \
     OR account.without_statements OR account.closing_date IS NOT NULL)";

/// The statuses of a leg in a transaction with another, a transfer, as a
/// list for SQL's `IN`: see [`LegStatus::in_transfer`].
pub(crate) const IN_TRANSFER: &str = "('history', 'matched', 'joined')";

/// The SQL list for `IN` of the statuses of a leg that is income or
/// spending.
macro_rules! income_or_spending {
    () => {
        "('plain', 'not_transfer')"
    };
}

/// The SQL for a trade in the transaction `$txn` (an expression) that moves
/// units or money for them: a buy, a sale, units added or removed. A
/// distribution is income, categorized as any (US-82).
macro_rules! traded {
    ($txn:literal) => {
        concat!(
            "EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = ",
            $txn,
            " AND trade.kind <> 'dividend')"
        )
    };
}
pub(crate) use traded;

/// The SQL for a derived leg, a row `leg`.
macro_rules! derived {
    () => {
        "leg.source IN ('derived', 'result')"
    };
}

/// The statuses of a leg that is income or spending, as a list for SQL's
/// `IN`: nothing said of it, or said by the owner to be no transfer.
pub(crate) const INCOME_OR_SPENDING: &str = income_or_spending!();

/// A leg, a row `leg`, proposed as a transfer (US-47).
pub(crate) const PROPOSED_TRANSFER: &str = "leg.status = 'proposed'";

/// A leg, a row `leg`, in a transfer the app matched (US-44, US-46).
pub(crate) const MATCHED: &str = "leg.status = 'matched'";

/// A leg, a row `leg`, derived (US-80): the leg of a transfer on an account
/// without imported statements, or such an account's result at closing.
pub(crate) const DERIVED: &str = derived!();

/// A leg, a row `leg` of the transaction `txn`, the app reviews and guesses
/// a category for (ADR-0010): read from a statement, or from a bank's
/// notice, as the salary of a lot of shares and a dividend on the ASK's
/// cash account are (US-55); income or spending, not of a trade, but for a
/// distribution.
pub(crate) const TO_CATEGORIZE: &str = concat!(
    "leg.source IN ('statement', 'notice') AND leg.status IN ",
    income_or_spending!(),
    " AND NOT ",
    traded!("txn.id")
);

/// What says what the owner may do with a leg ([`may`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LegFacts {
    pub status: LegStatus,
    /// Read from a statement.
    pub from_statement: bool,
    /// An account's opening balance, or the bookings of a statement
    /// missing (US-82): what it is follows from the statements.
    pub opening: bool,
    /// A leg of a trade in a depot, other than a distribution.
    pub traded: bool,
    /// Into how many parts its transaction is split.
    pub parts: i64,
    /// Every leg of its transaction read from a statement, or derived
    /// from one (US-80).
    pub all_from_statements: bool,
    /// Derived (US-80): the leg of a transfer on an account without
    /// imported statements, or such an account's result at closing.
    pub derived: bool,
}

/// The columns of [`LegFacts`] of the leg `leg`, in their order.
pub(crate) const LEG_FACTS: &str = concat!(
    "leg.status, leg.source = 'statement', \
     leg.source IN ('opening', 'gap'), ",
    traded!("leg.txn_id"),
    ", \
     (SELECT count(*) FROM split WHERE split.txn_id = leg.txn_id), \
     NOT EXISTS (SELECT 1 FROM leg AS other \
                 WHERE other.txn_id = leg.txn_id \
                   AND other.source NOT IN ('statement', 'derived')), ",
    derived!()
);

/// The row of [`LEG_FACTS`] as [`LegFacts`].
pub(crate) type LegFactsRow = (String, bool, bool, bool, i64, bool, bool);

impl LegFacts {
    pub(crate) fn from_row(
        (status, from_statement, opening, traded, parts, all_from_statements, derived): LegFactsRow,
    ) -> LegFacts {
        LegFacts {
            status: LegStatus::parse(&status).expect("the ledger checks the status"),
            from_statement,
            opening,
            traded,
            parts,
            all_from_statements,
            derived,
        }
    }
}

/// The facts of the leg `leg`, if there is one.
pub(crate) async fn leg_facts(
    tx: &mut SqliteConnection,
    leg: i64,
) -> sqlx::Result<Option<LegFacts>> {
    let row: Option<LegFactsRow> =
        sqlx::query_as(&format!("SELECT {LEG_FACTS} FROM leg WHERE leg.id = ?"))
            .bind(leg)
            .fetch_optional(&mut *tx)
            .await?;
    Ok(row.map(LegFacts::from_row))
}

/// What the owner may do with a leg (ADR-0010). A leg in a transfer has no
/// category, payee or parts of its own; nor has a leg of a trade, which
/// says what it is, nor an account's opening balance, any category or
/// parts. A category is set on a transaction not split, a split one is
/// changed as parts. Only legs read from a statement are joined into
/// transfers, and a leg of the history open to matching, as its other leg
/// gave way to the statements of its account (US-82); only a transfer of
/// legs read from statements, or of one and the leg derived from it, is
/// undone. A derived leg follows from the facts: the
/// result of an account at closing has the category chosen for all.
pub(crate) fn may(leg: &LegFacts) -> May {
    let alone = !leg.status.in_transfer() && !leg.derived;
    let categorized = alone && !leg.traded && !leg.opening;
    May {
        category: categorized && leg.parts <= 1,
        split: categorized,
        payee: alone,
        join: alone
            && !leg.traded
            && (leg.from_statement || matches!(leg.status, LegStatus::Open | LegStatus::Proposed)),
        undo: matches!(leg.status, LegStatus::Matched | LegStatus::Joined)
            && leg.all_from_statements,
    }
}

/// The status of each of the legs `legs`, and what the owner may do with
/// it.
pub(crate) async fn may_of_legs(
    pool: &sqlx::SqlitePool,
    legs: &[i64],
) -> anyhow::Result<HashMap<i64, (LegStatus, May)>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(i64, String, bool, bool, bool, i64, bool, bool)> = sqlx::query_as(&format!(
        "SELECT leg.id, {LEG_FACTS} FROM leg \
         WHERE leg.id IN (SELECT value FROM json_each(?))"
    ))
    .bind(serde_json::to_string(legs)?)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, status, from_statement, opening, traded, parts, all, derived)| {
                let facts = LegFacts::from_row((
                    status,
                    from_statement,
                    opening,
                    traded,
                    parts,
                    all,
                    derived,
                ));
                (id, (facts.status, may(&facts)))
            },
        )
        .collect())
}

/// What the owner may do with the leg `leg`, if there is one.
pub(crate) async fn may_of(tx: &mut SqliteConnection, leg: i64) -> sqlx::Result<Option<May>> {
    Ok(leg_facts(tx, leg).await?.as_ref().map(may))
}

/// Why the owner's change to a transfer was not made (US-47).
#[derive(Debug, PartialEq, Eq)]
pub enum NotChanged {
    /// No such row.
    NoSuchRow,
    /// No such account, or the row's own.
    NoSuchAccount,
    /// Not a row this change can be made to: not imported from a
    /// statement, or already in a transfer, or not in one to undo; two
    /// rows of one account, or both money going out or both coming in.
    NotPossible,
}

/// A leg as the owner's changes to transfers need it.
struct OwnLeg {
    txn_id: i64,
    account_id: i64,
    amount: i64,
    status: LegStatus,
    may: May,
}

async fn own_leg(tx: &mut SqliteConnection, leg: i64) -> sqlx::Result<Option<OwnLeg>> {
    let Some((txn_id, account_id, amount)): Option<(i64, i64, i64)> =
        sqlx::query_as("SELECT txn_id, account_id, amount FROM leg WHERE id = ?")
            .bind(leg)
            .fetch_optional(&mut *tx)
            .await?
    else {
        return Ok(None);
    };
    let facts = leg_facts(tx, leg).await?.expect("the leg is there");
    Ok(Some(OwnLeg {
        txn_id,
        account_id,
        amount,
        status: facts.status,
        may: may(&facts),
    }))
}

/// Joins the legs `a` and `b` into one transfer, as the owner confirmed a
/// proposal or joined them by hand (US-47): one money going out, the other
/// coming in, on two accounts. Any category or payee either had goes;
/// matching leaves the transfer as it is.
async fn join_by_owner(
    tx: &mut SqliteConnection,
    a: i64,
    b: i64,
) -> sqlx::Result<Result<(), NotChanged>> {
    let (Some(leg_a), Some(leg_b)) = (own_leg(tx, a).await?, own_leg(tx, b).await?) else {
        return Ok(Err(NotChanged::NoSuchRow));
    };
    if !leg_a.may.join
        || !leg_b.may.join
        || leg_a.account_id == leg_b.account_id
        || (leg_a.amount < 0) == (leg_b.amount < 0)
    {
        return Ok(Err(NotChanged::NotPossible));
    }
    let (out, into) = if leg_a.amount < 0 { (a, b) } else { (b, a) };
    join(tx, out, into).await?;
    sqlx::query(
        "UPDATE leg SET transfer_to = NULL, transfer_to_derived = 0, status = 'joined' \
         WHERE id IN (?, ?)",
    )
    .bind(out)
    .bind(into)
    .execute(&mut *tx)
    .await?;
    Ok(Ok(()))
}

/// Undoes the transfer the leg `leg` is in, one the app matched or the
/// owner made of two imported legs (US-47): each leg is a transaction of
/// its own again, said to be no transfer, so it goes to the review list.
async fn undo(tx: &mut SqliteConnection, leg: i64) -> sqlx::Result<Result<(), NotChanged>> {
    let Some(own) = own_leg(tx, leg).await? else {
        return Ok(Err(NotChanged::NoSuchRow));
    };
    if !own.may.undo {
        return Ok(Err(NotChanged::NotPossible));
    }
    sqlx::query(
        "UPDATE leg SET transfer_to = NULL, transfer_to_derived = 0, status = 'not_transfer' \
         WHERE txn_id = ?",
    )
    .bind(own.txn_id)
    .execute(&mut *tx)
    .await?;
    take_apart(tx, own.txn_id).await?;
    Ok(Ok(()))
}

/// Rejects the proposed leg `leg` as a transfer (US-47): it is income or
/// spending, and goes to the review list.
async fn reject(tx: &mut SqliteConnection, leg: i64) -> sqlx::Result<Result<(), NotChanged>> {
    let Some(own) = own_leg(tx, leg).await? else {
        return Ok(Err(NotChanged::NoSuchRow));
    };
    if !own.may.join || own.status != LegStatus::Proposed {
        return Ok(Err(NotChanged::NotPossible));
    }
    sqlx::query(
        "UPDATE leg SET transfer_to = NULL, transfer_to_derived = 0, status = 'not_transfer' \
         WHERE id = ?",
    )
    .bind(leg)
    .execute(&mut *tx)
    .await?;
    Ok(Ok(()))
}

/// Sets the leg `leg` to be a transfer to or from the owner's account
/// `account`, in place of a category (US-47): it is matched only to a leg
/// there. Refused for an account without imported statements in another
/// currency, on a day its statements are not imported (US-80). Remembered for its payee, unless an intermediary, in its
/// direction: their next transactions are such transfers too.
async fn set_transfer_to(
    tx: &mut SqliteConnection,
    leg: i64,
    account: i64,
) -> sqlx::Result<Result<(), NotChanged>> {
    let Some(own) = own_leg(tx, leg).await? else {
        return Ok(Err(NotChanged::NoSuchRow));
    };
    let exists: bool = sqlx::query_scalar(&format!(
        "SELECT EXISTS (SELECT 1 FROM account WHERE id = ? AND {TRANSFER_TARGET})"
    ))
    .bind(account)
    .fetch_one(&mut *tx)
    .await?;
    if !exists || account == own.account_id {
        return Ok(Err(NotChanged::NoSuchAccount));
    }
    if !own.may.join || own.amount == 0 {
        return Ok(Err(NotChanged::NotPossible));
    }
    let refused: bool = sqlx::query_scalar(&format!(
        "SELECT {} FROM leg JOIN txn ON txn.id = leg.txn_id WHERE leg.id = ?2",
        derived::refused("?1")
    ))
    .bind(account)
    .bind(leg)
    .fetch_one(&mut *tx)
    .await?;
    if refused {
        return Ok(Err(NotChanged::NotPossible));
    }
    crate::split::drop_parts(tx, &[own.txn_id]).await?;
    sqlx::query(
        "UPDATE leg SET transfer_to = ?, transfer_to_derived = 0, \
                        status = CASE WHEN status = 'proposed' THEN status ELSE 'open' END \
         WHERE id = ?",
    )
    .bind(account)
    .bind(leg)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT OR REPLACE INTO payee_transfer (payee_id, out, account_id) \
         SELECT payee.id, ?, ? FROM txn JOIN payee ON payee.id = txn.payee_id \
         WHERE txn.id = ? AND payee.intermediary = 0",
    )
    .bind(own.amount < 0)
    .bind(account)
    .bind(own.txn_id)
    .execute(&mut *tx)
    .await?;
    Ok(Ok(()))
}

/// The owner categorized the transaction of the leg `leg` (US-41, US-42):
/// it is no transfer to another account, and its payee's transactions in
/// its direction are no longer such transfers by it (US-47).
pub(crate) async fn categorized_by_owner(tx: &mut SqliteConnection, leg: i64) -> sqlx::Result<()> {
    let forgotten: Option<(bool, i64)> = sqlx::query_as(
        "DELETE FROM payee_transfer \
         WHERE (payee_id, out) = (SELECT txn.payee_id, leg.amount < 0 \
                                  FROM leg JOIN txn ON txn.id = leg.txn_id WHERE leg.id = ?) \
         RETURNING out, account_id",
    )
    .bind(leg)
    .fetch_optional(&mut *tx)
    .await?;
    // A leg in a transfer has no payee to tell whose it was: every one so
    // derived of that account and direction is worked out anew once it is
    // a transaction of its own.
    if let Some((out, account)) = forgotten {
        sqlx::query(&format!(
            "UPDATE leg SET transfer_to = NULL, transfer_to_derived = 0, status = {} \
             WHERE transfer_to_derived = 1 AND transfer_to = ? AND (amount < 0) = ?",
            status_with_transfer_to("NULL")
        ))
        .bind(account)
        .bind(out)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(&format!(
        "UPDATE leg SET transfer_to = NULL, transfer_to_derived = 0, status = {} WHERE id = ?",
        status_with_transfer_to("NULL")
    ))
    .bind(leg)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The proposed transfers (`pairs` of a leg out and a leg in) as the list
/// shows them (US-47): of legs proposed with one another, the leg with the
/// most candidates, with them; on a tie, the leg going out, then the first.
/// Each such leg once, in the order of `pairs`.
pub fn group_proposals(pairs: &[(i64, i64)]) -> Vec<(i64, Vec<i64>)> {
    let mut candidates: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut order: Vec<i64> = Vec::new();
    for &(out, into) in pairs {
        for (leg, other) in [(out, into), (into, out)] {
            let them = candidates.entry(leg).or_insert_with(|| {
                order.push(leg);
                Vec::new()
            });
            them.push(other);
        }
    }
    let out: HashSet<i64> = pairs.iter().map(|&(out, _)| out).collect();
    let mut seen: HashSet<i64> = HashSet::new();
    let mut groups = Vec::new();
    for &start in &order {
        if seen.contains(&start) {
            continue;
        }
        // The legs proposed with one another, in the order first seen.
        let mut component = vec![start];
        seen.insert(start);
        let mut at = 0;
        while at < component.len() {
            for &other in &candidates[&component[at]] {
                if seen.insert(other) {
                    component.push(other);
                }
            }
            at += 1;
        }
        component.sort_by_key(|leg| order.iter().position(|seen| seen == leg));
        let hub = component
            .iter()
            .copied()
            .max_by_key(|leg| {
                (
                    candidates[leg].len(),
                    out.contains(leg),
                    std::cmp::Reverse(order.iter().position(|seen| seen == leg)),
                )
            })
            .expect("one leg at least");
        groups.push((hub, candidates[&hub].clone()));
    }
    groups
}

/// How many days apart the two legs of a transfer may be booked, at most.
const DAYS_APART: i64 = 5;

/// An imported leg open to being matched.
#[derive(Clone, Debug)]
pub struct Leg {
    pub id: i64,
    pub account: i64,
    pub currency: String,
    /// Its booking date, `YYYY-MM-DD`.
    pub date: String,
    /// In the account's currency: negative for money going out.
    pub amount: i64,
    /// The account its other leg is on, if known to be one (US-47).
    pub to: Option<i64>,
}

/// The transfers the legs make, each as its leg out and its leg in.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Matching {
    /// Matched automatically: nothing else fits either leg.
    pub automatic: Vec<(i64, i64)>,
    /// Proposed: one of the legs has another that fits too (US-47).
    pub proposed: Vec<(i64, i64)>,
}

/// How far apart, in percent of the leg out, the two legs of a transfer
/// in different currencies may be at the reference rate to be matched
/// automatically (US-46).
const CLOSE_PERCENT: i128 = 3;

/// How far apart they may be, in percent, to be proposed at all.
const PROPOSED_PERCENT: i128 = 10;

/// The reference rates matching transfers between currencies needs, each
/// of a currency on a day (`YYYY-MM-DD`): those known, and those that could
/// not be had.
#[derive(Debug, Default)]
pub struct Rates {
    pub known: HashMap<(String, String), Rate>,
    pub missing: BTreeSet<(String, String)>,
}

impl Rates {
    /// NOK for one unit of `currency` on `day`, if known.
    fn nok_per(&self, currency: &str, day: &str) -> Option<Rate> {
        if currency == "NOK" {
            return Some(Rate::ONE);
        }
        self.known
            .get(&(currency.to_string(), day.to_string()))
            .copied()
    }
}

/// How well a leg in fits a leg out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fit {
    /// To be matched automatically if nothing else fits either leg.
    Close,
    /// Only to be proposed.
    Loose,
}

/// Whether the legs `out` and `into` booked close enough together are
/// apart by at most [`CLOSE_PERCENT`] or [`PROPOSED_PERCENT`] of `out`:
/// in one currency only the same amount fits; in two, they are compared in
/// NOK at the reference rates of the day the money left.
fn fit(out: &Leg, into: &Leg, rates: &Rates) -> Option<Fit> {
    if into.currency == out.currency {
        return (into.amount == -out.amount).then_some(Fit::Close);
    }
    let out_rate = rates.nok_per(&out.currency, &out.date)?;
    let into_rate = rates.nok_per(&into.currency, &out.date)?;
    let scale = out_rate.scale().max(into_rate.scale());
    let left = out_rate.nok_of(-out.amount, scale);
    let came = into_rate.nok_of(into.amount, scale);
    let apart = (came - left).abs() * 100;
    if apart <= CLOSE_PERCENT * left {
        Some(Fit::Close)
    } else if apart <= PROPOSED_PERCENT * left {
        Some(Fit::Loose)
    } else {
        None
    }
}

/// Whether the leg in `into` may be the other side of the leg out `out`,
/// whatever their amounts: on another account, booked at most
/// [`DAYS_APART`] days apart.
fn may_pair(out: &Leg, into: &Leg) -> bool {
    let day = |leg: &Leg| julian_day(&leg.date);
    out.amount < 0
        && into.amount > 0
        && into.account != out.account
        && out.to.is_none_or(|to| to == into.account)
        && into.to.is_none_or(|to| to == out.account)
        && matches!((day(out), day(into)), (Some(a), Some(b)) if (a - b).abs() <= DAYS_APART)
}

/// The rates [`match_legs`] needs for `legs`: of each currency other than
/// NOK on the day a leg out left that may pair with a leg in another
/// currency.
pub fn rates_needed(legs: &[Leg]) -> BTreeSet<(String, String)> {
    rates_needed_by_pair(legs)
        .flat_map(|(_, _, needed)| needed)
        .collect()
}

/// Each leg out and leg in in another currency that may pair, with the
/// rates comparing them needs.
fn rates_needed_by_pair(legs: &[Leg]) -> impl Iterator<Item = (&Leg, &Leg, Vec<(String, String)>)> {
    legs.iter().flat_map(move |out| {
        legs.iter()
            .filter(move |into| into.currency != out.currency && may_pair(out, into))
            .map(move |into| {
                let needed = [&out.currency, &into.currency]
                    .into_iter()
                    .filter(|currency| *currency != "NOK")
                    .map(|currency| (currency.clone(), out.date.clone()))
                    .collect();
                (out, into, needed)
            })
    })
}

/// The transfers `legs` make, with the reference `rates` for legs in two
/// currencies (US-46): a pair fits [`Fit::Close`] or only [`Fit::Loose`];
/// one without its rates does not fit. A leg that may pair with one whose
/// rate is missing waits for it: it is not matched at all until the rate
/// comes.
pub fn match_legs(legs: &[Leg], rates: &Rates) -> Matching {
    let mut waiting = HashSet::new();
    for (out, into, needed) in rates_needed_by_pair(legs) {
        if needed.iter().any(|rate| rates.missing.contains(rate)) {
            waiting.extend([out.id, into.id]);
        }
    }
    let legs: Vec<&Leg> = legs
        .iter()
        .filter(|leg| !waiting.contains(&leg.id))
        .collect();
    // Each leg's candidates on the other side, in the order given.
    let mut candidates: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut pairs = Vec::new();
    for &out in &legs {
        for &into in legs.iter().filter(|into| may_pair(out, into)) {
            if let Some(fit) = fit(out, into, rates) {
                candidates.entry(out.id).or_default().push(into.id);
                candidates.entry(into.id).or_default().push(out.id);
                pairs.push((out.id, into.id, fit));
            }
        }
    }
    let fits_only_one = |id: i64| candidates.get(&id).is_some_and(|them| them.len() == 1);
    let (automatic, proposed): (Vec<_>, Vec<_>) =
        pairs.into_iter().partition(|&(out, into, fit)| {
            fit == Fit::Close && fits_only_one(out) && fits_only_one(into)
        });
    let pair = |(out, into, _)| (out, into);
    Matching {
        automatic: automatic.into_iter().map(pair).collect(),
        proposed: proposed.into_iter().map(pair).collect(),
    }
}

/// The day `date`, `YYYY-MM-DD`, as a number counting on from one day to
/// the next.
pub(crate) fn julian_day(day: &str) -> Option<i64> {
    Some(date(day)?.to_julian_day().into())
}

/// How a leg writes its day: `YYYY-MM-DD`.
const DAY_TEXT: &[time::format_description::FormatItem<'static>] =
    time::macros::format_description!("[year]-[month]-[day]");

/// The day `day`, `YYYY-MM-DD`.
fn date(day: &str) -> Option<time::Date> {
    time::Date::parse(day, DAY_TEXT).ok()
}

/// The day `day` as a leg writes it.
fn day_text(day: time::Date) -> String {
    day.format(DAY_TEXT).expect("a day can be written")
}

#[cfg(test)]
// Amounts in øre, written as whole kroner and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    mod statuses {
        use my_money_types::LegStatus;

        use super::super::{IN_TRANSFER, INCOME_OR_SPENDING};

        /// The statuses a list for SQL's `IN` names, each name one the
        /// ledger stores.
        fn listed(list: &str) -> Vec<LegStatus> {
            list.trim_matches(['(', ')'])
                .split(", ")
                .map(|name| {
                    LegStatus::parse(name.trim_matches('\''))
                        .unwrap_or_else(|| panic!("{name} is no status"))
                })
                .collect()
        }

        #[test]
        fn the_lists_for_sql_hold_the_statuses_the_types_name() {
            for status in LegStatus::ALL {
                assert_eq!(
                    listed(IN_TRANSFER).contains(&status),
                    status.in_transfer(),
                    "{status:?} in a transfer"
                );
                assert_eq!(
                    listed(INCOME_OR_SPENDING).contains(&status),
                    matches!(status, LegStatus::Plain | LegStatus::NotTransfer),
                    "{status:?} income or spending"
                );
            }
        }
    }

    mod may {
        use my_money_types::{LegStatus, May};

        use super::super::{LegFacts, may};

        /// An imported leg of its own, neither split nor traded.
        fn plain() -> LegFacts {
            LegFacts {
                status: LegStatus::Plain,
                from_statement: true,
                opening: false,
                traded: false,
                parts: 0,
                all_from_statements: true,
                derived: false,
            }
        }

        #[test]
        fn a_leg_of_its_own_from_a_statement_may_have_anything_but_an_undo() {
            for status in [
                LegStatus::Plain,
                LegStatus::Open,
                LegStatus::Proposed,
                LegStatus::NotTransfer,
            ] {
                assert_eq!(
                    may(&LegFacts { status, ..plain() }),
                    May {
                        category: true,
                        split: true,
                        payee: true,
                        join: true,
                        undo: false
                    },
                    "{status:?}"
                );
            }
        }

        #[test]
        fn a_leg_in_a_transfer_has_nothing_of_its_own_and_only_one_of_statements_is_undone() {
            let nothing = May::default();
            for status in [LegStatus::Matched, LegStatus::Joined] {
                assert_eq!(
                    may(&LegFacts { status, ..plain() }),
                    May {
                        undo: true,
                        ..nothing
                    }
                );
            }
            let history = LegFacts {
                status: LegStatus::History,
                from_statement: false,
                all_from_statements: false,
                ..plain()
            };
            assert_eq!(may(&history), nothing);
        }

        #[test]
        fn a_trade_and_an_opening_balance_get_no_category_and_no_parts() {
            let traded = may(&LegFacts {
                traded: true,
                ..plain()
            });
            assert_eq!(
                (traded.category, traded.split, traded.join, traded.payee),
                (false, false, false, true)
            );
            let opening = may(&LegFacts {
                opening: true,
                from_statement: false,
                ..plain()
            });
            assert_eq!(
                (opening.category, opening.split, opening.join, opening.payee),
                (false, false, false, true)
            );
        }

        #[test]
        fn a_split_leg_is_changed_as_parts_not_given_a_category() {
            let split = may(&LegFacts {
                parts: 2,
                ..plain()
            });
            assert_eq!((split.category, split.split), (false, true));
        }

        #[test]
        fn a_leg_of_the_history_of_its_own_is_categorized_but_never_joined() {
            let history = may(&LegFacts {
                from_statement: false,
                all_from_statements: false,
                ..plain()
            });
            assert_eq!(
                (history.category, history.split, history.join),
                (true, true, false)
            );
        }
    }

    use super::*;

    fn leg(id: i64, account: i64, date: &str, amount: i64) -> Leg {
        Leg {
            id,
            account,
            currency: "NOK".into(),
            date: date.into(),
            amount,
            to: None,
        }
    }

    #[test]
    fn money_out_of_one_account_and_into_another_is_one_transfer() {
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            leg(2, 20, "2025-01-18", 10_000_00),
        ];
        assert_eq!(
            match_legs(&legs, &Rates::default()),
            Matching {
                automatic: vec![(1, 2)],
                proposed: vec![],
            }
        );
    }

    #[test]
    fn two_legs_into_other_accounts_that_fit_make_proposals_not_a_transfer() {
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            leg(2, 20, "2025-01-18", 10_000_00),
            leg(3, 30, "2025-01-20", 10_000_00),
        ];
        assert_eq!(
            match_legs(&legs, &Rates::default()),
            Matching {
                automatic: vec![],
                proposed: vec![(1, 2), (1, 3)],
            }
        );
    }

    #[test]
    fn a_leg_out_fitting_one_whose_leg_in_fits_another_too_is_proposed() {
        // The leg in has two candidates, though the second leg out has
        // only it: neither is matched.
        let legs = [
            leg(1, 10, "2025-01-17", -500_00),
            leg(2, 20, "2025-01-18", 500_00),
            leg(3, 30, "2025-01-19", -500_00),
        ];
        assert_eq!(
            match_legs(&legs, &Rates::default()),
            Matching {
                automatic: vec![],
                proposed: vec![(1, 2), (3, 2)],
            }
        );
    }

    #[test]
    fn a_leg_known_to_be_a_transfer_to_an_account_fits_only_legs_there() {
        let legs = [
            Leg {
                to: Some(30),
                ..leg(1, 10, "2025-01-17", -10_000_00)
            },
            leg(2, 20, "2025-01-18", 10_000_00),
            leg(3, 30, "2025-01-20", 10_000_00),
        ];
        assert_eq!(
            match_legs(&legs, &Rates::default()),
            Matching {
                automatic: vec![(1, 3)],
                proposed: vec![],
            }
        );
    }

    #[test]
    fn legs_booked_up_to_five_days_apart_either_way_fit() {
        let legs = [
            leg(1, 10, "2025-01-30", -100_00),
            leg(2, 20, "2025-02-04", 100_00),
            leg(3, 10, "2025-03-10", -200_00),
            leg(4, 20, "2025-03-05", 200_00),
        ];
        assert_eq!(
            match_legs(&legs, &Rates::default()).automatic,
            vec![(1, 2), (3, 4)]
        );
    }

    #[test]
    fn legs_six_days_apart_do_not_fit() {
        let legs = [
            leg(1, 10, "2025-01-30", -100_00),
            leg(2, 20, "2025-02-05", 100_00),
        ];
        assert_eq!(match_legs(&legs, &Rates::default()), Matching::default());
    }

    #[test]
    fn legs_in_other_currencies_or_amounts_or_on_one_account_do_not_fit() {
        let euro = Leg {
            currency: "EUR".into(),
            ..leg(2, 20, "2025-01-17", 100_00)
        };
        let legs = [
            leg(1, 10, "2025-01-17", -100_00),
            euro,
            leg(3, 30, "2025-01-17", 100_01),
            leg(4, 10, "2025-01-17", 100_00),
        ];
        assert_eq!(match_legs(&legs, &Rates::default()), Matching::default());
    }

    fn euro(id: i64, account: i64, date: &str, amount: i64) -> Leg {
        Leg {
            currency: "EUR".into(),
            ..leg(id, account, date, amount)
        }
    }

    /// EUR at `nok_per_euro` on each of `days`.
    fn euro_at(nok_per_euro: &str, days: &[&str]) -> Rates {
        let rate = Rate::parse(nok_per_euro, 0).unwrap();
        Rates {
            known: days
                .iter()
                .map(|day| (("EUR".to_string(), day.to_string()), rate))
                .collect(),
            ..Rates::default()
        }
    }

    #[test]
    fn legs_in_two_currencies_within_3_percent_at_the_rate_of_the_day_the_money_left_are_one_transfer()
     {
        // 10,000 kroner out on the 17th, 850 euros in on the 20th: at 11.60
        // kroner a euro on the 17th that is 9,860 kroner, 1.4% less.
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            euro(2, 20, "2025-01-20", 850_00),
        ];
        let rates = euro_at("11.60", &["2025-01-17"]);
        assert_eq!(
            match_legs(&legs, &rates),
            Matching {
                automatic: vec![(1, 2)],
                proposed: vec![],
            }
        );
        // And the other way: 850 euros out, 10,000 kroner in.
        let legs = [
            euro(1, 20, "2025-01-17", -850_00),
            leg(2, 10, "2025-01-18", 10_000_00),
        ];
        assert_eq!(match_legs(&legs, &rates).automatic, vec![(1, 2)]);
    }

    #[test]
    fn legs_in_two_currencies_more_than_3_but_within_10_percent_apart_are_proposed() {
        // 850 euros at 11.00 kroner: 9,350 kroner, 6.5% less than 10,000.
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            euro(2, 20, "2025-01-17", 850_00),
        ];
        assert_eq!(
            match_legs(&legs, &euro_at("11.00", &["2025-01-17"])),
            Matching {
                automatic: vec![],
                proposed: vec![(1, 2)],
            }
        );
        // At 10.50: 8,925 kroner, 10.75% less: no transfer at all.
        assert_eq!(
            match_legs(&legs, &euro_at("10.50", &["2025-01-17"])),
            Matching::default()
        );
    }

    #[test]
    fn a_leg_with_a_close_candidate_and_another_within_10_percent_is_proposed() {
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            euro(2, 20, "2025-01-17", 850_00),
            euro(3, 30, "2025-01-18", 820_00),
        ];
        assert_eq!(
            match_legs(&legs, &euro_at("11.60", &["2025-01-17"])),
            Matching {
                automatic: vec![],
                proposed: vec![(1, 2), (1, 3)],
            }
        );
    }

    #[test]
    fn legs_in_two_currencies_without_the_rate_of_the_day_do_not_fit() {
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            euro(2, 20, "2025-01-20", 850_00),
        ];
        // The rate of the day the money came in is not the one.
        let rates = euro_at("11.60", &["2025-01-20"]);
        assert_eq!(match_legs(&legs, &rates), Matching::default());
    }

    #[test]
    fn a_leg_waiting_for_a_rate_is_not_matched_in_its_own_currency_either() {
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            leg(2, 30, "2025-01-17", 10_000_00),
            euro(3, 20, "2025-01-18", 850_00),
        ];
        let rates = Rates {
            missing: [("EUR".to_string(), "2025-01-17".to_string())].into(),
            ..Rates::default()
        };
        assert_eq!(match_legs(&legs, &rates), Matching::default());
    }

    #[test]
    fn the_rates_needed_are_those_of_the_day_each_leg_out_left_for_legs_in_another_currency() {
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            euro(2, 20, "2025-01-20", 850_00),
            euro(3, 20, "2025-02-03", -100_00),
            leg(4, 10, "2025-02-05", 1_000_00),
            // Too far apart, on the same account, or in one currency.
            euro(5, 20, "2025-03-01", 100_00),
            euro(6, 20, "2025-01-18", -5_00),
            leg(7, 20, "2025-01-18", 3_00),
        ];
        assert_eq!(
            rates_needed(&legs),
            [
                ("EUR".to_string(), "2025-01-17".to_string()),
                ("EUR".to_string(), "2025-02-03".to_string()),
            ]
            .into_iter()
            .collect()
        );
    }

    /// Through the app, with statements uploaded.
    mod in_the_ledger {
        use axum::http::StatusCode;
        use my_money_types::{
            AccountNumber, Categorized, OtherSide, READ_AGAIN_PATH, REVIEW_PATH, Review,
            TransactionPage, TransactionRow, account_number_path, transactions_path,
        };

        use std::sync::Arc;

        use my_money_types::{THINGS_TO_DO_PATH, ThingToDo, ThingsToDo};

        use crate::exchange_rate::{ExchangeRates, tests::Bank};
        use crate::history::History;
        use crate::kmymoney_pairs::{Pair, PairSplit};
        use crate::test_app::{self, App, changed_all, sample};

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

        /// The savings account's statement of 2025, with 10,000 kroner
        /// coming in, booked on `date` (`DD.MM.YY`): on 18 January it fits
        /// the current account's 10,000 going out on the 17th.
        fn savings_with(date: &str) -> Vec<u8> {
            changed_all(
                "dnb-sparekonto",
                &[
                    ("22.07.25  22.07.25", &format!("{date}  {date}")),
                    ("170.000,00", " 10.000,00"),
                    // So that it still adds up.
                    ("120.000,00", " 20.000,00"),
                    ("152.250,00", " 92.250,00"),
                ],
            )
        }

        async fn account_id(app: &App, name: &str) -> i64 {
            sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
                .bind(name)
                .fetch_one(app.ledger.pool())
                .await
                .unwrap()
        }

        async fn row(app: &App, name: &str, amount: i64) -> TransactionRow {
            let id = account_id(app, name).await;
            let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
            page.rows
                .into_iter()
                .find(|row| row.amount == amount)
                .expect("a row of the amount")
        }

        async fn reviewed_amounts(app: &App) -> Vec<i64> {
            let review: Review = test_app::get_json(app, REVIEW_PATH).await;
            review
                .groups
                .iter()
                .flat_map(|group| group.rows.iter().map(|row| row.amount))
                .collect()
        }

        #[tokio::test]
        async fn money_out_of_one_account_into_another_is_one_automatic_transfer() {
            let app = app().await;
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings_with("18.01.25")),
                ],
            )
            .await;

            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert_eq!(
                out.transfer,
                Some(OtherSide {
                    account_id: account_id(&app, "DNB Sparekonto").await,
                    account_name: "DNB Sparekonto".into(),
                    row_id: into.id,
                    amount: 10_000_00,
                    currency: "NOK".into(),
                    automatic: true,
                })
            );
            assert_eq!(
                into.transfer.as_ref().map(|other| other.row_id),
                Some(out.id)
            );
            assert!(into.transfer.as_ref().unwrap().automatic);
            // Each leg on the day its statement booked it.
            assert_eq!(out.date, "2025-01-17");
            assert_eq!(into.date, "2025-01-18");
            for leg in [&out, &into] {
                assert_eq!(leg.payee, None);
                assert_eq!(leg.category, Categorized::None);
            }
            let reviewed = reviewed_amounts(&app).await;
            assert!(!reviewed.contains(&-10_000_00));
            assert!(!reviewed.contains(&10_000_00));
        }

        /// Sets the number of the account `name`: a statement of the
        /// number it had goes with it, one of the number it gets comes.
        async fn set_number(app: &App, name: &str, number: &str) {
            let id = account_id(app, name).await;
            let number = AccountNumber {
                number: Some(number.into()),
                iban: None,
            };
            let response = test_app::request(
                app,
                "PUT",
                &account_number_path(id),
                Some(&serde_json::to_value(number).unwrap()),
            )
            .await;
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
        }

        #[tokio::test]
        async fn a_transfer_whose_leg_leaves_the_ledger_is_taken_apart_and_matched_again_when_it_comes_back()
         {
            let app = app().await;
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings_with("18.01.25")),
                ],
            )
            .await;

            // The current account's statement leaves the ledger: the leg
            // that came in is a transaction of its own again, on its day,
            // with a payee.
            set_number(&app, "DNB brukskonto", "1234.56.00000").await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert_eq!(into.transfer, None);
            assert_eq!(into.date, "2025-01-18");
            assert!(into.payee.is_some());

            // It comes back: matched again.
            set_number(&app, "DNB brukskonto", "1234.56.78903").await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert!(into.transfer.as_ref().unwrap().automatic);
            assert_eq!(into.payee, None);

            // The savings account's leaves: the leg that went out is alone.
            set_number(&app, "DNB Sparekonto", "1234.60.00000").await;
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            assert_eq!(out.transfer, None);
            assert_eq!(out.date, "2025-01-17");
            assert!(out.payee.is_some());
            assert!(reviewed_amounts(&app).await.contains(&-10_000_00));
        }

        #[tokio::test]
        async fn a_transfer_another_leg_fits_too_is_taken_apart_and_both_are_proposed() {
            let app = app().await;
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings_with("18.01.25")),
                ],
            )
            .await;
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            assert!(out.transfer.is_some());

            // Another savings account's statement, with 10,000 kroner coming
            // in on the 19th: it fits as well.
            let pluss = changed_all(
                "dnb-savings",
                &[
                    ("31.03.25  01.04.25", "19.01.25  19.01.25"),
                    ("50.000,00", "10.000,00"),
                    ("152.250,00", "112.250,00"),
                ],
            );
            test_app::upload(&app, &[("pluss.pdf", &pluss)]).await;

            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            let other = row(&app, "DNB Sparekonto Pluss", 10_000_00).await;
            for leg in [&out, &into, &other] {
                assert_eq!(leg.transfer, None);
                assert!(leg.payee.is_some());
            }
            assert_eq!(out.date, "2025-01-17");
            assert_eq!(into.date, "2025-01-18");
            // To confirm or reject, not to categorize (US-47).
            assert!(!reviewed_amounts(&app).await.contains(&-10_000_00));

            let mut tx = app.ledger.pool().acquire().await.unwrap();
            let mut expected = vec![(out.id, into.id), (out.id, other.id)];
            expected.sort();
            assert_eq!(super::super::proposed(&mut tx).await.unwrap(), expected);
        }

        #[tokio::test]
        async fn statements_read_again_keep_the_transfer_and_each_legs_date() {
            let app = app().await;
            let savings = savings_with("18.01.25");
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings),
                ],
            )
            .await;

            // As if an older importer had read both (US-28).
            for of in [sample("dnb-current"), savings] {
                sqlx::query("UPDATE statement_import SET importer = 'dnb-0' WHERE document_id = ?")
                    .bind(test_app::id_of(&app, &of).await)
                    .execute(app.ledger.pool())
                    .await
                    .unwrap();
            }
            let response = test_app::request(&app, "POST", READ_AGAIN_PATH, None).await;
            assert_eq!(response.status(), StatusCode::OK);

            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert_eq!(out.transfer.unwrap().row_id, into.id);
            assert_eq!(into.transfer.unwrap().row_id, out.id);
            assert_eq!(out.date, "2025-01-17");
            assert_eq!(into.date, "2025-01-18");
        }

        #[tokio::test]
        async fn a_leg_kmymoney_categorized_is_taken_out_of_its_transfer_with_the_category() {
            let app = app().await;
            sqlx::query("INSERT INTO category (name_de, name_no) VALUES ('Zinsen', 'Renter')")
                .execute(app.ledger.pool())
                .await
                .unwrap();
            let savings = savings_with("18.01.25");
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings),
                ],
            )
            .await;
            assert!(
                row(&app, "DNB Sparekonto", 10_000_00)
                    .await
                    .transfer
                    .is_some()
            );

            // KMyMoney had the money coming in as income (US-29).
            let read = crate::import::read(&savings).unwrap().result.unwrap();
            let printed = read
                .transactions
                .iter()
                .find(|printed| printed.amount == 10_000_00)
                .unwrap();
            test_app::send_pairs(
                &app,
                vec![Pair {
                    account: "DNB Sparekonto".into(),
                    bank: "DNB".into(),
                    date: printed.booking_date.clone(),
                    amount: 10_000_00,
                    statement_text: printed.statement_text.clone(),
                    payee: None,
                    splits: vec![PairSplit {
                        category: "Zinsen".into(),
                        amount: 10_000_00,
                        currency: "NOK".into(),
                    }],
                    take_over: true,
                }],
            )
            .await;

            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert_eq!(into.transfer, None);
            assert_eq!(into.date, "2025-01-18");
            assert_eq!(
                into.category,
                Categorized::One {
                    name: "Zinsen".into()
                }
            );
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            assert_eq!(out.transfer, None);
            assert_eq!(out.category, Categorized::None);
        }

        /// The owner's accounts, the N26 account in euros, over Norges Bank
        /// as `bank`.
        async fn app_in_two_currencies(bank: &Arc<Bank>) -> App {
            let mut accounts = test_app::accounts();
            for account in &mut accounts {
                if account.name == "N26 Konto" {
                    account.currency = "EUR".into();
                }
            }
            test_app::app_with_rates(
                &History {
                    accounts,
                    ..History::default()
                },
                ExchangeRates::new(bank.clone()),
            )
            .await
        }

        /// Norges Bank, publishing `nok_per_euro` on every day of January
        /// 2025.
        fn bank_at(nok_per_euro: &'static str) -> Arc<Bank> {
            let bank = Arc::new(Bank::default());
            let mut day = time::macros::date!(2025 - 01 - 01);
            while day.month() == time::Month::January {
                bank.publish("EUR", day, nok_per_euro);
                day = day.next_day().unwrap();
            }
            bank
        }

        /// The current account's statement, with 10,000 kroner going out on
        /// 17 January, and N26's, with 1,500 euros coming in on the 13th.
        async fn upload_both(app: &App) {
            test_app::upload(
                app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("n26.pdf", &sample("n26")),
                ],
            )
            .await;
        }

        #[tokio::test]
        async fn kroner_out_and_euros_in_within_3_percent_at_the_days_rate_are_one_automatic_transfer()
         {
            // 1,500 euros at 6.70 kroner are 10,050 kroner: 0.5% more.
            let app = app_in_two_currencies(&bank_at("6.70")).await;
            upload_both(&app).await;

            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "N26 Konto", 1_500_00).await;
            assert_eq!(
                out.transfer,
                Some(OtherSide {
                    account_id: account_id(&app, "N26 Konto").await,
                    account_name: "N26 Konto".into(),
                    row_id: into.id,
                    amount: 1_500_00,
                    currency: "EUR".into(),
                    automatic: true,
                })
            );
            assert_eq!(into.transfer.unwrap().row_id, out.id);
            assert_eq!(into.date, "2025-01-13");
            let reviewed = reviewed_amounts(&app).await;
            assert!(!reviewed.contains(&-10_000_00));
            assert!(!reviewed.contains(&1_500_00));
        }

        #[tokio::test]
        async fn kroner_out_and_euros_in_more_than_3_percent_apart_are_proposed() {
            // At 7.10 kroner: 10,650 kroner, 6.5% more.
            let app = app_in_two_currencies(&bank_at("7.10")).await;
            upload_both(&app).await;

            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "N26 Konto", 1_500_00).await;
            assert_eq!(out.transfer, None);
            assert_eq!(into.transfer, None);
            let mut tx = app.ledger.pool().acquire().await.unwrap();
            assert_eq!(
                super::super::proposed(&mut tx).await.unwrap(),
                vec![(out.id, into.id)]
            );
        }

        async fn things_to_do(app: &App) -> Vec<ThingToDo> {
            let things: ThingsToDo = test_app::get_json(app, THINGS_TO_DO_PATH).await;
            things.lines
        }

        #[tokio::test]
        async fn without_a_connection_a_transfer_matched_with_a_kept_rate_stays() {
            let bank = bank_at("6.70");
            let app = app_in_two_currencies(&bank).await;
            upload_both(&app).await;
            assert!(
                row(&app, "DNB brukskonto", -10_000_00)
                    .await
                    .transfer
                    .is_some()
            );

            // A later rate is needed and cannot be fetched: N26 has 500
            // euros going out on 24 January, after the current account's
            // last leg in on the 29th.
            bank.reachable(false);
            sqlx::query("DELETE FROM exchange_rate WHERE day >= '2025-01-24'")
                .execute(app.ledger.pool())
                .await
                .unwrap();
            app.ledger.change(async |_| Ok(())).await.unwrap();

            assert!(
                row(&app, "DNB brukskonto", -10_000_00)
                    .await
                    .transfer
                    .is_some()
            );
            assert!(
                things_to_do(&app)
                    .await
                    .contains(&ThingToDo::NoExchangeRate)
            );
        }

        #[tokio::test]
        async fn without_a_connection_the_things_to_do_say_so_and_the_next_change_matches() {
            let bank = bank_at("6.70");
            bank.reachable(false);
            let app = app_in_two_currencies(&bank).await;
            upload_both(&app).await;

            assert_eq!(row(&app, "DNB brukskonto", -10_000_00).await.transfer, None);
            assert!(
                things_to_do(&app)
                    .await
                    .contains(&ThingToDo::NoExchangeRate)
            );
            let asked = bank.requests();

            bank.reachable(true);
            app.ledger.change(async |_| Ok(())).await.unwrap();
            assert!(
                row(&app, "DNB brukskonto", -10_000_00)
                    .await
                    .transfer
                    .is_some()
            );
            assert!(
                !things_to_do(&app)
                    .await
                    .contains(&ThingToDo::NoExchangeRate)
            );
            assert!(
                asked <= 1,
                "Norges Bank was asked again after it could not be reached"
            );
        }
    }
}
