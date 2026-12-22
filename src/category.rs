//! Setting a transaction's category by hand (US-41): offered first the
//! categories used most for its payee, then those used most overall, then
//! all of them. A category the owner sets is theirs: no longer automatic,
//! proposed or taken over from KMyMoney, and it counts at once for the
//! payee's other transactions (US-38, US-39).

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::collections::HashMap;

use my_money_types::{CategoryChoice, CategoryChoices, CategoryOption, CategorySet};

use crate::categorize::{AUTOMATIC_ORIGIN, PROPOSED_ORIGIN};

use crate::language::Language;
use crate::ledger::{Changing, Ledger};

/// How many of the categories used most for the payee are offered, at
/// most.
const FOR_PAYEE: usize = 4;
/// How many of the categories used most overall are offered, at most.
const MOST_USED: usize = 6;

/// GET [`my_money_types::CATEGORY_ROUTE`]: the categories to choose from
/// for the transaction of the row `row_id`, in the device's language.
pub async fn choices(
    State(ledger): State<Ledger>,
    Path(row_id): Path<i64>,
    language: Language,
) -> Response {
    match read_choices(&ledger, row_id, language).await {
        Ok(Some(choices)) => Json(choices).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Reading the categories for the row {row_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The categories to choose from for the transaction of the row `row_id`,
/// if there is such a row. Used means set by the owner or taken over from
/// KMyMoney, the history's included, never guessed (US-38, US-39), each
/// category once per transaction, money out and in alike.
async fn read_choices(
    ledger: &Ledger,
    row_id: i64,
    language: Language,
) -> sqlx::Result<Option<CategoryChoices>> {
    let Some(payee) = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT CASE WHEN coalesce(payee.intermediary, 0) = 0 THEN txn.payee_id END \
         FROM leg JOIN txn ON txn.id = leg.txn_id LEFT JOIN payee ON payee.id = txn.payee_id \
         WHERE leg.id = ?",
    )
    .bind(row_id)
    .fetch_optional(ledger.pool())
    .await?
    else {
        return Ok(None);
    };
    // Per category: how many transactions used it, and how many of the
    // payee's.
    let used: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT category_id, count(*), coalesce(sum(payee_id = ?), 0) FROM \
           (SELECT DISTINCT split.txn_id, split.category_id, txn.payee_id \
            FROM split JOIN txn ON txn.id = split.txn_id \
            WHERE split.origin IS NULL OR split.origin NOT IN (?, ?)) \
         GROUP BY category_id",
    )
    .bind(payee)
    .bind(AUTOMATIC_ORIGIN)
    .bind(PROPOSED_ORIGIN)
    .fetch_all(ledger.pool())
    .await?;
    let names = names(ledger, language).await?;
    let most = |count: fn(&(i64, i64, i64)) -> i64| {
        let mut used: Vec<&(i64, i64, i64)> = used.iter().filter(|u| count(u) > 0).collect();
        used.sort_by_cached_key(|u| {
            (
                std::cmp::Reverse(count(u)),
                names.get(&u.0).map(|(name, _)| name.to_lowercase()),
            )
        });
        used.into_iter().map(|u| u.0).collect::<Vec<i64>>()
    };
    let mut for_payee = most(|u| u.2);
    for_payee.truncate(FOR_PAYEE);
    let mut most_used = most(|u| u.1);
    most_used.retain(|id| !for_payee.contains(id));
    most_used.truncate(MOST_USED);

    let parents: HashMap<i64, Option<i64>> = sqlx::query_as("SELECT id, parent_id FROM category")
        .fetch_all(ledger.pool())
        .await?
        .into_iter()
        .collect();
    let mut categories = Vec::new();
    tree(&parents, &names, None, 0, &mut categories);
    Ok(Some(CategoryChoices {
        for_payee,
        most_used,
        categories,
    }))
}

/// Adds the subcategories of `parent`, `None` for the top, at `depth`,
/// each followed by its own, by name.
fn tree(
    parents: &HashMap<i64, Option<i64>>,
    names: &HashMap<i64, (String, String)>,
    parent: Option<i64>,
    depth: usize,
    into: &mut Vec<CategoryOption>,
) {
    // No deeper than there are categories, a loop or not.
    if depth > parents.len() {
        return;
    }
    let mut children: Vec<(i64, &(String, String))> = parents
        .iter()
        .filter(|(_, p)| **p == parent)
        .filter_map(|(id, _)| Some((*id, names.get(id)?)))
        .collect();
    children.sort_by_cached_key(|(id, (name, _))| (name.to_lowercase(), *id));
    for (id, (name, other_name)) in children {
        into.push(CategoryOption {
            id,
            name: name.clone(),
            other_name: other_name.clone(),
            depth,
        });
        tree(parents, names, Some(id), depth + 1, into);
    }
}

/// PUT [`my_money_types::CATEGORY_ROUTE`]: sets the category of the
/// transaction of the row `row_id` as the owner's, answered with its name
/// in the device's language.
pub async fn choose(
    State(ledger): State<Ledger>,
    Path(row_id): Path<i64>,
    language: Language,
    Json(choice): Json<CategoryChoice>,
) -> Response {
    match ledger
        .change(async |ledger| set(ledger, row_id, choice.category_id).await)
        .await
    {
        Ok(Ok(())) => match names(&ledger, language).await {
            Ok(names) => Json(CategorySet {
                name: names
                    .get(&choice.category_id)
                    .map(|(name, _)| name.clone())
                    .unwrap_or_default(),
            })
            .into_response(),
            Err(error) => {
                tracing::error!("Naming the categories failed: {error:#}");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        },
        Ok(Err(NotSet::NoSuchRow | NotSet::NoSuchCategory)) => {
            StatusCode::NOT_FOUND.into_response()
        }
        Ok(Err(NotSet::Transfer | NotSet::Split)) => {
            StatusCode::UNPROCESSABLE_ENTITY.into_response()
        }
        Err(error) => {
            tracing::error!("Setting the category of the row {row_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Why a category was not set.
#[derive(Debug, PartialEq)]
enum NotSet {
    NoSuchRow,
    NoSuchCategory,
    /// A transfer between the owner's accounts has no category, nor a
    /// trade of a security, nor an account's opening balance (ADR-0010).
    Transfer,
    /// Split into parts, which are changed as parts (US-42).
    Split,
}

/// Gives the transaction of the row `row_id` the category `category_id`,
/// the owner's: in place of any it had, guessed, taken over from KMyMoney
/// or set before.
async fn set(
    ledger: &Changing<'_>,
    row_id: i64,
    category_id: i64,
) -> anyhow::Result<Result<(), NotSet>> {
    let mut tx = ledger.pool().begin().await?;
    let Some((txn_id, amount, currency)) = sqlx::query_as::<_, (i64, i64, String)>(
        "SELECT leg.txn_id, leg.amount, account.currency \
         FROM leg JOIN account ON account.id = leg.account_id WHERE leg.id = ?",
    )
    .bind(row_id)
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(Err(NotSet::NoSuchRow));
    };
    let category: Option<i64> = sqlx::query_scalar("SELECT id FROM category WHERE id = ?")
        .bind(category_id)
        .fetch_optional(&mut *tx)
        .await?;
    if category.is_none() {
        return Ok(Err(NotSet::NoSuchCategory));
    }
    let may = crate::transfer::may_of(&mut tx, row_id)
        .await?
        .unwrap_or_default();
    if !may.category {
        return Ok(Err(if may.split {
            NotSet::Split
        } else {
            NotSet::Transfer
        }));
    }
    crate::transfer::categorized_by_owner(&mut tx, row_id).await?;
    sqlx::query("DELETE FROM split WHERE txn_id = ?")
        .bind(txn_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO split (txn_id, category_id, amount, currency, origin) \
         VALUES (?, ?, ?, ?, NULL)",
    )
    .bind(txn_id)
    .bind(category_id)
    .bind(amount)
    .bind(&currency)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Ok(()))
}

/// Every category's name, `Parent › Name` at any depth: in `language`, and
/// in the other one.
pub async fn names(
    ledger: &Ledger,
    language: Language,
) -> sqlx::Result<HashMap<i64, (String, String)>> {
    let all: Vec<(i64, Option<i64>, String, String)> =
        sqlx::query_as("SELECT id, parent_id, name_de, name_no FROM category")
            .fetch_all(ledger.pool())
            .await?;
    let own: HashMap<i64, (Option<i64>, String, String)> = all
        .into_iter()
        .map(|(id, parent, de, no)| {
            let (name, other) = match language {
                Language::German => (de, no),
                Language::Norwegian => (no, de),
            };
            (id, (parent, name, other))
        })
        .collect();
    let path = |id: i64| {
        let mut names = Vec::new();
        let mut others = Vec::new();
        let mut at = Some(id);
        // At most as deep as there are categories, a loop or not.
        while let Some((parent, name, other)) = at.and_then(|id| own.get(&id)) {
            names.push(name.as_str());
            others.push(other.as_str());
            if names.len() > own.len() {
                break;
            }
            at = *parent;
        }
        names.reverse();
        others.reverse();
        (names.join(" › "), others.join(" › "))
    };
    Ok(own.keys().map(|&id| (id, path(id))).collect())
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::http::StatusCode;
    use my_money_types::{
        Categorized, CategoryChoice, CategoryChoices, CategorySet, Guess, REVIEW_PATH, Review,
        TransactionPage, TransactionRow, category_path, transactions_path,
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

    async fn rows(app: &App) -> Vec<TransactionRow> {
        let id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = 'DNB brukskonto'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
        page.rows
    }

    /// The row of `amount` on the DNB current account, imported or of the
    /// history.
    async fn row(app: &App, amount: i64) -> TransactionRow {
        rows(app)
            .await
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

    /// Sets the category of the row `id`: how it was answered, and the
    /// category's name as set if it was.
    async fn set(app: &App, id: i64, category_id: i64) -> (StatusCode, Option<String>) {
        let response = test_app::request(
            app,
            "PUT",
            &category_path(id),
            Some(&serde_json::to_value(CategoryChoice { category_id }).unwrap()),
        )
        .await;
        let status = response.status();
        if status != StatusCode::OK {
            return (status, None);
        }
        let set: CategorySet = serde_json::from_str(&test_app::text(response).await).unwrap();
        (status, Some(set.name))
    }

    fn one(name: &str) -> Categorized {
        Categorized::One { name: name.into() }
    }

    #[tokio::test]
    async fn a_category_set_on_a_proposed_transaction_is_the_owners_and_leaves_the_review_list() {
        let app = app(vec![earlier(
            "2024-11-29",
            "Ishavskraft AS",
            -410_00,
            &[STROM],
        )])
        .await;
        let proposed = row(&app, -472_91).await;
        assert!(proposed.category_guess.is_some());

        let telefon = category_id(&app, "Telefon").await;
        assert_eq!(
            set(&app, proposed.id, telefon).await,
            (StatusCode::OK, Some("Telefon".into()))
        );

        let set = row(&app, -472_91).await;
        assert_eq!((set.category, set.category_guess), (one("Telefon"), None));
        let review: Review = test_app::get_json(&app, REVIEW_PATH).await;
        assert!(
            review
                .groups
                .iter()
                .flat_map(|group| &group.rows)
                .all(|row| row.id != proposed.id)
        );
    }

    #[tokio::test]
    async fn a_category_changed_on_the_history_counts_at_once_for_the_payees_next_transaction() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -390_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -410_00, &[TELEFON]),
        ])
        .await;
        assert_eq!(
            row(&app, -472_91).await.category_guess,
            Some(Guess::Proposed)
        );

        let november = row(&app, -410_00).await;
        let strom = category_id(&app, "Strom").await;
        assert_eq!(
            set(&app, november.id, strom).await,
            (StatusCode::OK, Some("Strom".into()))
        );

        assert_eq!(row(&app, -410_00).await.category, one("Strom"));
        let january = row(&app, -472_91).await;
        assert_eq!(
            (january.category, january.category_guess),
            (one("Strom"), Some(Guess::Automatic))
        );
    }

    #[tokio::test]
    async fn a_category_taken_over_from_kmymoney_changed_by_the_owner_is_no_longer_marked() {
        let app = app(Vec::new()).await;
        let payment = row(&app, -898_00).await;
        let telefon = category_id(&app, "Telefon").await;
        // As the check against KMyMoney takes one over (US-29).
        sqlx::query(
            "INSERT INTO split (txn_id, category_id, amount, currency, origin) \
             SELECT txn_id, ?, amount, 'NOK', ? FROM leg WHERE id = ?",
        )
        .bind(telefon)
        .bind(crate::kmymoney_pairs::KMYMONEY_ORIGIN)
        .bind(payment.id)
        .execute(app.ledger.pool())
        .await
        .unwrap();
        assert!(row(&app, -898_00).await.category_from_kmymoney);

        let strom = category_id(&app, "Strom").await;
        assert_eq!(set(&app, payment.id, strom).await.0, StatusCode::OK);

        let changed = row(&app, -898_00).await;
        assert_eq!(changed.category, one("Strom"));
        assert!(!changed.category_from_kmymoney);
        assert_eq!(changed.splits.len(), 1);
    }

    #[tokio::test]
    async fn an_accounts_opening_balance_gets_no_category_and_is_not_to_review() {
        let app = app(Vec::new()).await;
        let strom = category_id(&app, "Strom").await;
        app.ledger
            .change(async |ledger| {
                let new = crate::account_number::NewAccount {
                    name: "DNB Brukskonto 2",
                    bank: Some("DNB"),
                    currency: "NOK",
                    number: None,
                    iban: None,
                    opening: Some(("2025-03-01", 500_00)),
                };
                Ok(crate::account_number::make(ledger, new).await?.unwrap())
            })
            .await
            .unwrap();
        let opening: i64 = sqlx::query_scalar("SELECT id FROM leg WHERE amount = 50000")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();

        assert_eq!(
            set(&app, opening, strom).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let review: my_money_types::Review =
            test_app::get_json(&app, my_money_types::REVIEW_PATH).await;
        assert!(
            review
                .groups
                .iter()
                .flat_map(|group| &group.rows)
                .all(|row| row.id != opening),
            "{review:?}"
        );
    }

    #[tokio::test]
    async fn no_category_is_set_on_a_transfer_a_split_or_what_is_not_there() {
        let app = app(vec![earlier(
            "2024-11-30",
            "Jula Tromsø AS",
            -99_00,
            &[STROM, LEBENSMITTEL],
        )])
        .await;
        let strom = category_id(&app, "Strom").await;

        let split = row(&app, -99_00).await;
        assert_eq!(
            set(&app, split.id, strom).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(row(&app, -99_00).await.splits.len(), 2);

        // The money in, joined into a transfer from the savings account.
        test_app::upload(&app, &[("sparing.pdf", &sample("dnb-savings"))]).await;
        test_app::join(&app, 11_500_00, -1_250_000_00).await;
        let transfer = row(&app, 11_500_00).await;
        assert_eq!(
            set(&app, transfer.id, strom).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        assert_eq!(set(&app, 999_999, strom).await.0, StatusCode::NOT_FOUND);
        let payment = row(&app, -898_00).await;
        assert_eq!(
            set(&app, payment.id, 999_999).await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn the_choices_offer_the_payees_categories_then_the_most_used_then_the_tree() {
        let mut categories = categories();
        // Bolig › Strøm, under a category of its own.
        categories.push(Category {
            name_de: "Wohnen".into(),
            name_no: "Bolig".into(),
            parent: None,
        });
        categories.push(Category {
            name_de: "Nebenkosten".into(),
            name_no: "Strømregning".into(),
            parent: Some(3),
        });
        let app = test_app::app(&History {
            accounts: test_app::accounts(),
            categories,
            transactions: vec![
                earlier("2024-09-30", "Ishavskraft AS", -380_00, &[TELEFON]),
                earlier("2024-10-31", "Ishavskraft AS", 390_00, &[4]),
                earlier("2024-11-29", "Ishavskraft AS", -410_00, &[4]),
                // Guesses count for nothing: only these.
                earlier("2024-11-01", "Rema 1000", -10_00, &[LEBENSMITTEL]),
                earlier("2024-11-02", "Rema 1000", -10_00, &[LEBENSMITTEL]),
                earlier("2024-11-03", "Kiwi", -10_00, &[LEBENSMITTEL]),
                earlier("2024-11-04", "Kiwi", -10_00, &[STROM]),
                earlier("2024-11-05", "Jula Tromsø AS", -10_00, &[TELEFON, STROM]),
            ],
            ..History::default()
        })
        .await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let id = |name: &'static str| {
            let app = &app;
            async move { category_id(app, name).await }
        };
        let (strom, telefon, lebensmittel, wohnen, nebenkosten) = (
            id("Strom").await,
            id("Telefon").await,
            id("Lebensmittel").await,
            id("Wohnen").await,
            id("Nebenkosten").await,
        );

        let payment = row(&app, -472_91).await;
        let choices: CategoryChoices = test_app::get_json(&app, &category_path(payment.id)).await;

        // Both directions count, a split's parts each.
        assert_eq!(choices.for_payee, [nebenkosten, telefon]);
        assert_eq!(choices.most_used, [lebensmittel, strom]);
        let tree: Vec<(i64, &str, &str, usize)> = choices
            .categories
            .iter()
            .map(|c| (c.id, c.name.as_str(), c.other_name.as_str(), c.depth))
            .collect();
        assert_eq!(
            tree,
            [
                (lebensmittel, "Lebensmittel", "Lebensmittel (no)", 0),
                (strom, "Strom", "Strom (no)", 0),
                (telefon, "Telefon", "Telefon (no)", 0),
                (wohnen, "Wohnen", "Bolig", 0),
                (
                    nebenkosten,
                    "Wohnen › Nebenkosten",
                    "Bolig › Strømregning",
                    1
                ),
            ]
        );
        // Found in either language.
        let found: Vec<i64> = choices
            .categories
            .iter()
            .filter(|c| c.found_by("strøm"))
            .map(|c| c.id)
            .collect();
        assert_eq!(found, [nebenkosten]);
    }

    #[tokio::test]
    async fn an_intermediary_without_a_named_party_offers_none_for_the_payee() {
        let app = test_app::app(&History {
            accounts: test_app::accounts(),
            categories: categories(),
            transactions: vec![
                earlier("2024-10-31", "Vipps", -40_00, &[LEBENSMITTEL]),
                // Of no payee: nothing to do with Vipps either.
                Transaction {
                    payee: None,
                    ..earlier("2024-11-30", "", 12_00, &[STROM])
                },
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
        let vipps = row(&app, -43_00).await;
        assert!(vipps.payee_intermediary);

        let choices: CategoryChoices = test_app::get_json(&app, &category_path(vipps.id)).await;
        assert!(choices.for_payee.is_empty());
        assert_eq!(
            choices.most_used,
            [
                category_id(&app, "Lebensmittel").await,
                category_id(&app, "Strom").await
            ]
        );
    }
}
