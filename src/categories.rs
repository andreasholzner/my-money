//! The category tree (US-43): categories created, renamed and moved under
//! another or to the top, nested to any depth, each always with a German
//! and a Norwegian name; merged into another, or deleted.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};

use std::collections::HashMap;

use my_money_types::{CategoryCreated, CategoryMerge, CategoryNames, CategoryNode, CategoryTree};
use sqlx::SqliteConnection;

use crate::language::Language;
use crate::ledger::{Changing, Ledger};

/// GET [`my_money_types::CATEGORIES_PATH`]: the tree, by name in the
/// device's language.
pub async fn list(State(ledger): State<Ledger>, language: Language) -> Response {
    match tree(&ledger, language).await {
        Ok(tree) => Json(tree).into_response(),
        Err(error) => {
            tracing::error!("Reading the category tree failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// One category as the ledger has it: id, parent, German and Norwegian
/// name.
type Stored = (i64, Option<i64>, String, String);

async fn tree(ledger: &Ledger, language: Language) -> sqlx::Result<CategoryTree> {
    let all: Vec<Stored> = sqlx::query_as("SELECT id, parent_id, name_de, name_no FROM category")
        .fetch_all(ledger.pool())
        .await?;
    let used: HashMap<i64, i64> = sqlx::query_as(
        "SELECT category_id, count(DISTINCT txn_id) FROM split GROUP BY category_id",
    )
    .fetch_all(ledger.pool())
    .await?
    .into_iter()
    .collect();
    let mut categories = Vec::with_capacity(all.len());
    add(&all, &used, language, None, 0, &mut categories);
    Ok(CategoryTree { categories })
}

/// Adds the subcategories of `parent`, `None` for the top, at `depth`, by
/// name in `language`, each followed by its own.
fn add(
    all: &[Stored],
    used: &HashMap<i64, i64>,
    language: Language,
    parent: Option<i64>,
    depth: usize,
    into: &mut Vec<CategoryNode>,
) {
    // No deeper than there are categories, a loop or not.
    if depth > all.len() {
        return;
    }
    let name = |(_, _, de, no): &Stored| match language {
        Language::German => de.to_lowercase(),
        Language::Norwegian => no.to_lowercase(),
    };
    let mut children: Vec<&Stored> = all.iter().filter(|c| c.1 == parent).collect();
    children.sort_by_cached_key(|c| (name(c), c.0));
    for (id, parent_id, name_de, name_no) in children {
        into.push(CategoryNode {
            id: *id,
            parent_id: *parent_id,
            name_de: name_de.clone(),
            name_no: name_no.clone(),
            depth,
            transactions: used.get(id).copied().unwrap_or(0) as u64,
            has_subcategories: all.iter().any(|c| c.1 == Some(*id)),
        });
        add(all, used, language, Some(*id), depth + 1, into);
    }
}

/// POST [`my_money_types::CATEGORIES_PATH`]: creates a category.
pub async fn create(State(ledger): State<Ledger>, Json(names): Json<CategoryNames>) -> Response {
    match ledger
        .change(async |ledger| create_category(ledger, &names).await)
        .await
    {
        Ok(Ok(id)) => (StatusCode::CREATED, Json(CategoryCreated { id })).into_response(),
        Ok(Err(not)) => not.into_response(),
        Err(error) => {
            tracing::error!("Creating the category {names:?} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Why a category was not created or changed.
#[derive(Debug, PartialEq)]
enum NotChanged {
    /// No such category, or no such parent, or none to merge into.
    NotThere,
    /// A German or a Norwegian name is empty (US-14).
    NoName,
    /// One beside it has either name, whatever its case.
    Taken,
    /// Under itself or one of its own subcategories, or merged into itself.
    Itself,
    /// Has subcategories: to be moved, merged or deleted first.
    HasSubcategories,
}

impl IntoResponse for NotChanged {
    fn into_response(self) -> Response {
        match self {
            NotChanged::NotThere => StatusCode::NOT_FOUND,
            NotChanged::Taken => StatusCode::CONFLICT,
            NotChanged::NoName | NotChanged::Itself | NotChanged::HasSubcategories => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
        }
        .into_response()
    }
}

/// `names` trimmed, as the category `id`, `None` for a new one, may have
/// them: both given, under a parent there is, and neither name had by
/// another beside it, whatever its case.
async fn checked(
    tx: &mut SqliteConnection,
    id: Option<i64>,
    names: &CategoryNames,
) -> sqlx::Result<Result<CategoryNames, NotChanged>> {
    let trimmed = |name: &str| name.split_whitespace().collect::<Vec<_>>().join(" ");
    let names = CategoryNames {
        parent_id: names.parent_id,
        name_de: trimmed(&names.name_de),
        name_no: trimmed(&names.name_no),
    };
    if names.name_de.is_empty() || names.name_no.is_empty() {
        return Ok(Err(NotChanged::NoName));
    }
    if let Some(parent) = names.parent_id {
        let there: Option<i64> = sqlx::query_scalar("SELECT id FROM category WHERE id = ?")
            .bind(parent)
            .fetch_optional(&mut *tx)
            .await?;
        if there.is_none() {
            return Ok(Err(NotChanged::NotThere));
        }
    }
    let beside: Vec<(String, String)> = sqlx::query_as(
        "SELECT name_de, name_no FROM category WHERE parent_id IS ? AND id IS NOT ?",
    )
    .bind(names.parent_id)
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let taken = beside.iter().any(|(de, no)| {
        de.to_lowercase() == names.name_de.to_lowercase()
            || no.to_lowercase() == names.name_no.to_lowercase()
    });
    if taken {
        return Ok(Err(NotChanged::Taken));
    }
    Ok(Ok(names))
}

async fn create_category(
    ledger: &Changing<'_>,
    names: &CategoryNames,
) -> anyhow::Result<Result<i64, NotChanged>> {
    let mut tx = ledger.pool().begin().await?;
    let names = match checked(&mut tx, None, names).await? {
        Ok(names) => names,
        Err(not) => return Ok(Err(not)),
    };
    let id = sqlx::query("INSERT INTO category (parent_id, name_de, name_no) VALUES (?, ?, ?)")
        .bind(names.parent_id)
        .bind(&names.name_de)
        .bind(&names.name_no)
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
    tx.commit().await?;
    Ok(Ok(id))
}

/// PUT [`my_money_types::CATEGORY_TREE_ROUTE`]: renames the category and
/// moves it, its subcategories along.
pub async fn change(
    State(ledger): State<Ledger>,
    Path(category_id): Path<i64>,
    Json(names): Json<CategoryNames>,
) -> Response {
    match ledger
        .change(async |ledger| change_category(ledger, category_id, &names).await)
        .await
    {
        Ok(Ok(())) => StatusCode::OK.into_response(),
        Ok(Err(not)) => not.into_response(),
        Err(error) => {
            tracing::error!("Changing the category {category_id} to {names:?} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn change_category(
    ledger: &Changing<'_>,
    category_id: i64,
    names: &CategoryNames,
) -> anyhow::Result<Result<(), NotChanged>> {
    let mut tx = ledger.pool().begin().await?;
    let parents: HashMap<i64, Option<i64>> = sqlx::query_as("SELECT id, parent_id FROM category")
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
    if !parents.contains_key(&category_id) {
        return Ok(Err(NotChanged::NotThere));
    }
    // Up from the new parent to the top, never passing itself.
    let mut at = names.parent_id;
    let mut steps = 0;
    while let Some(id) = at {
        if id == category_id {
            return Ok(Err(NotChanged::Itself));
        }
        steps += 1;
        if steps > parents.len() {
            break;
        }
        at = parents.get(&id).copied().flatten();
    }
    let names = match checked(&mut tx, Some(category_id), names).await? {
        Ok(names) => names,
        Err(not) => return Ok(Err(not)),
    };
    sqlx::query("UPDATE category SET parent_id = ?, name_de = ?, name_no = ? WHERE id = ?")
        .bind(names.parent_id)
        .bind(&names.name_de)
        .bind(&names.name_no)
        .bind(category_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ok(()))
}

/// POST [`my_money_types::CATEGORY_MERGE_ROUTE`]: merges the category
/// into another, which remains.
pub async fn merge(
    State(ledger): State<Ledger>,
    Path(category_id): Path<i64>,
    Json(merge): Json<CategoryMerge>,
) -> Response {
    match ledger
        .change(async |ledger| merge_category(ledger, category_id, merge.into).await)
        .await
    {
        Ok(Ok(())) => StatusCode::OK.into_response(),
        Ok(Err(not)) => not.into_response(),
        Err(error) => {
            tracing::error!(
                "Merging the category {category_id} into {} failed: {error:#}",
                merge.into
            );
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Merges the category `category_id` into `into`: its transactions' parts,
/// the history's included, and KMyMoney's pairs (US-29) go to `into`, so
/// what the app learns for payees from them (US-38, US-39) follows; it is
/// gone.
async fn merge_category(
    ledger: &Changing<'_>,
    category_id: i64,
    into: i64,
) -> anyhow::Result<Result<(), NotChanged>> {
    let mut tx = ledger.pool().begin().await?;
    let there: i64 = sqlx::query_scalar("SELECT count(*) FROM category WHERE id IN (?, ?)")
        .bind(category_id)
        .bind(into)
        .fetch_one(&mut *tx)
        .await?;
    if there < if category_id == into { 1 } else { 2 } {
        return Ok(Err(NotChanged::NotThere));
    }
    if category_id == into {
        return Ok(Err(NotChanged::Itself));
    }
    if has_subcategories(&mut tx, category_id).await? {
        return Ok(Err(NotChanged::HasSubcategories));
    }
    crate::split::category_merged(&mut tx, category_id, into).await?;
    crate::without_statements::category_merged(&mut tx, category_id, into).await?;
    sqlx::query("UPDATE kmymoney_pair SET category_id = ? WHERE category_id = ?")
        .bind(into)
        .bind(category_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM category WHERE id = ?")
        .bind(category_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Ok(()))
}

/// DELETE [`my_money_types::CATEGORY_TREE_ROUTE`]: deletes the category.
pub async fn delete(State(ledger): State<Ledger>, Path(category_id): Path<i64>) -> Response {
    match ledger
        .change(async |ledger| delete_category(ledger, category_id).await)
        .await
    {
        Ok(Ok(())) => StatusCode::OK.into_response(),
        Ok(Err(not)) => not.into_response(),
        Err(error) => {
            tracing::error!("Deleting the category {category_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Deletes the category `category_id`. A transaction with a part in it is
/// left without a category, all of its parts gone, a split's too, so
/// those from 2025 on go to the review list (US-40); KMyMoney's pairs
/// (US-29) in it teach no category any more.
async fn delete_category(
    ledger: &Changing<'_>,
    category_id: i64,
) -> anyhow::Result<Result<(), NotChanged>> {
    let mut tx = ledger.pool().begin().await?;
    let there: Option<i64> = sqlx::query_scalar("SELECT id FROM category WHERE id = ?")
        .bind(category_id)
        .fetch_optional(&mut *tx)
        .await?;
    if there.is_none() {
        return Ok(Err(NotChanged::NotThere));
    }
    if has_subcategories(&mut tx, category_id).await? {
        return Ok(Err(NotChanged::HasSubcategories));
    }
    crate::split::category_deleted(&mut tx, category_id).await?;
    for statement in [
        "UPDATE kmymoney_pair SET category_id = NULL WHERE category_id = ?1",
        "DELETE FROM category WHERE id = ?1",
    ] {
        sqlx::query(statement)
            .bind(category_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Ok(()))
}

async fn has_subcategories(tx: &mut SqliteConnection, category_id: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM category WHERE parent_id = ?)")
        .bind(category_id)
        .fetch_one(&mut *tx)
        .await
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::http::StatusCode;
    use my_money_types::{
        CATEGORIES_PATH, Categorized, CategoryChoice, CategoryCreated, CategoryMerge,
        CategoryNames, CategoryTree, Guess, REVIEW_PATH, Review, TransactionPage,
        category_merge_path, category_path, category_tree_path, transactions_path,
    };

    use crate::history::{Category, History, Leg, Split, Transaction};
    use crate::kmymoney_pairs::{Pair, PairSplit};
    use crate::test_app::{self, App, sample};

    fn category(de: &str, no: &str, parent: Option<usize>) -> Category {
        Category {
            name_de: de.into(),
            name_no: no.into(),
            parent,
        }
    }

    const WOHNEN: usize = 0;
    const NEBENKOSTEN: usize = 1;
    const STROM: usize = 2;
    const LEBENSMITTEL: usize = 3;

    /// Wohnen › Nebenkosten › Strom, and Lebensmittel.
    fn categories() -> Vec<Category> {
        vec![
            category("Wohnen", "Bolig", None),
            category("Nebenkosten", "Ekstra kostnader", Some(WOHNEN)),
            category("Strom", "Strøm", Some(NEBENKOSTEN)),
            category("Lebensmittel", "Matvarer", None),
        ]
    }

    /// A transaction of the history on the DNB current account, to
    /// `payee`, with a part of `amount` in each of `categories`.
    fn earlier(date: &str, payee: &str, amount: i64, categories: &[usize]) -> Transaction {
        Transaction {
            date: date.into(),
            payee: Some(payee.into()),
            legs: vec![Leg {
                account: 0,
                amount: amount * categories.len().max(1) as i64,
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
            opening: false,
        }
    }

    async fn app(transactions: Vec<Transaction>) -> App {
        test_app::app(&History {
            accounts: test_app::accounts(),
            categories: categories(),
            transactions,
            ..History::default()
        })
        .await
    }

    /// The tree as listed: German name, depth, transactions.
    async fn listed(app: &App) -> Vec<(String, usize, u64)> {
        let tree: CategoryTree = test_app::get_json(app, CATEGORIES_PATH).await;
        tree.categories
            .into_iter()
            .map(|c| (c.name_de, c.depth, c.transactions))
            .collect()
    }

    fn rows(rows: &[(&str, usize, u64)]) -> Vec<(String, usize, u64)> {
        rows.iter()
            .map(|(name, depth, transactions)| (name.to_string(), *depth, *transactions))
            .collect()
    }

    #[tokio::test]
    async fn the_tree_nests_to_any_depth_with_each_categorys_own_transactions() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -410_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -420_00, &[STROM]),
            // A split's parts in one category count it once.
            earlier(
                "2024-11-30",
                "Rema 1000",
                -10_00,
                &[LEBENSMITTEL, LEBENSMITTEL],
            ),
        ])
        .await;

        assert_eq!(
            listed(&app).await,
            rows(&[
                ("Lebensmittel", 0, 1),
                ("Wohnen", 0, 0),
                ("Nebenkosten", 1, 0),
                ("Strom", 2, 2),
            ])
        );
    }

    /// The id of the category `name_de`.
    async fn id(app: &App, name_de: &str) -> i64 {
        let tree: CategoryTree = test_app::get_json(app, CATEGORIES_PATH).await;
        tree.categories
            .into_iter()
            .find(|c| c.name_de == name_de)
            .expect("the category listed")
            .id
    }

    fn names(parent_id: Option<i64>, de: &str, no: &str) -> serde_json::Value {
        serde_json::to_value(CategoryNames {
            parent_id,
            name_de: de.into(),
            name_no: no.into(),
        })
        .unwrap()
    }

    /// Creates a category: how it was answered, and its id if it was.
    async fn create(
        app: &App,
        parent_id: Option<i64>,
        de: &str,
        no: &str,
    ) -> (StatusCode, Option<i64>) {
        let response = test_app::request(
            app,
            "POST",
            CATEGORIES_PATH,
            Some(&names(parent_id, de, no)),
        )
        .await;
        let status = response.status();
        if status != StatusCode::CREATED {
            return (status, None);
        }
        let created: CategoryCreated =
            serde_json::from_str(&test_app::text(response).await).unwrap();
        (status, Some(created.id))
    }

    #[tokio::test]
    async fn a_category_is_created_at_the_top_or_under_any_other_with_both_names() {
        let app = app(Vec::new()).await;
        let strom = id(&app, "Strom").await;

        assert_eq!(
            create(&app, None, " Reisen ", "Ferie").await.0,
            StatusCode::CREATED
        );
        let (status, created) = create(&app, Some(strom), "Ladestation", "Ladestasjon").await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created, Some(id(&app, "Ladestation").await));
        // The name of one elsewhere in the tree.
        assert_eq!(
            create(&app, Some(id(&app, "Reisen").await), "Strom", "Strøm")
                .await
                .0,
            StatusCode::CREATED
        );

        assert_eq!(
            listed(&app).await,
            rows(&[
                ("Lebensmittel", 0, 0),
                ("Reisen", 0, 0),
                ("Strom", 1, 0),
                ("Wohnen", 0, 0),
                ("Nebenkosten", 1, 0),
                ("Strom", 2, 0),
                ("Ladestation", 3, 0),
            ])
        );
    }

    #[tokio::test]
    async fn no_category_is_created_without_both_names_beside_one_of_its_name_or_under_none() {
        let app = app(Vec::new()).await;
        let wohnen = id(&app, "Wohnen").await;

        for (parent, de, no, status) in [
            (None, "Reisen", " ", StatusCode::UNPROCESSABLE_ENTITY),
            (None, "", "Ferie", StatusCode::UNPROCESSABLE_ENTITY),
            // Beside one of either name, whatever its case.
            (None, "lebensmittel", "Mat", StatusCode::CONFLICT),
            (None, "Essen", "MATVARER", StatusCode::CONFLICT),
            (Some(wohnen), "Nebenkosten", "Andre", StatusCode::CONFLICT),
            (Some(999_999), "Reisen", "Ferie", StatusCode::NOT_FOUND),
        ] {
            assert_eq!(create(&app, parent, de, no).await.0, status, "{de} / {no}");
        }
        assert_eq!(listed(&app).await.len(), 4);
    }

    /// Renames and moves the category `id`: how it was answered.
    async fn change(app: &App, id: i64, parent_id: Option<i64>, de: &str, no: &str) -> StatusCode {
        test_app::request(
            app,
            "PUT",
            &category_tree_path(id),
            Some(&names(parent_id, de, no)),
        )
        .await
        .status()
    }

    #[tokio::test]
    async fn a_category_is_renamed_in_either_language_and_moved_with_its_subcategories() {
        let app = app(vec![earlier(
            "2024-10-31",
            "Ishavskraft AS",
            -410_00,
            &[STROM],
        )])
        .await;
        let (wohnen, nebenkosten, lebensmittel) = (
            id(&app, "Wohnen").await,
            id(&app, "Nebenkosten").await,
            id(&app, "Lebensmittel").await,
        );

        assert_eq!(
            change(
                &app,
                nebenkosten,
                Some(wohnen),
                "Betriebskosten",
                "Ekstra kostnader"
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            change(&app, lebensmittel, None, "Lebensmittel", "Mat").await,
            StatusCode::OK
        );
        // Moved to the top, and its name the same but for the case.
        assert_eq!(
            change(
                &app,
                nebenkosten,
                None,
                "betriebskosten",
                "Ekstra kostnader"
            )
            .await,
            StatusCode::OK
        );

        let tree: CategoryTree = test_app::get_json(&app, CATEGORIES_PATH).await;
        let tree: Vec<(&str, &str, usize, u64)> = tree
            .categories
            .iter()
            .map(|c| {
                (
                    c.name_de.as_str(),
                    c.name_no.as_str(),
                    c.depth,
                    c.transactions,
                )
            })
            .collect();
        assert_eq!(
            tree,
            [
                ("betriebskosten", "Ekstra kostnader", 0, 0),
                ("Strom", "Strøm", 1, 1),
                ("Lebensmittel", "Mat", 0, 0),
                ("Wohnen", "Bolig", 0, 0),
            ]
        );
    }

    #[tokio::test]
    async fn no_category_goes_under_itself_or_its_own_or_beside_one_of_its_name() {
        let app = app(Vec::new()).await;
        let (wohnen, strom) = (id(&app, "Wohnen").await, id(&app, "Strom").await);

        for (id, parent, de, no, status) in [
            (
                wohnen,
                Some(wohnen),
                "Wohnen",
                "Bolig",
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                wohnen,
                Some(strom),
                "Wohnen",
                "Bolig",
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (wohnen, None, "Wohnen", "", StatusCode::UNPROCESSABLE_ENTITY),
            (wohnen, None, "Lebensmittel", "Bolig", StatusCode::CONFLICT),
            (strom, None, "Strom", "Matvarer", StatusCode::CONFLICT),
            (
                strom,
                Some(999_999),
                "Strom",
                "Strøm",
                StatusCode::NOT_FOUND,
            ),
            (999_999, None, "Reisen", "Ferie", StatusCode::NOT_FOUND),
        ] {
            assert_eq!(
                change(&app, id, parent, de, no).await,
                status,
                "{de} / {no}"
            );
        }
        assert_eq!(
            listed(&app).await,
            rows(&[
                ("Lebensmittel", 0, 0),
                ("Wohnen", 0, 0),
                ("Nebenkosten", 1, 0),
                ("Strom", 2, 0),
            ])
        );
    }

    /// Merges the category `id` into `into`: how it was answered.
    async fn merge(app: &App, id: i64, into: i64) -> StatusCode {
        test_app::request(
            app,
            "POST",
            &category_merge_path(id),
            Some(&serde_json::to_value(CategoryMerge { into }).unwrap()),
        )
        .await
        .status()
    }

    /// The row of `amount` on the DNB current account: its category, and
    /// how the app came to it.
    async fn categorized(app: &App, amount: i64) -> (Categorized, Option<Guess>) {
        let id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = 'DNB brukskonto'")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
        let row = page
            .rows
            .into_iter()
            .find(|row| row.amount == amount)
            .expect("a row of the amount");
        (row.category, row.category_guess)
    }

    fn one(name: &str) -> Categorized {
        Categorized::One { name: name.into() }
    }

    #[tokio::test]
    async fn a_merged_categorys_transactions_and_what_was_learned_from_them_go_to_the_other() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -410_00, &[STROM]),
            earlier("2024-11-29", "Ishavskraft AS", -420_00, &[STROM]),
            earlier("2024-11-30", "Rema 1000", -10_00, &[STROM, LEBENSMITTEL]),
        ])
        .await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        assert_eq!(
            categorized(&app, -472_91).await,
            (one("Wohnen › Nebenkosten › Strom"), Some(Guess::Automatic))
        );

        let (strom, lebensmittel) = (id(&app, "Strom").await, id(&app, "Lebensmittel").await);
        assert_eq!(merge(&app, strom, lebensmittel).await, StatusCode::OK);

        assert_eq!(
            listed(&app).await,
            rows(&[
                ("Lebensmittel", 0, 4),
                ("Wohnen", 0, 0),
                ("Nebenkosten", 1, 0),
            ])
        );
        assert_eq!(
            categorized(&app, -410_00).await,
            (one("Lebensmittel"), None)
        );
        assert_eq!(
            categorized(&app, -472_91).await,
            (one("Lebensmittel"), Some(Guess::Automatic))
        );
    }

    /// KMyMoney's pair (US-29) of a payment to Ishavskraft AS on `date`, in
    /// Strom.
    fn strom_pair(date: &str) -> Pair {
        Pair {
            account: "DNB brukskonto".into(),
            bank: "DNB".into(),
            date: date.into(),
            amount: -500_00,
            statement_text: "Ishavskraft AS".into(),
            payee: Some("Ishavskraft AS".into()),
            splits: vec![PairSplit {
                category: "Wohnen:Nebenkosten:Strom".into(),
                amount: -500_00,
                currency: "NOK".into(),
            }],
            take_over: false,
        }
    }

    #[tokio::test]
    async fn what_was_learned_from_kmymoneys_pairs_goes_to_the_category_merged_into() {
        let app = app(Vec::new()).await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        test_app::send_pairs(
            &app,
            vec![strom_pair("2025-02-28"), strom_pair("2025-03-31")],
        )
        .await;
        assert_eq!(
            categorized(&app, -472_91).await,
            (one("Wohnen › Nebenkosten › Strom"), Some(Guess::Automatic))
        );

        let (strom, nebenkosten) = (id(&app, "Strom").await, id(&app, "Nebenkosten").await);
        assert_eq!(merge(&app, strom, nebenkosten).await, StatusCode::OK);

        assert_eq!(
            categorized(&app, -472_91).await,
            (one("Wohnen › Nebenkosten"), Some(Guess::Automatic))
        );
    }

    #[tokio::test]
    async fn no_category_is_merged_into_itself_or_none_nor_while_it_has_subcategories() {
        let app = app(Vec::new()).await;
        let (wohnen, nebenkosten, strom) = (
            id(&app, "Wohnen").await,
            id(&app, "Nebenkosten").await,
            id(&app, "Strom").await,
        );

        for (id, into, status) in [
            (strom, strom, StatusCode::UNPROCESSABLE_ENTITY),
            (nebenkosten, wohnen, StatusCode::UNPROCESSABLE_ENTITY),
            (strom, 999_999, StatusCode::NOT_FOUND),
            (999_999, strom, StatusCode::NOT_FOUND),
        ] {
            assert_eq!(merge(&app, id, into).await, status, "{id} into {into}");
        }
        assert_eq!(listed(&app).await.len(), 4);
    }

    #[tokio::test]
    async fn a_deleted_categorys_transactions_are_left_without_a_category_and_go_to_review() {
        let app = app(vec![
            earlier("2024-10-31", "Ishavskraft AS", -410_00, &[STROM]),
            // A split with a part in it is left without a category whole.
            earlier("2024-11-30", "Rema 1000", -10_00, &[STROM, LEBENSMITTEL]),
        ])
        .await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        test_app::send_pairs(&app, vec![strom_pair("2025-02-28")]).await;
        let strom = id(&app, "Strom").await;
        // Imported, of a payee with nothing to learn from, set by the owner.
        let page: TransactionPage = test_app::get_json(
            &app,
            &transactions_path(
                sqlx::query_scalar("SELECT id FROM account WHERE name = 'DNB brukskonto'")
                    .fetch_one(app.ledger.pool())
                    .await
                    .unwrap(),
            ),
        )
        .await;
        let set = page
            .rows
            .iter()
            .find(|row| row.amount == -898_00)
            .unwrap()
            .id;
        let response = test_app::request(
            &app,
            "PUT",
            &category_path(set),
            Some(&serde_json::to_value(CategoryChoice { category_id: strom }).unwrap()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let review: Review = test_app::get_json(&app, REVIEW_PATH).await;
        let on_review = |review: &Review| {
            review
                .groups
                .iter()
                .flat_map(|group| &group.rows)
                .any(|row| row.id == set)
        };
        assert!(!on_review(&review));
        // The history's two, the imported proposed from them, and the one
        // set by the owner: the warning's number.
        assert_eq!(listed(&app).await[3], ("Strom".into(), 2, 4));

        let response = test_app::request(&app, "DELETE", &category_tree_path(strom), None).await;
        assert_eq!(response.status(), StatusCode::OK);

        assert_eq!(
            listed(&app).await,
            rows(&[
                ("Lebensmittel", 0, 0),
                ("Wohnen", 0, 0),
                ("Nebenkosten", 1, 0),
            ])
        );
        for amount in [-410_00, -20_00, -472_91, -898_00] {
            assert_eq!(
                categorized(&app, amount).await,
                (Categorized::None, None),
                "{amount}"
            );
        }
        let review: Review = test_app::get_json(&app, REVIEW_PATH).await;
        assert!(on_review(&review));
    }

    #[tokio::test]
    async fn no_category_is_deleted_while_it_has_subcategories() {
        let app = app(Vec::new()).await;
        let nebenkosten = id(&app, "Nebenkosten").await;

        for (id, status) in [
            (nebenkosten, StatusCode::UNPROCESSABLE_ENTITY),
            (999_999, StatusCode::NOT_FOUND),
        ] {
            let response = test_app::request(&app, "DELETE", &category_tree_path(id), None).await;
            assert_eq!(response.status(), status, "{id}");
        }
        assert_eq!(listed(&app).await.len(), 4);
    }
}
