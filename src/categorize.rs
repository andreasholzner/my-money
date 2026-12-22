//! The categorization (ADR-0011): what the app works out itself to sort each
//! transaction, its payee, whether it is a transfer and its category, brought
//! in step with the ledger at the end of each change ([`catch_up`]), so a
//! change by the owner counts at once.
//!
//! Its last pass is categorizing automatically (US-38) and proposing a
//! category (US-39): an imported transaction whose payee has always had one
//! category, in the transaction's direction, gets that category, marked as
//! automatic; one whose payee had several, or had it only once, gets the
//! category used most often proposed, marked as such.

use std::collections::HashMap;

use my_money_types::Guess;
use sqlx::SqliteConnection;

use crate::kmymoney_pairs::KMYMONEY_ORIGIN;
use crate::ledger::Changing;
use crate::payee::key;
use crate::transfer::IN_TRANSFER;

/// A split's `origin` when its category was set automatically.
pub const AUTOMATIC_ORIGIN: &str = "automatic";
/// A split's `origin` when its category is only proposed.
pub const PROPOSED_ORIGIN: &str = "proposed";

/// How the app came to a split of this `origin`, if it did.
pub fn guess(origin: &str) -> Option<Guess> {
    match origin {
        AUTOMATIC_ORIGIN => Some(Guess::Automatic),
        PROPOSED_ORIGIN => Some(Guess::Proposed),
        _ => None,
    }
}

fn origin(guess: Guess) -> &'static str {
    match guess {
        Guess::Automatic => AUTOMATIC_ORIGIN,
        Guess::Proposed => PROPOSED_ORIGIN,
    }
}

/// How many earlier transactions in one direction a payee needs, at least, all of one
/// category, for its next one to get that category.
const ENOUGH: usize = 2;

/// Money out or money in: a payee's categories are told apart by it, as a
/// shop's refund is not a purchase.
type Out = bool;

/// One of a payee's earlier transactions: its date, and its category, or
/// none if split into several categories.
type Dated = (String, Option<i64>);

/// What a payee's earlier transactions in one direction had.
type Earlier = HashMap<(i64, Out), Vec<Dated>>;

