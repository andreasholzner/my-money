//! Importing a statement only once (US-27): of the statements of an account
//! that could be imported, one is set aside when a later issued statement of
//! the account covers its whole period, which replaces it; or when its
//! period overlaps in part that of one in the ledger, which stays there.

use std::collections::HashMap;

/// A statement of the account that could be imported: one in the ledger, or
/// one its importer reads in full.
#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    /// The document's id: the lower, the earlier it was uploaded.
    pub id: i64,
    /// Its period, `YYYY-MM-DD`, both days included; no start for an
    /// account's first statement.
    pub start: Option<&'a str>,
    pub end: &'a str,
    /// The day it was issued, `YYYY-MM-DD`.
    pub issued: &'a str,
    /// Whether its transactions are in the ledger.
    pub in_ledger: bool,
}

impl Candidate<'_> {
    /// Whether its period holds all of `other`'s.
    fn covers(&self, other: &Candidate) -> bool {
        let starts_before = match (self.start, other.start) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(mine), Some(theirs)) => mine <= theirs,
        };
        starts_before && other.end <= self.end
    }

    /// Whether its period and `other`'s have a day in common.
    fn overlaps(&self, other: &Candidate) -> bool {
        self.start.is_none_or(|start| start <= other.end)
            && other.start.is_none_or(|start| start <= self.end)
    }
}

/// Why a statement is set aside, naming the other statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetAside {
    /// This later issued statement covers its whole period.
    ReplacedBy(i64),
    /// Its period overlaps in part this one's, which stays in the ledger.
    Overlaps(i64),
}

impl SetAside {
    /// The other statement's document id.
    pub fn other(self) -> i64 {
        match self {
            SetAside::ReplacedBy(id) | SetAside::Overlaps(id) => id,
        }
    }
}

