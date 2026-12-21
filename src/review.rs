//! The transactions to review (US-40): every transaction from 2025 on
//! without a category or with one only proposed (US-39), by payee, so the
//! owner can work through them, a group's proposal confirmed with one tap.
//! Automatic categories (US-38) are not on it.

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::collections::{HashMap, HashSet};

use my_money_types::{Proposal, Review, ReviewConfirmation, ReviewGroup, ReviewRow};

use crate::categorize::PROPOSED_ORIGIN;
use crate::kmymoney_pairs::KMYMONEY_ORIGIN;
use crate::language::Language;
use crate::ledger::Ledger;

/// GET [`my_money_types::REVIEW_PATH`], in the device's language.
pub async fn list(State(ledger): State<Ledger>, language: Language) -> Response {
    match read(&ledger, language).await {
        Ok(review) => Json(review).into_response(),
        Err(error) => {
            tracing::error!("Reading the transactions to review failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The legs to review, `?1` binding [`PROPOSED_ORIGIN`] and `?2`
/// [`crate::history::LAST_DAY`]: transactions from 2025 on of one leg, a
/// transfer having no category, with none but a proposed one if any.
const TO_REVIEW: &str = "FROM leg JOIN txn ON txn.id = leg.txn_id \
         JOIN account ON account.id = leg.account_id \
         LEFT JOIN payee ON payee.id = txn.payee_id \
    WHERE txn.date > ?2 \
      AND NOT EXISTS (SELECT 1 FROM leg AS other \
                      WHERE other.txn_id = leg.txn_id AND other.id <> leg.id) \
      AND NOT EXISTS (SELECT 1 FROM split WHERE split.txn_id = txn.id \
                      AND (split.origin IS NULL OR split.origin <> ?1))";

/// How many transactions are to review, for the things to do.
pub async fn count(ledger: &Ledger) -> anyhow::Result<u64> {
    let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) {TO_REVIEW}"))
        .bind(PROPOSED_ORIGIN)
        .bind(crate::history::LAST_DAY)
        .fetch_one(ledger.pool())
        .await?;
    Ok(count as u64)
}

/// The transactions to review, their categories named in `language`.
pub async fn read(ledger: &Ledger, language: Language) -> anyhow::Result<Review> {
    // Newest first.
    let rows: Vec<ToReview> = sqlx::query_as(&format!(
        "SELECT leg.id, leg.account_id, account.name AS account_name, account.currency, \
                txn.date, leg.amount, leg.statement_text, txn.payee_id, payee.name AS payee, \
                coalesce(payee.intermediary, 0) AS payee_intermediary, \
                (SELECT category_id FROM split \
                 WHERE split.txn_id = txn.id AND split.origin = ?1) AS proposed \
         {TO_REVIEW} \
         ORDER BY txn.date DESC, txn.id DESC"
    ))
    .bind(PROPOSED_ORIGIN)
    .bind(crate::history::LAST_DAY)
    .fetch_all(ledger.pool())
    .await?;

    let names = category_names(ledger, language).await?;
    let mut groups: Vec<ReviewGroup> = Vec::new();
    let mut payees: Vec<Option<i64>> = Vec::new();
    for row in rows {
        let at = match payees.iter().position(|payee| *payee == row.payee_id) {
            Some(at) => at,
            None => {
                payees.push(row.payee_id);
                groups.push(ReviewGroup {
                    payee: row.payee.clone(),
                    payee_intermediary: row.payee_intermediary,
                    split_last_time: false,
                    proposals: Vec::new(),
                    rows: Vec::new(),
                });
                groups.len() - 1
            }
        };
        let group = &mut groups[at];
        if let Some(category_id) = row.proposed {
            match group
                .proposals
                .iter_mut()
                .find(|proposal| proposal.category_id == category_id)
            {
                Some(proposal) => proposal.rows.push(row.id),
                None => group.proposals.push(Proposal {
                    category_id,
                    category: names.get(&category_id).cloned().unwrap_or_default(),
                    rows: vec![row.id],
                }),
            }
        }
        group.rows.push(ReviewRow {
            id: row.id,
            account_id: row.account_id,
            account_name: row.account_name,
            date: row.date,
            amount: row.amount,
            currency: row.currency,
            statement_text: row.statement_text,
            proposed: row.proposed,
        });
    }
    let split_last = split_last_time(ledger).await?;
    for (group, payee) in groups.iter_mut().zip(&payees) {
        group.split_last_time = payee.is_some_and(|payee| split_last.contains(&payee));
        group.proposals.sort_by(|a, b| {
            b.rows
                .len()
                .cmp(&a.rows.len())
                .then(a.category.cmp(&b.category))
        });
    }
    groups.sort_by_cached_key(|group| {
        (
            std::cmp::Reverse(group.rows.len()),
            group.payee.is_none(),
            group.payee.as_deref().map(str::to_lowercase),
        )
    });
    Ok(Review { groups })
}

/// The payees whose last transaction the owner or KMyMoney categorized
/// was split into parts (US-42): of one leg, as categorizing counts them
/// (US-38).
async fn split_last_time(ledger: &Ledger) -> anyhow::Result<HashSet<i64>> {
    // Per categorized transaction: its payee, when, and into how many
    // parts.
    let categorized: Vec<(i64, String, i64, i64)> = sqlx::query_as(
        "SELECT txn.payee_id, txn.date, txn.id, count(*) \
         FROM txn JOIN split ON split.txn_id = txn.id \
         WHERE txn.payee_id IS NOT NULL AND (split.origin IS NULL OR split.origin = ?) \
           AND (SELECT count(*) FROM leg WHERE leg.txn_id = txn.id) = 1 \
         GROUP BY txn.id",
    )
    .bind(KMYMONEY_ORIGIN)
    .fetch_all(ledger.pool())
    .await?;
    let mut last: HashMap<i64, (String, i64, i64)> = HashMap::new();
    for (payee, date, txn, parts) in categorized {
        let entry = last.entry(payee).or_insert((date.clone(), txn, parts));
        if (&date, txn) > (&entry.0, entry.1) {
            *entry = (date, txn, parts);
        }
    }
    Ok(last
        .into_iter()
        .filter(|(_, (_, _, parts))| *parts > 1)
        .map(|(payee, _)| payee)
        .collect())
}

/// A transaction to review, with what its group needs.
#[derive(sqlx::FromRow)]
struct ToReview {
    id: i64,
    account_id: i64,
    account_name: String,
    currency: String,
    date: String,
    amount: i64,
    statement_text: Option<String>,
    payee_id: Option<i64>,
    payee: Option<String>,
    payee_intermediary: bool,
    proposed: Option<i64>,
}

/// Every category's name in `language`: `Parent › Name` for one with a
/// parent.
async fn category_names(
    ledger: &Ledger,
    language: Language,
) -> anyhow::Result<HashMap<i64, String>> {
    let column = match language {
        Language::German => "name_de",
        Language::Norwegian => "name_no",
    };
    let names: Vec<(i64, Option<String>, String)> = sqlx::query_as(&format!(
        "SELECT category.id, parent.{column}, category.{column} \
         FROM category LEFT JOIN category AS parent ON parent.id = category.parent_id"
    ))
    .fetch_all(ledger.pool())
    .await?;
    Ok(names
        .into_iter()
        .map(|(id, parent, name)| {
            let name = match parent {
                Some(parent) => format!("{parent} › {name}"),
                None => name,
            };
            (id, name)
        })
        .collect())
}

/// POST [`my_money_types::REVIEW_CONFIRMED_PATH`]: the category proposed
/// for each row becomes the owner's, if it is still the one confirmed. As
/// any category the owner set, it counts at once for the payee's other
/// transactions (US-38, US-39).
pub async fn confirm(
    State(ledger): State<Ledger>,
    Json(confirmation): Json<ReviewConfirmation>,
) -> Response {
    let confirmed = ledger
        .change(async |ledger| {
            let mut tx = ledger.pool().begin().await?;
            for row in &confirmation.rows {
                sqlx::query(
                    "UPDATE split SET origin = NULL \
                     WHERE origin = ? AND category_id = ? \
                       AND txn_id = (SELECT txn_id FROM leg WHERE id = ?)",
                )
                .bind(PROPOSED_ORIGIN)
                .bind(confirmation.category_id)
                .bind(row)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            Ok(())
        })
        .await;
    match confirmed {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => {
            tracing::error!("Confirming proposed categories failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::http::StatusCode;
    use my_money_types::{
        Categorized, Guess, REVIEW_CONFIRMED_PATH, REVIEW_PATH, Review, ReviewGroup,
        THINGS_TO_DO_PATH, TaskKind, ThingToDo, ThingsToDo, TransactionPage, TransactionRow,
        transactions_path,
    };

    use crate::history::{Category, History, Leg, Split, Transaction};
    use crate::test_app::{self, App, sample};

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

    /// A transaction of the history on the DNB current account, to or from
    /// `payee`, in `categories`, each part of the same amount.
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

    async fn review(app: &App) -> Review {
        test_app::get_json(app, REVIEW_PATH).await
    }

    /// The group of `payee`, if the list has one.
    fn group<'a>(review: &'a Review, payee: &str) -> Option<&'a ReviewGroup> {
        review
            .groups
            .iter()
            .find(|group| group.payee.as_deref() == Some(payee))
    }

    fn amounts(group: &ReviewGroup) -> Vec<i64> {
        group.rows.iter().map(|row| row.amount).collect()
    }

    #[tokio::test]
    async fn the_list_holds_the_transactions_from_2025_on_without_a_category_or_with_a_proposed_one()
     {
        let app = app(vec![
            earlier("2024-10-10", "Telenor Norge AS", -898_00, &[TELEFON]),
            earlier("2024-11-10", "Telenor Norge AS", -898_00, &[TELEFON]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[STROM]),
            // Of the history, uncategorized: not to review.
            earlier("2024-12-01", "Jula Tromsø AS", -99_00, &[]),
        ])
        .await;
        let review = review(&app).await;

        // The automatic one is not on it, the refund without one is.
        let telenor = group(&review, "Telenor Norge AS").unwrap();
        assert_eq!(amounts(telenor), [898_00]);
        assert_eq!(telenor.proposals, []);
        assert_eq!(telenor.rows[0].proposed, None);

        let ishavskraft = group(&review, "Ishavskraft AS").unwrap();
        assert_eq!(amounts(ishavskraft), [-472_91]);
        assert_eq!(ishavskraft.proposals.len(), 1);
        assert_eq!(ishavskraft.proposals[0].category, "Strom");
        assert_eq!(ishavskraft.proposals[0].rows, [ishavskraft.rows[0].id]);
        assert_eq!(
            ishavskraft.rows[0].proposed,
            Some(ishavskraft.proposals[0].category_id)
        );

        let jula = group(&review, "Jula Tromsø AS").unwrap();
        assert_eq!(amounts(jula), [-209_70]);
        assert!(
            review
                .groups
                .iter()
                .flat_map(|group| &group.rows)
                .all(|row| row.date.as_str() >= "2025-01-01"
                    && row.account_name == "DNB brukskonto"
                    && row.currency == "NOK")
        );
    }

    #[tokio::test]
    async fn the_payee_with_the_most_transactions_comes_first_by_name_among_equals() {
        let app = app(Vec::new()).await;
        let review = review(&app).await;

        // Telenor's payment and refund, newest first.
        let first = &review.groups[0];
        assert_eq!(first.payee.as_deref(), Some("Telenor Norge AS"));
        assert_eq!(amounts(first), [898_00, -898_00]);
        let rest: Vec<(usize, String)> = review.groups[1..]
            .iter()
            .map(|group| (group.rows.len(), group.payee.clone().unwrap_or_default()))
            .collect();
        assert!(rest.iter().all(|(rows, _)| *rows == 1), "{rest:?}");
        let names: Vec<String> = rest.iter().map(|(_, name)| name.to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }

    async fn confirm(app: &App, category_id: i64, rows: &[i64]) {
        let response = test_app::request(
            app,
            "POST",
            REVIEW_CONFIRMED_PATH,
            Some(&serde_json::json!({ "category_id": category_id, "rows": rows })),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn a_confirmed_proposal_leaves_the_list_as_the_owners_category() {
        let app = app(vec![
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[STROM]),
            // Money out and money in have proposals of their own.
            earlier("2024-10-10", "Telenor Norge AS", -898_00, &[TELEFON]),
            earlier("2024-10-20", "Telenor Norge AS", 898_00, &[LEBENSMITTEL]),
        ])
        .await;
        let before = review(&app).await;
        let telenor = group(&before, "Telenor Norge AS").unwrap();
        let names: Vec<&str> = telenor
            .proposals
            .iter()
            .map(|proposal| proposal.category.as_str())
            .collect();
        assert_eq!(names, ["Lebensmittel", "Telefon"]);
        let telefon = &telenor.proposals[1];
        let ishavskraft = &group(&before, "Ishavskraft AS").unwrap().proposals[0];

        // One that is no longer what the list showed is left as it is.
        confirm(&app, telefon.category_id, &ishavskraft.rows).await;
        confirm(&app, telefon.category_id, &telefon.rows).await;

        let after = review(&app).await;
        assert_eq!(
            amounts(group(&after, "Telenor Norge AS").unwrap()),
            [898_00]
        );
        assert!(group(&after, "Ishavskraft AS").is_some());
        let row = imported(&app, -898_00).await;
        assert_eq!(
            (row.category, row.category_guess),
            (
                Categorized::One {
                    name: "Telefon".into()
                },
                None
            )
        );
    }

    fn to_review_line(things: &ThingsToDo) -> Option<&ThingToDo> {
        things
            .lines
            .iter()
            .find(|line| line.kind() == TaskKind::ToReview)
    }

    #[tokio::test]
    async fn the_things_to_do_say_how_many_transactions_are_to_review() {
        let empty = test_app::app(&test_app::history(test_app::accounts())).await;
        let things: ThingsToDo = test_app::get_json(&empty, THINGS_TO_DO_PATH).await;
        assert_eq!(to_review_line(&things), None);

        let app = app(vec![
            earlier("2024-10-10", "Telenor Norge AS", -898_00, &[TELEFON]),
            earlier("2024-11-10", "Telenor Norge AS", -898_00, &[TELEFON]),
        ])
        .await;
        let to_review = review(&app).await.transactions() as u64;
        assert!(to_review > 1);
        let things: ThingsToDo = test_app::get_json(&app, THINGS_TO_DO_PATH).await;
        assert_eq!(
            to_review_line(&things),
            Some(&ThingToDo::ToReview {
                transactions: to_review
            })
        );
    }

    #[tokio::test]
    async fn the_transaction_list_can_show_only_the_automatic_categories() {
        let app = app(vec![
            earlier("2024-10-10", "Telenor Norge AS", -898_00, &[TELEFON]),
            earlier("2024-11-10", "Telenor Norge AS", -898_00, &[TELEFON]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[STROM]),
        ])
        .await;
        let id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = 'DNB brukskonto'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let page: TransactionPage =
            test_app::get_json(&app, &format!("{}?automatic=true", transactions_path(id))).await;
        let rows: Vec<(i64, Option<Guess>)> = page
            .rows
            .iter()
            .map(|row| (row.amount, row.category_guess))
            .collect();
        assert_eq!(rows, [(-898_00, Some(Guess::Automatic))]);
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

    #[tokio::test]
    async fn an_intermediary_without_a_named_party_is_always_to_review_without_a_proposal() {
        // Vipps has always had one category: it teaches nothing (US-36).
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
        let review = review(&app).await;

        let vipps = group(&review, "Vipps").unwrap();
        assert!(vipps.payee_intermediary);
        assert_eq!(amounts(vipps), [-43_00]);
        assert_eq!(vipps.proposals, []);
        assert_eq!(vipps.rows[0].proposed, None);
    }

    #[tokio::test]
    async fn a_payee_whose_last_transaction_was_split_says_so() {
        let app = app(vec![
            earlier("2024-11-30", "Jula Tromsø AS", -99_00, &[STROM]),
            earlier(
                "2024-12-30",
                "Jula Tromsø AS",
                -99_00,
                &[STROM, LEBENSMITTEL],
            ),
            earlier(
                "2024-11-30",
                "Ishavskraft AS",
                -99_00,
                &[STROM, LEBENSMITTEL],
            ),
            earlier("2024-12-30", "Ishavskraft AS", -99_00, &[STROM]),
        ])
        .await;
        let review = review(&app).await;

        assert!(group(&review, "Jula Tromsø AS").unwrap().split_last_time);
        assert!(!group(&review, "Ishavskraft AS").unwrap().split_last_time);
        assert!(!group(&review, "Telenor Norge AS").unwrap().split_last_time);
    }
}
