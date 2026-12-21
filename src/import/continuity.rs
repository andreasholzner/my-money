//! Continuity between statements (US-32): each imported statement's opening
//! balance must be the closing balance of the account's statement before it,
//! by period. Worked out anew from the statements as they are, so importing,
//! replacing or reading one again checks its neighbours too.

use std::collections::HashMap;

use my_money_types::{Discontinuity, Money};

use crate::archive;
use crate::ledger::Ledger;

/// One of an account's statements, as far as continuity goes.
#[derive(Debug, Clone)]
pub struct Statement<'a> {
    /// The document's id.
    pub id: i64,
    /// Its period, `YYYY-MM-DD`; no start for an account's first statement.
    pub start: Option<&'a str>,
    pub end: &'a str,
    /// `None` if its importer could not read it in full: it holds its place
    /// between the others, its balances unknown.
    pub balances: Option<Balances>,
}

/// A statement's opening and closing balance, in minor units.
#[derive(Debug, Clone, Copy)]
pub struct Balances {
    pub opening: i64,
    pub closing: i64,
}

/// A statement whose opening balance is not the closing balance of the
/// statement before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Break {
    /// The later statement's document id: it is the one flagged.
    pub statement: i64,
    /// The document id of the statement before it.
    pub previous: i64,
    /// Its opening balance less the previous one's closing balance.
    pub difference: i64,
}

/// The breaks between `statements`, all of one account and none set aside,
/// oldest first. The first has no statement before it; one next to a
/// statement whose balances are unknown is not checked against it.
pub fn breaks(statements: &[Statement]) -> Vec<Break> {
    let mut statements: Vec<&Statement> = statements.iter().collect();
    statements.sort_by_key(|statement| (statement.end, statement.start, statement.id));
    statements
        .windows(2)
        .filter_map(|pair| {
            let (previous, statement) = (pair[0], pair[1]);
            let difference = statement.balances?.opening - previous.balances?.closing;
            (difference != 0).then_some(Break {
                statement: statement.id,
                previous: previous.id,
                difference,
            })
        })
        .collect()
}

/// What an importer read of a statement, as recorded, as far as continuity
/// goes.
#[derive(sqlx::FromRow)]
struct Read {
    document_id: i64,
    currency: Option<String>,
    opening: Option<i64>,
    closing: Option<i64>,
}