/// The statements among `candidates`, all of one account, that are set
/// aside, and why. A statement is replaced by the latest issued of those
/// issued after it that cover its period. Of the others, those in the ledger
/// or replacing one there come first, then the rest as uploaded; one
/// overlapping a statement before it that is not set aside is set aside
/// itself.
pub fn set_aside(candidates: &[Candidate]) -> HashMap<i64, SetAside> {
    let mut aside = HashMap::new();
    for statement in candidates {
        let newest = candidates
            .iter()
            .filter(|other| other.issued > statement.issued && other.covers(statement))
            .max_by_key(|other| (other.issued, other.id));
        if let Some(newest) = newest {
            aside.insert(statement.id, SetAside::ReplacedBy(newest.id));
        }
    }
    let replaces_one_in_ledger = |statement: &Candidate| {
        candidates.iter().any(|other| {
            other.in_ledger && aside.get(&other.id) == Some(&SetAside::ReplacedBy(statement.id))
        })
    };
    let mut in_turn: Vec<(bool, &Candidate)> = candidates
        .iter()
        .filter(|statement| !aside.contains_key(&statement.id))
        .map(|statement| {
            let first = statement.in_ledger || replaces_one_in_ledger(statement);
            (!first, statement)
        })
        .collect();
    in_turn.sort_by_key(|(later, statement)| (*later, statement.id));
    let mut kept: Vec<&Candidate> = Vec::new();
    for (_, statement) in in_turn {
        match kept.iter().find(|before| before.overlaps(statement)) {
            Some(before) => {
                aside.insert(statement.id, SetAside::Overlaps(before.id));
            }
            None => kept.push(statement),
        }
    }
    aside
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use crate::test_app::*;
    use axum::http::StatusCode;
    use my_money_types::{
        ArchivedDocument, GoneTransaction, ImportProblem, Interpretation, NOT_IMPORTED_PATH,
        NotImported, OtherStatement, Outcome, Overview, Period, ReadTransaction, StatementImport,
        THINGS_TO_DO_PATH, ThingToDo, ThingsToDo, TransactionPage, document_path,
        transactions_path,
    };

    /// DNB's January statement, issued on 31.01.2025.
    fn january() -> Vec<u8> {
        sample("dnb-current")
    }

    /// DNB's statement over December and January, issued on 05.02.2025: a
    /// correction of January's, one of its statement texts changed.
    fn december_and_january() -> Vec<u8> {
        changed_all(
            "dnb-current",
            &[
                ("31.01.2025", "05.02.2025"),
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 30.11.2024",
                ),
                ("Blaa Rock Cafe AS", "Blaa Rock Kafe AS"),
            ],
        )
    }

    /// The id of the account named `name`.
    async fn account_id(app: &App, name: &str) -> i64 {
        let overview: Overview = get_json(app, my_money_types::OVERVIEW_PATH).await;
        overview
            .accounts()
            .find(|account| account.name == name)
            .unwrap_or_else(|| panic!("no account {name}"))
            .id
    }

    /// The first page of the account's transactions, newest first.
    async fn transactions(app: &App, name: &str) -> TransactionPage {
        get_json(app, &transactions_path(account_id(app, name).await)).await
    }

    /// The statement texts of the account's transactions, newest first.
    async fn texts(app: &App, name: &str) -> Vec<String> {
        transactions(app, name)
            .await
            .rows
            .into_iter()
            .map(|row| row.statement_text.unwrap_or_default())
            .collect()
    }

    /// What the archive says was made of the statement `pdf`.
    async fn import_of(app: &App, pdf: &[u8]) -> Option<StatementImport> {
        let opened: ArchivedDocument = get_json(app, &document_path(id_of(app, pdf).await)).await;
        opened.import
    }

    /// The period from `start` to `end`.
    fn period(start: &str, end: &str) -> Period {
        Period {
            start: Some(start.into()),
            end: end.into(),
        }
    }

    #[tokio::test]
    async fn uploading_a_batch_again_changes_nothing_in_the_ledger() {
        let app = app(&history(accounts())).await;
        let batch: [(&str, &[u8]); 3] = [
            ("januar.pdf", &january()),
            ("n26.pdf", &sample("n26")),
            ("dkb.pdf", &sample("dkb-turn")),
        ];
        upload(&app, &batch).await;
        let before = (
            transactions(&app, "DNB brukskonto").await,
            transactions(&app, "N26 Konto").await,
            transactions(&app, "DKB-Cash").await,
        );

        let lines = upload(&app, &batch).await;

        assert!(
            lines
                .iter()
                .all(|line| matches!(line.outcome, Outcome::AlreadyThere { .. })),
            "{lines:?}"
        );
        let after = (
            transactions(&app, "DNB brukskonto").await,
            transactions(&app, "N26 Konto").await,
            transactions(&app, "DKB-Cash").await,
        );
        assert_eq!(after, before);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_later_statement_covering_an_imported_one_replaces_it() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &january())]).await;

        let lines = upload(&app, &[("rettet.pdf", &december_and_january())]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 18,
                    ..
                }
            ),
            "{lines:?}"
        );
        let texts = texts(&app, "DNB brukskonto").await;
        assert_eq!(texts.len(), 18);
        assert!(
            texts.contains(&"Visa\nBlaa Rock Kafe AS".to_string()),
            "{texts:?}"
        );
        assert!(
            !texts.contains(&"Visa\nBlaa Rock Cafe AS".to_string()),
            "{texts:?}"
        );
        assert_eq!(
            import_of(&app, &january()).await,
            Some(StatementImport::Replaced(OtherStatement {
                id: id_of(&app, &december_and_january()).await,
                period: period("2024-12-01", "2025-01-31"),
            }))
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn interpretations_stay_on_the_transactions_still_there_when_a_statement_is_replaced() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &january())]).await;
        // The owner put the salary under a category, as the app will let
        // them (US-41).
        let salary = transactions(&app, "DNB brukskonto")
            .await
            .rows
            .into_iter()
            .find(|row| row.amount == 42_683_21)
            .unwrap();
        sqlx::query("INSERT INTO category (name_de, name_no) VALUES ('Gehalt', 'Lønn')")
            .execute(app.ledger.pool())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO split (txn_id, category_id, amount, currency) \
             SELECT txn_id, (SELECT max(id) FROM category), amount, 'NOK' FROM leg WHERE id = ?",
        )
        .bind(salary.id)
        .execute(app.ledger.pool())
        .await
        .unwrap();
        let categorized = transactions(&app, "DNB brukskonto")
            .await
            .rows
            .into_iter()
            .find(|row| row.amount == 42_683_21)
            .unwrap()
            .category;
        assert!(
            format!("{categorized:?}").contains("Gehalt"),
            "{categorized:?}"
        );

        upload(&app, &[("rettet.pdf", &december_and_january())]).await;

        let after = transactions(&app, "DNB brukskonto")
            .await
            .rows
            .into_iter()
            .find(|row| row.amount == 42_683_21)
            .unwrap();
        assert_eq!(after.category, categorized);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_transaction_gone_with_what_the_owner_set_on_it_is_shown_on_the_uploads_line() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &january())]).await;
        let restaurant = sqlx::query(
            "INSERT INTO category (name_de, name_no) VALUES ('Restaurant', 'Restaurant')",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap()
        .last_insert_rowid();
        let cafe = transactions(&app, "DNB brukskonto")
            .await
            .rows
            .into_iter()
            .find(|row| row.statement_text.as_deref() == Some("Visa\nBlaa Rock Cafe AS"))
            .unwrap();
        let response = request(
            &app,
            "PUT",
            &my_money_types::category_path(cafe.id),
            Some(&serde_json::json!({ "category_id": restaurant })),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);

        let lines = upload(&app, &[("rettet.pdf", &december_and_january())]).await;

        assert_eq!(
            lines[0].gone,
            [GoneTransaction {
                transaction: ReadTransaction {
                    date: cafe.date.clone(),
                    amount: cafe.amount,
                    currency: "NOK".into(),
                    statement_text: cafe.statement_text.clone(),
                    facts: cafe.facts.clone(),
                },
                interpretation: Interpretation {
                    payee: None,
                    categories: vec!["Restaurant".into()],
                },
            }]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn which_statement_is_newer_goes_by_the_date_printed_on_it_not_the_order_of_upload() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("rettet.pdf", &december_and_january())]).await;

        let lines = upload(&app, &[("januar.pdf", &january())]).await;

        let by = OtherStatement {
            id: id_of(&app, &december_and_january()).await,
            period: period("2024-12-01", "2025-01-31"),
        };
        assert!(
            matches!(&lines[0].outcome, Outcome::Replaced { by: b, .. } if *b == by),
            "{lines:?}"
        );
        let texts = texts(&app, "DNB brukskonto").await;
        assert_eq!(texts.len(), 18);
        assert!(
            texts.contains(&"Visa\nBlaa Rock Kafe AS".to_string()),
            "{texts:?}"
        );
        assert_eq!(
            import_of(&app, &january()).await,
            Some(StatementImport::Replaced(by))
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_overlapping_an_imported_one_in_part_is_filed_but_not_imported() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &january())]).await;
        let mid_january_to_mid_february = mid_january_to_mid_february();

        let lines = upload(&app, &[("overlapp.pdf", &mid_january_to_mid_february)]).await;

        let overlapped = OtherStatement {
            id: id_of(&app, &january()).await,
            period: period("2025-01-01", "2025-01-31"),
        };
        let problem = ImportProblem::Overlaps(overlapped.clone());
        assert!(
            matches!(&lines[0].outcome, Outcome::NotImported { problem: p, .. } if *p == problem),
            "{lines:?}"
        );
        assert_eq!(texts(&app, "DNB brukskonto").await.len(), 18);
        assert_eq!(
            import_of(&app, &january())
                .await
                .map(|i| matches!(i, StatementImport::Imported { .. })),
            Some(true)
        );
        assert_eq!(
            import_of(&app, &mid_january_to_mid_february).await,
            Some(StatementImport::Overlaps(overlapped))
        );
        let listed: NotImported = get_json(&app, NOT_IMPORTED_PATH).await;
        assert_eq!(
            listed
                .statements
                .iter()
                .map(|s| (s.id, &s.problem))
                .collect::<Vec<_>>(),
            [(id_of(&app, &mid_january_to_mid_february).await, &problem)]
        );
        let things: ThingsToDo = get_json(&app, THINGS_TO_DO_PATH).await;
        assert!(
            things
                .lines
                .contains(&ThingToDo::NotImported { statements: 1 })
        );
        app.ledger.close().await.unwrap();
    }

    /// DNB's statement from mid-January to mid-February, issued on
    /// 31.01.2025: it overlaps January's in part.
    fn mid_january_to_mid_february() -> Vec<u8> {
        changed_all(
            "dnb-current",
            &[
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 14.01.2025",
                ),
                ("Ny saldo per 31.01.2025", "Ny saldo per 14.02.2025"),
            ],
        )
    }

    #[tokio::test]
    async fn a_correction_wins_over_a_statement_set_aside_for_overlapping_the_one_it_replaces() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &january())]).await;
        upload(&app, &[("overlapp.pdf", &mid_january_to_mid_february())]).await;

        let lines = upload(&app, &[("rettet.pdf", &december_and_january())]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::Imported {
                    transactions: 18,
                    ..
                }
            ),
            "{lines:?}"
        );
        assert_eq!(
            import_of(&app, &mid_january_to_mid_february()).await,
            Some(StatementImport::Overlaps(OtherStatement {
                id: id_of(&app, &december_and_january()).await,
                period: period("2024-12-01", "2025-01-31"),
            }))
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_later_statement_that_cannot_be_read_in_full_replaces_nothing() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &january())]).await;
        // The correction's first card payment's booking date misprinted.
        let misprinted = changed_all(
            "dnb-current",
            &[
                ("31.01.2025", "05.02.2025"),
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 30.11.2024",
                ),
                ("03.01.25", "O3.01.25"),
            ],
        );

        let lines = upload(&app, &[("rettet.pdf", &misprinted)]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::NotImported {
                    problem: ImportProblem::Line(_),
                    ..
                }
            ),
            "{lines:?}"
        );
        assert_eq!(texts(&app, "DNB brukskonto").await.len(), 18);
        assert!(matches!(
            import_of(&app, &january()).await,
            Some(StatementImport::Imported { .. })
        ));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_overlapping_only_one_that_cannot_be_read_is_imported() {
        let app = app(&history(accounts())).await;
        let misprinted = changed_all("dnb-current", &[("03.01.25", "O3.01.25")]);
        upload(&app, &[("januar.pdf", &misprinted)]).await;

        let lines = upload(&app, &[("overlapp.pdf", &mid_january_to_mid_february())]).await;

        assert!(
            matches!(lines[0].outcome, Outcome::Imported { .. }),
            "{lines:?}"
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn statements_filed_before_their_issue_date_was_kept_have_it_read_from_the_archive() {
        let app = app(&history(accounts())).await;
        // Issued on 03.02.2025, its period ending on 31.01.2025.
        upload(&app, &[("n26.pdf", &sample("n26"))]).await;
        app.ledger
            .change(async |ledger| Ok(crate::archive::forget_issue_dates(ledger).await?))
            .await
            .unwrap();
        // Covering it, but issued earlier: no correction of it.
        let earlier = changed_all(
            "n26",
            &[
                ("03.02.2025", "02.02.2025"),
                ("01.01.2025 bis 31.01.2025", "01.12.2024 bis 31.01.2025"),
            ],
        );

        let lines = upload(&app, &[("n26 tidligere.pdf", &earlier)]).await;

        assert!(
            matches!(
                lines[0].outcome,
                Outcome::NotImported {
                    problem: ImportProblem::Overlaps(_),
                    ..
                }
            ),
            "{lines:?}"
        );
        app.ledger.close().await.unwrap();
    }
}
