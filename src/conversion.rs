//! The app's side of the conversion from KMyMoney (US-13): the route the
//! conversion command sends the converted history to. It replaces all of the
//! ledger's content, but only once the history matches the figures the
//! command computed from the KMyMoney file; otherwise nothing changes.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use sqlx::{Sqlite, SqliteConnection};

use crate::history::{
    Category, FiguresBuilder, History, LAST_DAY, Refusal, Upload, category_names, differences,
};
use crate::ledger::Ledger;

/// Where the conversion command sends the converted history. The API key
/// opens it, as the command runs without a login.
pub const PATH: &str = "/api/conversion";

/// The most a converted history may weigh: the owner's history since 2005 is
/// a few megabytes of JSON.
pub const BODY_LIMIT: usize = 64 * 1024 * 1024;

/// POST [`PATH`]: replaces the ledger's content with the converted history,
/// if it keeps the rules and matches the figures sent with it. Answers
/// 204 when replaced, 422 with the broken rule as text, 409 with a
/// [`Refusal`] naming every figure that differs; on both nothing changes.
pub async fn replace(State(ledger): State<Ledger>, Json(upload): Json<Upload>) -> Response {
    if let Err(broken) = keeps_the_rules(&upload.history) {
        return (StatusCode::UNPROCESSABLE_ENTITY, broken).into_response();
    }
    match replace_checked(&ledger, &upload).await {
        Ok(differences) if differences.is_empty() => StatusCode::NO_CONTENT.into_response(),
        Ok(differences) => (StatusCode::CONFLICT, Json(Refusal { differences })).into_response(),
        Err(error) => {
            tracing::error!("Replacing the ledger's content failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Writes the history in place of the ledger's content and compares the
/// figures; commits only when none differs.
async fn replace_checked(
    ledger: &Ledger,
    upload: &Upload,
) -> anyhow::Result<Vec<crate::history::Difference>> {
    // A change of its own (US-19): filing reads the accounts and then writes
    // them, which a conversion between would undo. The imported transactions
    // go with the rest: as the change ends, the statements in the archive
    // are read again (US-23).
    ledger
        .change(async |ledger| {
            let mut tx = ledger.pool().begin().await?;
            let next_account = clear(&mut tx).await?;
            write(&mut tx, &upload.history, next_account).await?;
            let stored = figures(&mut tx).await?;
            let differences = differences(&upload.figures, &stored);
            if differences.is_empty() {
                tx.commit().await?;
            } else {
                tx.rollback().await?;
            }
            Ok(differences)
        })
        .await
}

/// What the history must keep to, beyond what the ledger's tables enforce,
/// so a broken one is refused with a reason rather than an error.
fn keeps_the_rules(history: &History) -> Result<(), String> {
    let mut names = HashSet::new();
    for account in &history.accounts {
        if account.name.trim().is_empty() {
            return Err("an account has no name".into());
        }
        if !names.insert(&account.name) {
            return Err(format!("two accounts are called {:?}", account.name));
        }
    }
    let mut names = HashSet::new();
    for security in &history.securities {
        if security.name.trim().is_empty() {
            return Err("a security has no name".into());
        }
        if !names.insert(&security.name) {
            return Err(format!("two securities are called {:?}", security.name));
        }
    }
    let (mut names_de, mut names_no) = (HashSet::new(), HashSet::new());
    for category in &history.categories {
        if !names_de.insert((category.parent, &category.name_de))
            || !names_no.insert((category.parent, &category.name_no))
        {
            return Err(format!(
                "the name {:?} or {:?} is in one place twice",
                category.name_de, category.name_no
            ));
        }
    }
    for (position, category) in history.categories.iter().enumerate() {
        keeps_category_rules(position, category)?;
    }
    for price in &history.prices {
        if price.security >= history.securities.len() {
            return Err(format!("a price on {} is of no security", price.date));
        }
        is_a_history_date(&price.date)?;
        if price.denominator <= 0 {
            return Err(format!(
                "a price on {} divides by {}",
                price.date, price.denominator
            ));
        }
    }
    for transaction in &history.transactions {
        let date = &transaction.date;
        is_a_history_date(date)?;
        for leg in &transaction.legs {
            if history.accounts.get(leg.account).is_none_or(|a| a.depot) {
                return Err(format!("a transaction on {date} moves money on no account"));
            }
        }
        for split in &transaction.splits {
            if split.category >= history.categories.len() {
                return Err(format!(
                    "a transaction on {date} has a split in no category"
                ));
            }
        }
        for trade in &transaction.trades {
            if history.accounts.get(trade.depot).is_none_or(|a| !a.depot)
                || trade.security >= history.securities.len()
            {
                return Err(format!("a transaction on {date} trades outside a depot"));
            }
        }
    }
    Ok(())
}

/// Both names (US-14), and a parent listed before, at any depth (US-43).
fn keeps_category_rules(position: usize, category: &Category) -> Result<(), String> {
    if category.name_de.trim().is_empty() || category.name_no.trim().is_empty() {
        return Err(format!(
            "the category {:?} / {:?} lacks a German or a Norwegian name",
            category.name_de, category.name_no
        ));
    }
    if category.parent.is_some_and(|parent| parent >= position) {
        return Err(format!(
            "the category {:?} is under no category listed before it",
            category.name_de
        ));
    }
    Ok(())
}

/// A real date, `YYYY-MM-DD`, no later than [`LAST_DAY`].
fn is_a_history_date(date: &str) -> Result<(), String> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    if time::Date::parse(date, &format).is_err() {
        return Err(format!("{date:?} is not a date as YYYY-MM-DD"));
    }
    if date > LAST_DAY {
        return Err(format!(
            "{date} is after the cutover; the history ends {LAST_DAY}"
        ));
    }
    Ok(())
}

/// Removes the ledger's whole content, the imported transactions too,
/// what was read of their statements and the pairs of the check against
/// KMyMoney (US-29), which name its accounts and categories. Gives the id
/// the first account written next is to have: an account's id is never
/// given again, so a document filed by hand under an account gone is not
/// filed under another that took its id (ADR-0009).
async fn clear(tx: &mut SqliteConnection) -> sqlx::Result<i64> {
    let next_account: i64 = sqlx::query_scalar("SELECT ifnull(max(id), 0) + 1 FROM account")
        .fetch_one(&mut *tx)
        .await?;
    crate::split::clear(tx).await?;
    for table in [
        "kmymoney_pair",
        "statement_import",
        "transfer_proposal",
        "payee_transfer",
        "trade",
        "leg",
        "txn",
        "payee_former_name",
        "payee",
        "price",
        "security",
        "category",
        "account",
    ] {
        sqlx::query(&format!("DELETE FROM {table}"))
            .execute(&mut *tx)
            .await?;
    }
    Ok(next_account)
}

/// Writes `history` into the cleared ledger, its accounts with ids from
/// `next_account` on.
async fn write(
    tx: &mut SqliteConnection,
    history: &History,
    next_account: i64,
) -> sqlx::Result<()> {
    let mut accounts = Vec::with_capacity(history.accounts.len());
    for (account, id) in history.accounts.iter().zip(next_account..) {
        let id = insert(
            sqlx::query(
                "INSERT INTO account (id, name, currency, bank, closed, depot, loan, number, iban, \
                                      from_kmymoney) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1)",
            )
            .bind(id)
            .bind(&account.name)
            .bind(&account.currency)
            .bind(&account.bank)
            .bind(account.closed)
            .bind(account.depot)
            .bind(account.loan)
            .bind(&account.number)
            .bind(&account.iban),
            tx,
        )
        .await?;
        accounts.push(id);
    }
    let mut categories: Vec<i64> = Vec::with_capacity(history.categories.len());
    for category in &history.categories {
        let id = insert(
            sqlx::query("INSERT INTO category (parent_id, name_de, name_no) VALUES (?, ?, ?)")
                .bind(category.parent.map(|parent| categories[parent]))
                .bind(&category.name_de)
                .bind(&category.name_no),
            tx,
        )
        .await?;
        categories.push(id);
    }
    let mut securities = Vec::with_capacity(history.securities.len());
    for security in &history.securities {
        let id = insert(
            sqlx::query("INSERT INTO security (name, symbol, currency) VALUES (?, ?, ?)")
                .bind(&security.name)
                .bind(&security.symbol)
                .bind(&security.currency),
            tx,
        )
        .await?;
        securities.push(id);
    }
    for price in &history.prices {
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(securities[price.security])
        .bind(&price.date)
        .bind(&price.currency)
        .bind(price.numerator)
        .bind(price.denominator)
        .execute(&mut *tx)
        .await?;
    }
    let mut payees: HashMap<&str, i64> = HashMap::new();
    for transaction in &history.transactions {
        let payee = match transaction.payee.as_deref() {
            None => None,
            Some(name) => match payees.get(name) {
                Some(id) => Some(*id),
                None => {
                    let id = insert(
                        sqlx::query("INSERT INTO payee (name) VALUES (?)").bind(name),
                        tx,
                    )
                    .await?;
                    payees.insert(name, id);
                    Some(id)
                }
            },
        };
        let txn = insert(
            sqlx::query("INSERT INTO txn (date, payee_id) VALUES (?, ?)")
                .bind(&transaction.date)
                .bind(payee),
            tx,
        )
        .await?;
        for leg in &transaction.legs {
            sqlx::query(
                "INSERT INTO leg (txn_id, account_id, amount, statement_text, source) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(txn)
            .bind(accounts[leg.account])
            .bind(leg.amount)
            .bind(&leg.statement_text)
            .bind(if transaction.opening {
                "opening"
            } else {
                "history"
            })
            .execute(&mut *tx)
            .await?;
        }
        let parts: Vec<(i64, i64, String)> = transaction
            .splits
            .iter()
            .map(|split| {
                (
                    categories[split.category],
                    split.amount,
                    split.currency.clone(),
                )
            })
            .collect();
        crate::split::of_history(tx, txn, &parts).await?;
        for trade in &transaction.trades {
            sqlx::query(
                "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, currency) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(txn)
            .bind(accounts[trade.depot])
            .bind(securities[trade.security])
            .bind(trade.kind.as_str())
            .bind(trade.units)
            .bind(trade.amount)
            .bind(&trade.currency)
            .execute(&mut *tx)
            .await?;
        }
    }
    Ok(())
}

/// Puts `history` in place of the ledger's content, unchecked: for tests
/// that need a ledger with something in it, and for the local checks on the
/// notebook, which file the real statements into a ledger of their own.
pub async fn put(ledger: &Ledger, history: &History) -> anyhow::Result<()> {
    let mut tx = ledger.pool().begin().await?;
    let next_account = clear(&mut tx).await?;
    write(&mut tx, history, next_account).await?;
    tx.commit().await?;
    Ok(())
}

/// Runs an INSERT and returns the new row's id.
async fn insert<'q>(
    query: sqlx::query::Query<'q, Sqlite, sqlx::sqlite::SqliteArguments<'q>>,
    tx: &mut SqliteConnection,
) -> sqlx::Result<i64> {
    Ok(query.execute(tx).await?.last_insert_rowid())
}

/// The figures of what the ledger holds, worked out from its tables alone.
pub async fn ledger_figures(ledger: &Ledger) -> anyhow::Result<crate::history::Figures> {
    let mut connection = ledger.pool().acquire().await?;
    figures(&mut connection).await
}

async fn figures(db: &mut SqliteConnection) -> anyhow::Result<crate::history::Figures> {
    let mut builder = FiguresBuilder::default();
    let balances: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT account.name, coalesce(leg.date, txn.date), leg.amount \
         FROM leg JOIN txn ON txn.id = leg.txn_id JOIN account ON account.id = leg.account_id",
    )
    .fetch_all(&mut *db)
    .await?;
    for (account, date, amount) in &balances {
        builder.balance(account, date, *amount);
    }
    let units: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT security.name, txn.date, trade.units \
         FROM trade JOIN txn ON txn.id = trade.txn_id \
         JOIN security ON security.id = trade.security_id",
    )
    .fetch_all(&mut *db)
    .await?;
    for (security, date, units) in &units {
        builder.units(security, date, *units);
    }
    let names = category_names(&mut *db).await?;
    let splits: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT split.category_id, split.currency, txn.date, split.amount \
         FROM split JOIN txn ON txn.id = split.txn_id",
    )
    .fetch_all(&mut *db)
    .await?;
    for (category, currency, date, amount) in &splits {
        let category = names.get(category).map(String::as_str).unwrap_or_default();
        builder.category(category, currency, date, *amount);
    }
    Ok(builder.build())
}

#[cfg(test)]
// Amounts in cents read best as 2628_35.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode, header},
    };
    use tower::ServiceExt;

    use super::*;
    use crate::auth::Auth;
    use crate::config::Password;
    use crate::history::*;
    use crate::ledger::Ledger;

    async fn app() -> (Router, Ledger, String, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        let auth = Auth::new(ledger.clone(), Password::new("secret".into()).unwrap());
        let key = auth.make_api_key().await.unwrap().as_str().to_string();
        (
            crate::http::router(
                ledger.clone(),
                auth,
                crate::versions::Versions::unversioned(),
                data.path().join("spa"),
            ),
            ledger,
            key,
            data,
        )
    }

    async fn send(app: &Router, key: Option<&str>, upload: &Upload) -> (StatusCode, String) {
        let mut request = Request::post(PATH).header(header::CONTENT_TYPE, "application/json");
        if let Some(key) = key {
            request = request.header(header::AUTHORIZATION, format!("Bearer {key}"));
        }
        let request = request
            .body(Body::from(serde_json::to_vec(upload).unwrap()))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    fn figure(of: &str, period: &str, value: i64) -> Figure {
        Figure {
            of: of.into(),
            period: period.into(),
            value,
        }
    }

    fn account(name: &str, currency: &str) -> Account {
        Account {
            name: name.into(),
            currency: currency.into(),
            bank: Some("DNB".into()),
            closed: false,
            depot: false,
            loan: false,
            number: None,
            iban: None,
        }
    }

    /// A small history: groceries paid from a NOK account, money moved from
    /// a EUR account to it, and a fund bought in a depot.
    fn history() -> History {
        History {
            accounts: vec![
                account("Brukskonto", "NOK"),
                account("Girokonto", "EUR"),
                Account {
                    depot: true,
                    ..account("Depot", "EUR")
                },
            ],
            categories: vec![
                Category {
                    name_de: "Haushalt".into(),
                    name_no: "Husstand".into(),
                    parent: None,
                },
                Category {
                    name_de: "Lebensmittel".into(),
                    name_no: "Matvarer".into(),
                    parent: Some(0),
                },
            ],
            securities: vec![Security {
                name: "Fonds".into(),
                symbol: Some("FND".into()),
                currency: "EUR".into(),
            }],
            prices: vec![Price {
                security: 0,
                date: "2024-03-01".into(),
                currency: "EUR".into(),
                numerator: 1001,
                denominator: 10,
            }],
            transactions: vec![
                Transaction {
                    date: "2024-01-15".into(),
                    payee: Some("Rema".into()),
                    legs: vec![Leg {
                        account: 0,
                        amount: -45_000,
                        statement_text: Some("REMA 1000 OSLO".into()),
                    }],
                    splits: vec![Split {
                        category: 1,
                        amount: -45_000,
                        currency: "NOK".into(),
                    }],
                    trades: vec![],
                    opening: false,
                },
                Transaction {
                    date: "2024-02-01".into(),
                    payee: None,
                    legs: vec![
                        Leg {
                            account: 1,
                            amount: -100_00,
                            statement_text: None,
                        },
                        Leg {
                            account: 0,
                            amount: 1_150_00,
                            statement_text: Some("Overføring".into()),
                        },
                    ],
                    splits: vec![],
                    trades: vec![],
                    opening: false,
                },
                Transaction {
                    date: "2024-03-01".into(),
                    payee: None,
                    legs: vec![Leg {
                        account: 1,
                        amount: -200_00,
                        statement_text: None,
                    }],
                    splits: vec![],
                    trades: vec![Trade {
                        depot: 2,
                        security: 0,
                        kind: TradeKind::Buy,
                        units: 2_000_000,
                        amount: 200_00,
                        currency: "EUR".into(),
                    }],
                    opening: false,
                },
            ],
        }
    }

    /// The figures of [`history`], worked out by hand.
    fn figures() -> Figures {
        let mut balances = vec![
            figure("Brukskonto", "2024-01", -45_000),
            figure("Brukskonto", "2024-02", 70_000),
        ];
        for month in 3..=12 {
            balances.push(figure("Brukskonto", &format!("2024-{month:02}"), 70_000));
        }
        balances.push(figure("Girokonto", "2024-02", -100_00));
        for month in 3..=12 {
            balances.push(figure("Girokonto", &format!("2024-{month:02}"), -300_00));
        }
        let units = (3..=12)
            .map(|month| figure("Fonds", &format!("2024-{month:02}"), 2_000_000))
            .collect();
        Figures {
            balances,
            units,
            category_totals: vec![figure("Haushalt:Lebensmittel (NOK)", "2024", -45_000)],
        }
    }

    fn upload() -> Upload {
        Upload {
            history: history(),
            figures: figures(),
        }
    }

    #[tokio::test]
    async fn a_history_that_matches_its_figures_replaces_the_ledgers_content() {
        let (app, ledger, key, _data) = app().await;

        let (status, body) = send(&app, Some(&key), &upload()).await;

        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert!(differences(&figures(), &ledger_figures(&ledger).await.unwrap()).is_empty());
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn every_run_replaces_all_data() {
        let (app, ledger, key, _data) = app().await;
        send(&app, Some(&key), &upload()).await;

        // The second run has only the groceries: nothing of the first stays.
        let mut second = upload();
        second.history.transactions.truncate(1);
        second.history.prices.clear();
        second.figures = Figures {
            balances: (1..=12)
                .map(|month| figure("Brukskonto", &format!("2024-{month:02}"), -45_000))
                .collect(),
            units: vec![],
            category_totals: vec![figure("Haushalt:Lebensmittel (NOK)", "2024", -45_000)],
        };
        let (status, body) = send(&app, Some(&key), &second).await;

        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let stored = ledger_figures(&ledger).await.unwrap();
        assert!(
            differences(&second.figures, &stored).is_empty(),
            "{stored:?}"
        );
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn on_any_difference_nothing_is_replaced_and_the_differences_are_named() {
        let (app, ledger, key, _data) = app().await;
        send(&app, Some(&key), &upload()).await;

        // KMyMoney says the groceries were 450.01, and the fund 2.5 units.
        let mut wrong = upload();
        wrong.figures.balances[0].value = -45_001;
        wrong.figures.units[9].value = 2_500_000;
        wrong.figures.category_totals[0].value = -45_001;
        let (status, body) = send(&app, Some(&key), &wrong).await;

        assert_eq!(status, StatusCode::CONFLICT);
        let refusal: Refusal = serde_json::from_str(&body).unwrap();
        assert_eq!(
            refusal.differences,
            vec![
                Difference {
                    kind: FigureKind::Balance,
                    of: "Brukskonto".into(),
                    period: "2024-01".into(),
                    expected: -45_001,
                    actual: -45_000,
                },
                Difference {
                    kind: FigureKind::Units,
                    of: "Fonds".into(),
                    period: "2024-12".into(),
                    expected: 2_500_000,
                    actual: 2_000_000,
                },
                Difference {
                    kind: FigureKind::CategoryTotal,
                    of: "Haushalt:Lebensmittel (NOK)".into(),
                    period: "2024".into(),
                    expected: -45_001,
                    actual: -45_000,
                },
            ]
        );
        // The first run's history is still there.
        let stored = ledger_figures(&ledger).await.unwrap();
        assert!(differences(&figures(), &stored).is_empty(), "{stored:?}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_history_that_breaks_the_rules_is_refused_and_nothing_replaced() {
        let (app, ledger, key, _data) = app().await;
        send(&app, Some(&key), &upload()).await;

        let mut after_cutover = upload();
        after_cutover.history.transactions[0].date = "2025-01-01".into();
        let mut no_norwegian_name = upload();
        no_norwegian_name.history.categories[1].name_no = " ".into();
        let mut under_one_after = upload();
        under_one_after.history.categories.push(Category {
            name_de: "Brot".into(),
            name_no: "Brød".into(),
            parent: Some(2),
        });
        let mut unknown_account = upload();
        unknown_account.history.transactions[0].legs[0].account = 3;
        let mut unknown_category = upload();
        unknown_category.history.transactions[0].splits[0].category = 2;
        let mut not_a_date = upload();
        not_a_date.history.transactions[0].date = "15.01.2024".into();
        let mut two_accounts_alike = upload();
        two_accounts_alike.history.accounts[1].name = "Brukskonto".into();
        let mut two_categories_alike = upload();
        two_categories_alike.history.categories.push(Category {
            name_de: "Brot".into(),
            name_no: "Matvarer".into(),
            parent: Some(0),
        });

        for (case, wrong) in [
            ("after the cutover", after_cutover),
            ("no Norwegian name", no_norwegian_name),
            ("under one listed after", under_one_after),
            ("unknown account", unknown_account),
            ("unknown category", unknown_category),
            ("not a date", not_a_date),
            ("two accounts alike", two_accounts_alike),
            ("two categories alike", two_categories_alike),
        ] {
            let (status, body) = send(&app, Some(&key), &wrong).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{case}: {body}");
        }
        let stored = ledger_figures(&ledger).await.unwrap();
        assert!(differences(&figures(), &stored).is_empty(), "{stored:?}");
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn categories_nest_to_any_depth_and_their_totals_are_named_in_full() {
        let (app, ledger, key, _data) = app().await;
        let mut deeper = upload();
        deeper.history.categories.push(Category {
            name_de: "Brot".into(),
            name_no: "Brød".into(),
            parent: Some(1),
        });
        deeper.history.transactions[0].splits[0].category = 2;
        deeper.figures.category_totals =
            vec![figure("Haushalt:Lebensmittel:Brot (NOK)", "2024", -45_000)];

        let (status, body) = send(&app, Some(&key), &deeper).await;

        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let stored = ledger_figures(&ledger).await.unwrap();
        assert!(
            differences(&deeper.figures, &stored).is_empty(),
            "{stored:?}"
        );
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_conversion_wants_the_api_key() {
        let (app, ledger, key, _data) = app().await;
        let (head, last) = key.split_at(key.len() - 1);
        let wrong = format!("{head}{}", if last == "0" { "1" } else { "0" });

        for key in [None, Some(wrong.as_str()), Some("")] {
            let (status, _) = send(&app, key, &upload()).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{key:?}");
        }
        assert_eq!(ledger_figures(&ledger).await.unwrap(), Figures::default());
        ledger.close().await.unwrap();
    }
}