/// How the statement `document`, imported to `account`, misses the
/// closing balance of the account's statement before it; `None` if it does
/// not. Every statement an importer read for the account takes part, one
/// not read in full with its balances unknown; one set aside (US-27),
/// replaced or overlapping another, has nothing read recorded.
pub(super) async fn discontinuity(
    ledger: &Ledger,
    document: i64,
    account: i64,
) -> sqlx::Result<Option<Discontinuity>> {
    let read: HashMap<i64, Read> = sqlx::query_as::<_, Read>(
        "SELECT document_id, currency, opening, closing FROM statement_import \
         WHERE account_id = ? AND importer IS NOT NULL",
    )
    .bind(account)
    .fetch_all(ledger.pool())
    .await?
    .into_iter()
    .map(|read| (read.document_id, read))
    .collect();
    let placed = archive::filed(ledger).await?;
    let documents: Vec<&archive::Document> = placed
        .iter()
        .map(|placed| &placed.document)
        .filter(|document| read.contains_key(&document.id))
        .collect();
    let statements: Vec<Statement> = documents
        .iter()
        .filter_map(|document| {
            let read = &read[&document.id];
            Some(Statement {
                id: document.id,
                start: document.period_start.as_deref(),
                end: document.period_end.as_deref()?,
                balances: read
                    .opening
                    .zip(read.closing)
                    .map(|(opening, closing)| Balances { opening, closing }),
            })
        })
        .collect();
    let Some(found) = breaks(&statements)
        .into_iter()
        .find(|found| found.statement == document)
    else {
        return Ok(None);
    };
    let previous = documents
        .iter()
        .find(|document| document.id == found.previous)
        .expect("among the statements")
        .as_other_statement();
    Ok(read[&document]
        .currency
        .clone()
        .map(|currency| Discontinuity {
            previous,
            difference: Money {
                currency,
                amount: found.difference,
            },
        }))
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    fn statement<'a>(
        id: i64,
        start: &'a str,
        end: &'a str,
        opening: i64,
        closing: i64,
    ) -> Statement<'a> {
        Statement {
            id,
            start: Some(start),
            end,
            balances: Some(Balances { opening, closing }),
        }
    }

    #[test]
    fn statements_each_opening_with_the_previous_closing_balance_have_no_break() {
        let statements = [
            statement(1, "2025-01-01", "2025-01-31", 100_00, 150_00),
            statement(2, "2025-02-01", "2025-02-28", 150_00, 90_00),
            statement(3, "2025-03-01", "2025-03-31", 90_00, 120_00),
        ];

        assert_eq!(breaks(&statements), vec![]);
    }

    #[test]
    fn a_statement_opening_with_another_balance_than_the_one_before_it_by_period_is_a_break_on_the_later()
     {
        // Uploaded out of order: March's first.
        let statements = [
            statement(7, "2025-03-01", "2025-03-31", 90_00, 120_00),
            statement(8, "2025-01-01", "2025-01-31", 100_00, 150_00),
            statement(9, "2025-02-01", "2025-02-28", 150_01, 95_00),
        ];

        assert_eq!(
            breaks(&statements),
            vec![
                Break {
                    statement: 9,
                    previous: 8,
                    difference: 1,
                },
                Break {
                    statement: 7,
                    previous: 9,
                    difference: -5_00,
                },
            ]
        );
    }

    #[test]
    fn a_statement_whose_balances_are_unknown_holds_its_place() {
        let mut statements = [
            statement(1, "2025-01-01", "2025-01-31", 100_00, 150_00),
            statement(2, "2025-02-01", "2025-02-28", 150_00, 90_00),
            statement(3, "2025-03-01", "2025-03-31", 90_00, 120_00),
        ];
        statements[1].balances = None;

        assert_eq!(breaks(&statements), vec![]);
    }
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod http_tests {
    use crate::test_app::*;
    use my_money_types::{
        ArchivedDocument, Discontinuity, Money, OtherStatement, Period, StatementImport,
        document_path,
    };

    // The DNB current account's sample is January's: 12.345,67 to
    // 33.952,25, its transactions adding up.

    /// February's statement of the DNB current account, opening with
    /// `opening` and closing with `closing`: January's sample, its period
    /// and balances changed.
    fn february(opening: &str, closing: &str) -> Vec<u8> {
        changed_all(
            "dnb-current",
            &[
                ("Ny saldo per 31.01.2025", "Ny saldo per 28.02.2025"),
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 31.01.2025",
                ),
                ("NOK 33.952,25", closing),
                ("NOK 12.345,67", opening),
            ],
        )
    }

    /// February's, opening a cent above January's closing balance.
    fn february_a_cent_off() -> Vec<u8> {
        february("NOK 33.952,26", "NOK 55.558,84")
    }

    /// March's statement, continuing February's of
    /// [`february`]`("NOK 33.952,25", "NOK 55.558,83")`.
    fn march() -> Vec<u8> {
        changed_all(
            "dnb-current",
            &[
                ("Ny saldo per 31.01.2025", "Ny saldo per 31.03.2025"),
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 28.02.2025",
                ),
                ("NOK 33.952,25", "NOK 77.165,41"),
                ("NOK 12.345,67", "NOK 55.558,83"),
            ],
        )
    }

    /// How the statement `pdf` shows it misses the statement before it.
    async fn discontinuity(app: &App, pdf: &[u8]) -> Option<Discontinuity> {
        let opened: ArchivedDocument = get_json(app, &document_path(id_of(app, pdf).await)).await;
        match opened.import.expect("read by an importer") {
            StatementImport::Imported { discontinuity, .. } => discontinuity,
            other => panic!("not imported: {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_statement_opening_with_another_balance_than_the_one_before_it_closed_is_flagged() {
        let app = app(&history(accounts())).await;
        let january = sample("dnb-current");
        let february = february_a_cent_off();

        upload(
            &app,
            &[("januar.pdf", &january), ("februar.pdf", &february)],
        )
        .await;

        assert_eq!(
            discontinuity(&app, &february).await,
            Some(Discontinuity {
                previous: OtherStatement {
                    id: id_of(&app, &january).await,
                    period: Period {
                        start: Some("2025-01-01".into()),
                        end: "2025-01-31".into(),
                    },
                },
                difference: Money {
                    currency: "NOK".into(),
                    amount: 1,
                },
            })
        );
        assert_eq!(discontinuity(&app, &january).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn uploading_the_statement_missing_in_between_clears_the_flag() {
        let app = app(&history(accounts())).await;
        let march = march();
        upload(
            &app,
            &[("januar.pdf", &sample("dnb-current")), ("mars.pdf", &march)],
        )
        .await;
        assert_eq!(
            discontinuity(&app, &march)
                .await
                .map(|found| found.difference.amount),
            Some(21_606_58)
        );

        upload(
            &app,
            &[("februar.pdf", &february("NOK 33.952,25", "NOK 55.558,83"))],
        )
        .await;

        assert_eq!(discontinuity(&app, &march).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_replaced_statement_is_skipped() {
        let app = app(&history(accounts())).await;
        // Issued again later, covering December too, and uploaded first.
        let reissued = changed_all(
            "dnb-current",
            &[
                ("31.01.2025", "05.02.2025"),
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 30.11.2024",
                ),
            ],
        );
        // Its closing balance a cent off: were it not skipped, February's
        // would not continue it.
        let replaced = changed("dnb-current", "NOK 33.952,25", "NOK 33.952,24");
        let february = february("NOK 33.952,25", "NOK 55.558,83");

        upload(
            &app,
            &[
                ("januar igjen.pdf", &reissued),
                ("januar.pdf", &replaced),
                ("februar.pdf", &february),
            ],
        )
        .await;

        let opened: ArchivedDocument =
            get_json(&app, &document_path(id_of(&app, &replaced).await)).await;
        assert!(
            matches!(opened.import, Some(StatementImport::Replaced(_))),
            "{opened:?}"
        );
        assert_eq!(discontinuity(&app, &february).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_not_read_in_full_in_between_holds_its_place() {
        let app = app(&history(accounts())).await;
        let february_misprinted = changed_all(
            "dnb-current",
            &[
                ("Ny saldo per 31.01.2025", "Ny saldo per 28.02.2025"),
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 31.01.2025",
                ),
                ("NOK 33.952,25", "NOK 55.558,83"),
                ("NOK 12.345,67", "NOK 33.952,25"),
                ("03.01.25", "O3.01.25"),
            ],
        );
        let march = march();

        upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("februar.pdf", &february_misprinted),
                ("mars.pdf", &march),
            ],
        )
        .await;

        // Its opening balance is not January's closing one, but February's,
        // which is not known.
        assert_eq!(discontinuity(&app, &march).await, None);
        app.ledger.close().await.unwrap();
    }
}