/// Brings the categorization in step with the ledger, at the end of each
/// change, after the import (ADR-0011): worked out anew from all of the
/// ledger, so if this fails, the next change works it out. Where the owner
/// set a payee, a transfer or a category, the app's gives way.
///
/// The exchange rates transfers between currencies need (US-46) are fetched
/// first, before the change to the transactions begins, as they are kept
/// apart. Then, in one transaction:
///
/// 1. the payees ([`crate::payee::derive`], US-35), as a payee the owner set
///    to be a transfer makes its transactions transfers (US-47);
/// 2. the transfers ([`crate::transfer::match_transfers`], US-44), which
///    give a transfer they take apart its payees again themselves, as a
///    leg's payee may make it a transfer once more;
/// 3. the payees again, as the legs of a transfer matched have none, and
///    those of one taken apart need theirs;
/// 4. the categories ([`categorize`]), last, as a transfer gets none and a
///    category follows the payee.
pub(crate) async fn catch_up(ledger: &Changing<'_>) -> anyhow::Result<()> {
    let rates = crate::transfer::rates(ledger).await?;
    let mut tx = ledger.pool().begin().await?;
    crate::payee::derive(&mut tx).await?;
    crate::transfer::match_transfers(&mut tx, &rates).await?;
    crate::payee::derive(&mut tx).await?;
    categorize(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Gives every imported transaction the owner has not categorized, nor
/// KMyMoney (US-29), the category its earlier transactions in the same
/// direction lead to ([`lead_to`]). The earlier transactions are the
/// history, those categorized since by the owner or taken over from
/// KMyMoney, and KMyMoney's pairs (US-29) of transactions neither the
/// history nor the ledger has. Transfers, intermediaries without a named
/// party (US-36) and split transactions get none; a category guessed
/// before that no longer follows is taken away.
async fn categorize(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    let earlier = earlier(tx).await?;

    // Transactions read from a statement, neither in a transfer nor a
    // trade, nor an open or proposed transfer, with a payee that is no
    // intermediary, and none but a guessed category if any.
    let uncategorized: Vec<(i64, i64, String, i64)> = sqlx::query_as(
        "SELECT leg.txn_id, leg.amount, account.currency, txn.payee_id \
         FROM leg JOIN txn ON txn.id = leg.txn_id \
              JOIN account ON account.id = leg.account_id \
              JOIN payee ON payee.id = txn.payee_id \
         WHERE leg.source = 'statement' AND payee.intermediary = 0 \
           AND leg.status IN ('plain', 'not_transfer') \
           AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id) \
           AND NOT EXISTS (SELECT 1 FROM split WHERE split.txn_id = txn.id \
                           AND (split.origin IS NULL OR split.origin NOT IN (?, ?)))",
    )
    .bind(AUTOMATIC_ORIGIN)
    .bind(PROPOSED_ORIGIN)
    .fetch_all(&mut *tx)
    .await?;
    let mut guessed: HashMap<i64, (i64, Guess)> =
        sqlx::query_as("SELECT txn_id, category_id, origin FROM split WHERE origin IN (?, ?)")
            .bind(AUTOMATIC_ORIGIN)
            .bind(PROPOSED_ORIGIN)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .filter_map(|(txn_id, category, origin): (i64, i64, String)| {
                Some((txn_id, (category, guess(&origin)?)))
            })
            .collect();

    for (txn_id, amount, currency, payee) in uncategorized {
        let guess = (amount != 0)
            .then(|| earlier.get(&(payee, amount < 0)))
            .flatten()
            .and_then(|categories| lead_to(categories));
        let had = guessed.remove(&txn_id);
        if had == guess {
            continue;
        }
        forget(tx, txn_id).await?;
        if let Some((category, guess)) = guess {
            sqlx::query(
                "INSERT INTO split (txn_id, category_id, amount, currency, origin) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(txn_id)
            .bind(category)
            .bind(amount)
            .bind(&currency)
            .bind(origin(guess))
            .execute(&mut *tx)
            .await?;
        }
    }
    // Those left are no longer open to it: categorized otherwise, or no
    // longer of a payee that may have one.
    for txn_id in guessed.into_keys() {
        forget(tx, txn_id).await?;
    }
    Ok(())
}

/// Takes away the category guessed for a transaction.
async fn forget(tx: &mut SqliteConnection, txn_id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM split WHERE txn_id = ? AND origin IN (?, ?)")
        .bind(txn_id)
        .bind(AUTOMATIC_ORIGIN)
        .bind(PROPOSED_ORIGIN)
        .execute(&mut *tx)
        .await?;
    Ok(())
}

/// The category a payee's earlier transactions lead to: automatically the
/// one all of them had, if there are [`ENOUGH`] (US-38); else proposed the
/// one most of them had, the one had last on a tie (US-39). A transaction
/// split into several categories counts for none of them.
fn lead_to(earlier: &[Dated]) -> Option<(i64, Guess)> {
    let first = earlier.first()?.1;
    if earlier.len() >= ENOUGH
        && let Some(first) = first
        && earlier.iter().all(|(_, c)| *c == Some(first))
    {
        return Some((first, Guess::Automatic));
    }
    // Per category: how often, and the last day.
    let mut used: HashMap<i64, (usize, &str)> = HashMap::new();
    for (date, category) in earlier {
        if let Some(category) = category {
            let (times, last) = used.entry(*category).or_insert((0, date));
            *times += 1;
            *last = (*last).max(date.as_str());
        }
    }
    used.into_iter()
        .max_by(|(a, used_a), (b, used_b)| used_a.cmp(used_b).then(b.cmp(a)))
        .map(|(category, _)| (category, Guess::Proposed))
}

/// The categories of each payee's earlier transactions, by direction.
async fn earlier(tx: &mut SqliteConnection) -> sqlx::Result<Earlier> {
    let mut earlier = Earlier::new();
    // The history and what is categorized since, other than guessed:
    // transactions of one leg, a transfer having no category.
    let categorized: Vec<(i64, String, i64, i64, i64)> = sqlx::query_as(&format!(
        "SELECT txn.payee_id, txn.date, leg.amount, min(split.category_id), \
                count(DISTINCT split.category_id) \
         FROM txn JOIN leg ON leg.txn_id = txn.id JOIN split ON split.txn_id = txn.id \
         WHERE txn.payee_id IS NOT NULL \
           AND (split.origin IS NULL OR split.origin = ?) \
           AND leg.status NOT IN {IN_TRANSFER} \
         GROUP BY txn.id",
    ))
    .bind(KMYMONEY_ORIGIN)
    .fetch_all(&mut *tx)
    .await?;
    for (payee, date, amount, category, categories) in categorized {
        if amount != 0 {
            let category = (categories == 1).then_some(category);
            earlier
                .entry((payee, amount < 0))
                .or_default()
                .push((date, category));
        }
    }

    // KMyMoney's pairs of the days after the history, of a transaction not
    // imported: those before are the history's own transactions, and those
    // imported have KMyMoney's category taken over.
    let payees = crate::payee::by_key(tx).await?;
    let pairs: Vec<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT pair.payee, pair.date, pair.amount, pair.category_id FROM kmymoney_pair AS pair \
         WHERE pair.payee IS NOT NULL AND pair.category_id IS NOT NULL AND pair.date > ? \
           AND NOT EXISTS (SELECT 1 FROM leg JOIN txn ON txn.id = leg.txn_id \
                           WHERE leg.source = 'statement' \
                             AND leg.account_id = pair.account_id \
                             AND coalesce(leg.date, txn.date) = pair.date \
                             AND leg.amount = pair.amount \
                             AND leg.statement_text = pair.statement_text)",
    )
    .bind(crate::history::LAST_DAY)
    .fetch_all(&mut *tx)
    .await?;
    for (payee, date, amount, category) in pairs {
        if let Some(&payee) = payees.get(&key(&payee))
            && amount != 0
        {
            earlier
                .entry((payee, amount < 0))
                .or_default()
                .push((date, Some(category)));
        }
    }
    Ok(earlier)
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::http::StatusCode;
    use my_money_types::{
        Categorized, Guess, TransactionPage, TransactionRow, payee_path, transactions_path,
    };

    use crate::kmymoney_pairs::{Pair, PairSplit};

    use crate::history::{Category, History, Leg, Split, Transaction};
    use crate::test_app::{self, App, sample};

    /// The categories of the tests, by their position.
    const STROM: usize = 0;
    const TELEFON: usize = 1;
    const LEBENSMITTEL: usize = 2;

    fn categories() -> Vec<Category> {
        ["Strom", "Telefon", "Lebensmittel"]
            .into_iter()
            .map(|name| Category {
                name_de: name.into(),
                name_no: format!("{name} (no)"),
                parent: None,
            })
            .collect()
    }

    /// A transaction of the history on the DNB current account: to or from
    /// `payee`, of `amount`, in `categories`, each part of the same amount.
    fn earlier(date: &str, payee: &str, amount: i64, categories: &[usize]) -> Transaction {
        Transaction {
            date: date.into(),
            payee: Some(payee.into()),
            legs: vec![Leg {
                account: 0,
                amount,
                statement_text: None,
            }],
            splits: categories
                .iter()
                .map(|&category| Split {
                    category,
                    amount,
                    currency: "NOK".into(),
                })
                .collect(),
            trades: Vec::new(),
        }
    }

    /// The owner's accounts with `transactions` as history, and the DNB
    /// current account's statement of January 2025 imported.
    async fn app(transactions: Vec<Transaction>) -> App {
        let app = test_app::app(&History {
            accounts: test_app::accounts(),
            categories: categories(),
            transactions,
            ..History::default()
        })
        .await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        app
    }

    /// The imported row of `amount` on the DNB current account.
    async fn imported(app: &App, amount: i64) -> TransactionRow {
        let id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = 'DNB brukskonto'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
        page.rows
            .into_iter()
            .find(|row| row.amount == amount && row.date.as_str() > crate::history::LAST_DAY)
            .expect("an imported row of the amount")
    }

    /// The row's category, and how the app came to it.
    async fn category(app: &App, amount: i64) -> (Categorized, Option<Guess>) {
        let row = imported(app, amount).await;
        (row.category, row.category_guess)
    }

    const AUTOMATIC: Option<Guess> = Some(Guess::Automatic);
    const PROPOSED: Option<Guess> = Some(Guess::Proposed);
    const NONE: (Categorized, Option<Guess>) = (Categorized::None, None);

    fn one(name: &str) -> Categorized {
        Categorized::One { name: name.into() }
    }

    #[tokio::test]
    async fn a_payee_with_two_earlier_transactions_of_one_category_gives_it_marked_automatic() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -390_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[STROM]),
            // One earlier transaction alone is not enough: it is only
            // proposed (US-39).
            earlier("2024-11-30", "Jula Tromsø AS", -99_00, &[LEBENSMITTEL]),
        ])
        .await;

        assert_eq!(category(&app, -472_91).await, (one("Strom"), AUTOMATIC));
        assert_eq!(
            category(&app, -209_70).await,
            (one("Lebensmittel"), PROPOSED)
        );
    }

    #[tokio::test]
    async fn only_the_earlier_transactions_in_the_same_direction_count() {
        let app = app(vec![
            earlier("2024-10-10", "Telenor Norge AS", -898_00, &[TELEFON]),
            earlier("2024-11-10", "Telenor Norge AS", -898_00, &[TELEFON]),
        ])
        .await;

        assert_eq!(category(&app, -898_00).await, (one("Telefon"), AUTOMATIC));
        // The refund: money in, which the payee never had.
        assert_eq!(category(&app, 898_00).await, NONE);
    }

    #[tokio::test]
    async fn a_payee_with_more_than_one_category_or_a_split_gets_none_automatically() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -390_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[TELEFON]),
            earlier(
                "2024-11-30",
                "Jula Tromsø AS",
                -99_00,
                &[STROM, LEBENSMITTEL],
            ),
            earlier(
                "2024-12-30",
                "Jula Tromsø AS",
                -99_00,
                &[STROM, LEBENSMITTEL],
            ),
        ])
        .await;

        assert_eq!(category(&app, -472_91).await.1, PROPOSED);
        // Splits alone propose nothing.
        assert_eq!(category(&app, -209_70).await, NONE);
    }

    #[tokio::test]
    async fn a_split_whose_parts_are_all_of_one_category_counts_as_that_category() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -390_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[STROM, STROM]),
        ])
        .await;

        assert_eq!(category(&app, -472_91).await, (one("Strom"), AUTOMATIC));
    }

    /// A pair of the DNB current account, as the check sends it (US-29).
    fn pair(date: &str, amount: i64, text: &str, payee: &str, category: &str) -> Pair {
        Pair {
            account: "DNB brukskonto".into(),
            bank: "DNB".into(),
            date: date.into(),
            amount,
            statement_text: text.into(),
            payee: Some(payee.into()),
            splits: vec![PairSplit {
                category: category.into(),
                amount,
                currency: "NOK".into(),
            }],
            take_over: date > crate::history::LAST_DAY,
        }
    }

    #[tokio::test]
    async fn kmymoneys_pairs_count_once_each_kmymoney_transaction() {
        let app = app(vec![earlier(
            "2024-11-29",
            "Ishavskraft AS",
            -410_00,
            &[STROM],
        )])
        .await;

        // The history's transaction again: it counts once.
        let november = pair(
            "2024-11-29",
            -410_00,
            "Giro\nIshavskraft AS",
            "Ishavskraft AS",
            "Strom",
        );
        test_app::send_pairs(&app, vec![november.clone()]).await;
        assert_eq!(category(&app, -472_91).await, (one("Strom"), PROPOSED));

        // One of February, whose statement is not imported: a second one.
        let february = pair(
            "2025-02-28",
            -450_00,
            "Giro\nIshavskraft AS",
            "Ishavskraft AS",
            "Strom",
        );
        test_app::send_pairs(&app, vec![november, february]).await;
        assert_eq!(category(&app, -472_91).await, (one("Strom"), AUTOMATIC));
    }

    #[tokio::test]
    async fn kmymoneys_category_taken_over_replaces_the_automatic_one() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -390_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[STROM]),
        ])
        .await;
        let read = crate::import::read(&sample("dnb-current"))
            .unwrap()
            .result
            .unwrap();
        let printed = read
            .transactions
            .iter()
            .find(|t| t.amount == -472_91)
            .unwrap();

        let mut january = pair(
            &printed.booking_date,
            -472_91,
            &printed.statement_text,
            "Ishavskraft AS",
            "Lebensmittel",
        );
        january.take_over = true;
        test_app::send_pairs(&app, vec![january]).await;

        let row = imported(&app, -472_91).await;
        assert_eq!(row.category, one("Lebensmittel"));
        assert!(row.category_from_kmymoney);
        assert_eq!(row.category_guess, None);
        assert_eq!(row.splits.len(), 1);
    }

    #[tokio::test]
    async fn a_category_taken_over_from_kmymoney_counts_as_an_earlier_one() {
        let app = app(vec![earlier(
            "2024-11-29",
            "Ishavskraft AS",
            -410_00,
            &[STROM],
        )])
        .await;
        // Jula's payment, set by hand to the same payee (US-36), with
        // KMyMoney's category taken over.
        let jula = imported(&app, -209_70).await;
        let response = test_app::request(
            &app,
            "PUT",
            &payee_path(jula.id),
            Some(&serde_json::json!({ "name": "Ishavskraft AS" })),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let mut january = pair(
            "2025-01-30",
            -209_70,
            jula.statement_text.as_deref().unwrap(),
            "Jula",
            "Strom",
        );
        january.take_over = true;
        test_app::send_pairs(&app, vec![january]).await;
        assert!(imported(&app, -209_70).await.category_from_kmymoney);

        assert_eq!(category(&app, -472_91).await, (one("Strom"), AUTOMATIC));
    }

    #[tokio::test]
    async fn a_change_by_the_owner_counts_at_once() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -390_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[STROM]),
            earlier("2024-10-10", "Telenor Norge AS", -898_00, &[TELEFON]),
            earlier("2024-11-10", "Telenor Norge AS", -898_00, &[TELEFON]),
        ])
        .await;

        // The owner changes an earlier transaction's category, and sets one
        // on an imported transaction, as the controls to do so will (US-41).
        sqlx::query(
            "UPDATE split SET category_id = (SELECT id FROM category WHERE name_de = 'Telefon') \
             WHERE amount = -41000",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap();
        sqlx::query(
            "DELETE FROM split WHERE txn_id = (SELECT txn_id FROM leg \
                                               WHERE amount = -89800 AND document_id IS NOT NULL)",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO split (txn_id, category_id, amount, currency) \
             SELECT txn_id, (SELECT id FROM category WHERE name_de = 'Lebensmittel'), -89800, 'NOK' \
             FROM leg WHERE amount = -89800 AND document_id IS NOT NULL",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap();
        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(category(&app, -472_91).await.1, PROPOSED);
        assert_eq!(category(&app, -898_00).await, (one("Lebensmittel"), None));
    }

    #[tokio::test]
    async fn an_intermediary_without_a_named_party_gets_none() {
        let app = test_app::app(&History {
            accounts: test_app::accounts(),
            categories: categories(),
            transactions: vec![
                earlier("2024-10-31", "Vipps", -40_00, &[LEBENSMITTEL]),
                earlier("2024-11-29", "Vipps", -45_00, &[LEBENSMITTEL]),
            ],
            ..History::default()
        })
        .await;

        test_app::upload(
            &app,
            &[(
                "januar.pdf",
                &test_app::changed("dnb-current", "Vipps:troms Billett", "Vipps              "),
            )],
        )
        .await;

        let row = imported(&app, -43_00).await;
        assert!(row.payee_intermediary);
        assert_eq!(row.category, Categorized::None);
    }

    #[tokio::test]
    async fn a_payee_with_more_than_one_category_gets_the_one_used_most_often_proposed() {
        let app = app(vec![
            earlier("2024-09-30", "Ishavskraft AS", -380_00, &[STROM]),
            earlier("2024-10-31", "Ishavskraft AS", -390_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[TELEFON]),
            // A split counts for none of its categories.
            earlier(
                "2024-12-30",
                "Ishavskraft AS",
                -99_00,
                &[TELEFON, TELEFON, LEBENSMITTEL],
            ),
        ])
        .await;

        assert_eq!(category(&app, -472_91).await, (one("Strom"), PROPOSED));
    }

    #[tokio::test]
    async fn on_a_tie_the_category_used_last_is_proposed() {
        let app = app(vec![
            earlier("2024-12-30", "Ishavskraft AS", -390_00, &[STROM]),
            earlier("2024-10-31", "Ishavskraft AS", -390_00, &[TELEFON]),
            earlier("2024-09-30", "Ishavskraft AS", -380_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[TELEFON]),
            earlier("2024-11-10", "Telenor Norge AS", -898_00, &[LEBENSMITTEL]),
            earlier("2024-10-10", "Telenor Norge AS", -898_00, &[TELEFON]),
        ])
        .await;

        assert_eq!(category(&app, -472_91).await, (one("Strom"), PROPOSED));
        assert_eq!(
            category(&app, -898_00).await,
            (one("Lebensmittel"), PROPOSED)
        );
    }

    #[tokio::test]
    async fn a_new_payee_gets_no_proposal() {
        let app = app(vec![earlier(
            "2024-11-29",
            "Ishavskraft AS",
            -410_00,
            &[STROM],
        )])
        .await;

        assert_eq!(category(&app, -472_91).await, (one("Strom"), PROPOSED));
        assert_eq!(category(&app, -209_70).await, NONE);
    }

    #[tokio::test]
    async fn an_intermediary_without_a_named_party_gets_no_proposal() {
        let app = test_app::app(&History {
            accounts: test_app::accounts(),
            categories: categories(),
            transactions: vec![earlier("2024-10-31", "Vipps", -40_00, &[LEBENSMITTEL])],
            ..History::default()
        })
        .await;

        test_app::upload(
            &app,
            &[(
                "januar.pdf",
                &test_app::changed("dnb-current", "Vipps:troms Billett", "Vipps              "),
            )],
        )
        .await;

        let row = imported(&app, -43_00).await;
        assert!(row.payee_intermediary);
        assert_eq!((row.category, row.category_guess), NONE);
    }

    #[tokio::test]
    async fn a_proposal_goes_once_the_payee_always_had_one_category() {
        let app = app(vec![earlier(
            "2024-11-29",
            "Ishavskraft AS",
            -410_00,
            &[STROM],
        )])
        .await;
        assert_eq!(category(&app, -472_91).await, (one("Strom"), PROPOSED));

        // A second earlier one alike, as KMyMoney's pair of a month not
        // imported brings.
        test_app::send_pairs(
            &app,
            vec![pair(
                "2025-02-28",
                -450_00,
                "Giro\nIshavskraft AS",
                "Ishavskraft AS",
                "Strom",
            )],
        )
        .await;
        assert_eq!(category(&app, -472_91).await, (one("Strom"), AUTOMATIC));
    }

    /// The order of the categorization's passes (ADR-0011), each for its
    /// reason: what the owner set takes effect in the change that brings a
    /// leg, not only in the next.
    mod order {
        use axum::http::StatusCode;
        use my_money_types::{
            AccountNumber, TransactionPage, TransactionRow, account_number_path, transactions_path,
            transfer_to_path,
        };

        use crate::history::History;
        use crate::test_app::{self, App, sample};

        /// The payee going out on the current account (10,000 kroner) and
        /// on the savings account (3,120.45).
        const BETWEEN_OWN: &str = "Overføring Mellom Egne Konti";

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

        /// The owner sets the row `row_id` to be a transfer to the account
        /// `to` (US-47), which the payee's next ones in its direction follow.
        async fn set_transfer_to(app: &App, row_id: i64, to: &str) {
            let account_id = account_id(app, to).await;
            let response = test_app::request(
                app,
                "PUT",
                &transfer_to_path(row_id),
                Some(&serde_json::json!({ "account_id": account_id })),
            )
            .await;
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
        }

        fn transfer_to(row: &TransactionRow) -> Option<&str> {
            row.transfer_to
                .as_ref()
                .map(|account| account.name.as_str())
        }

        #[tokio::test]
        async fn a_leg_of_a_payee_the_owner_set_to_be_a_transfer_is_one_as_soon_as_it_is_imported()
        {
            let app = app().await;
            test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            assert_eq!(out.payee.as_deref(), Some(BETWEEN_OWN));
            set_transfer_to(&app, out.id, "Bargeld").await;

            // A leg of the payee in the same direction comes: its payee is
            // derived before the transfers are matched, so it is one at once.
            test_app::upload(&app, &[("sparekonto.pdf", &sample("dnb-sparekonto"))]).await;
            let next = row(&app, "DNB Sparekonto", -3_120_45).await;
            assert_eq!(next.payee.as_deref(), Some(BETWEEN_OWN));
            assert_eq!(transfer_to(&next), Some("Bargeld"));
        }

        #[tokio::test]
        async fn a_leg_left_alone_of_a_transfer_the_owner_joined_is_a_transfer_by_its_payee_at_once()
         {
            let app = app().await;
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &sample("dnb-sparekonto")),
                ],
            )
            .await;
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "DNB Sparekonto", 170_000_00).await;
            test_app::join(&app, out.amount, into.amount).await;
            // The payee's legs going out are transfers to the cash: the
            // joined one has no payee, so stays as it is.
            let savings_out = row(&app, "DNB Sparekonto", -3_120_45).await;
            set_transfer_to(&app, savings_out.id, "Bargeld").await;
            assert_eq!(
                transfer_to(&row(&app, "DNB brukskonto", -10_000_00).await),
                None
            );

            // The savings account's statement leaves the ledger: the leg
            // left alone gets its payee back before it is matched, so its
            // payee makes it a transfer to the cash in the same change.
            let savings = account_id(&app, "DNB Sparekonto").await;
            let number = AccountNumber {
                number: Some("1234.60.00000".into()),
                iban: None,
            };
            let response = test_app::request(
                &app,
                "PUT",
                &account_number_path(savings),
                Some(&serde_json::to_value(number).unwrap()),
            )
            .await;
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            assert_eq!(out.transfer, None);
            assert_eq!(out.payee.as_deref(), Some(BETWEEN_OWN));
            assert_eq!(transfer_to(&out), Some("Bargeld"));
        }
    }
}
