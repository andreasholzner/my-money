//! Continuity between statements (US-32): each imported statement's opening
//! balance must be the closing balance of the account's statement before it,
//! by period; and the first must continue the history from KMyMoney (US-33):
//! its balance on the last day of the history must be the account's balance
//! in the ledger that day. Worked out anew from the statements and the
//! ledger as they are, so importing, replacing or reading one again checks
//! its neighbours too, and converting again checks the first again.

use std::collections::HashMap;

use my_money_types::{AgainstKmymoney, Check, Discontinuity, Gap, Money, Suspect, Unreconciled};

use crate::archive;
use crate::history::LAST_DAY;
use crate::ledger::Ledger;
use crate::missing;

/// One of an account's statements, as far as continuity goes.
#[derive(Debug, Clone)]
pub struct Statement<'a> {
    /// The document's id.
    pub id: i64,
    /// Its period, `YYYY-MM-DD`; no start for an account's first statement.
    pub start: Option<&'a str>,
    pub end: &'a str,
    /// Its number, as printed, if its importer read one.
    pub number: Option<i64>,
    /// `None` if its importer could not read it in full: it holds its place
    /// between the others, its balances unknown.
    pub balances: Option<Balances>,
}

/// A statement's opening and closing balance, in minor units.
#[derive(Debug, Clone, Copy)]
pub struct Balances {
    pub opening: i64,
    pub closing: i64,
    /// Its balance on the last day of the history: its opening balance,
    /// plus for one starting before the cutover its transactions booked up
    /// to then. `None` if not known: an older importer read it.
    pub at_cutover: Option<i64>,
}

/// A statement whose opening balance is not the closing balance of the
/// statement before it.
#[derive(Debug, Clone, PartialEq)]
pub struct Break {
    /// The later statement's document id: it is the one flagged.
    pub statement: i64,
    /// The document id of the statement before it.
    pub previous: i64,
    /// Its opening balance less the previous one's closing balance.
    pub difference: i64,
    /// Why, most likely (US-34).
    pub likely: Option<Gap>,
}

/// `statement` as far as gaps go; `None` if its period cannot be read.
fn for_gaps(statement: &Statement) -> Option<missing::Statement> {
    Some(missing::Statement {
        start: statement.start.map(missing::day).transpose().ok()?,
        end: missing::day(statement.end).ok()?,
        number: statement.number,
    })
}

/// `statements` by period, oldest first.
fn in_order<'s, 'a>(statements: &'s [Statement<'a>]) -> Vec<&'s Statement<'a>> {
    let mut statements: Vec<&Statement> = statements.iter().collect();
    statements.sort_by_key(|statement| (statement.end, statement.start, statement.id));
    statements
}

/// The breaks between `statements`, all of one account and none set aside,
/// oldest first. The first has no statement before it; one next to a
/// statement whose balances are unknown is not checked against it.
pub fn breaks(statements: &[Statement]) -> Vec<Break> {
    in_order(statements)
        .windows(2)
        .filter_map(|pair| {
            let (previous, statement) = (pair[0], pair[1]);
            let difference = statement.balances?.opening - previous.balances?.closing;
            (difference != 0).then(|| Break {
                statement: statement.id,
                previous: previous.id,
                difference,
                likely: for_gaps(previous)
                    .zip(for_gaps(statement))
                    .and_then(|(previous, statement)| missing::gap(&previous, &statement)),
            })
        })
        .collect()
}

/// The first statement of an account, by period, whose balance on the last
/// day of the history is not the account's balance in the ledger then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgainstHistory {
    /// Its document id.
    pub statement: i64,
    /// Its balance on the last day of the history less the ledger's.
    pub difference: i64,
}

/// How the first of `statements`, all of one account and none set aside,
/// misses `ledger_balance`, the account's balance in the ledger on the last
/// day of the history; `None` if it does not, or if its balance then is
/// unknown.
pub fn against_history(statements: &[Statement], ledger_balance: i64) -> Option<AgainstHistory> {
    let first = *in_order(statements).first()?;
    let difference = first.balances?.at_cutover? - ledger_balance;
    (difference != 0).then_some(AgainstHistory {
        statement: first.id,
        difference,
    })
}

/// What an importer read of a statement, as recorded, as far as continuity
/// goes.
#[derive(sqlx::FromRow)]
struct Read {
    document_id: i64,
    number: Option<i64>,
    currency: Option<String>,
    opening: Option<i64>,
    closing: Option<i64>,
    at_cutover: Option<i64>,
}

/// How a statement continues the others of its account.
#[derive(Debug, Default, Clone)]
pub(super) struct Continuity {
    /// How it misses the closing balance of the statement before it.
    pub discontinuity: Option<Discontinuity>,
    /// How its balance on the last day of the history misses the
    /// account's in the ledger, if it is the account's first statement.
    pub against_kmymoney: Option<AgainstKmymoney>,
    /// For a statement of a depot's cash account, the securities its month
    /// does not add up for (US-82).
    pub unreconciled: Vec<Unreconciled>,
}

impl Continuity {
    /// By how much it fails `check`, if it does.
    pub fn difference(&self, check: Check) -> Option<i64> {
        match check {
            Check::Continuity => self.discontinuity.as_ref().map(|d| d.difference.amount),
            Check::Kmymoney => self.against_kmymoney.as_ref().map(|a| a.difference.amount),
        }
    }
}

/// The account's balance in the ledger on the last day of the history;
/// `None` if it has no history from KMyMoney: it was made from a statement,
/// or opened after the cutover, and starts at the opening balance of its
/// first statement.
async fn history_balance(ledger: &Ledger, account: i64) -> sqlx::Result<Option<i64>> {
    let (legs, balance): (i64, i64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(leg.amount), 0) \
         FROM leg JOIN txn ON txn.id = leg.txn_id \
         JOIN account ON account.id = leg.account_id \
         WHERE leg.account_id = ? AND txn.date <= ? AND account.from_kmymoney = 1",
    )
    .bind(account)
    .bind(LAST_DAY)
    .fetch_one(ledger.pool())
    .await?;
    Ok((legs > 0).then_some(balance))
}

/// The transaction of the account's last month in KMyMoney that makes up
/// `difference`, a statement's balance on the last day of the history less
/// the ledger's (US-34): one KMyMoney counts and the bank booked only after
/// the cutover makes the ledger's that much more. The latest, if several
/// do.
async fn in_kmymoney(
    ledger: &Ledger,
    account: i64,
    difference: i64,
) -> sqlx::Result<Option<(String, Option<String>, i64)>> {
    sqlx::query_as(
        "WITH history AS ( \
             SELECT txn.date, leg.statement_text, leg.amount, leg.id \
             FROM leg JOIN txn ON txn.id = leg.txn_id \
             WHERE leg.account_id = ? AND txn.date <= ?) \
         SELECT date, statement_text, amount FROM history \
         WHERE substr(date, 1, 7) = (SELECT substr(max(date), 1, 7) FROM history) \
           AND amount = ? \
         ORDER BY date DESC, id DESC LIMIT 1",
    )
    .bind(account)
    .bind(LAST_DAY)
    .bind(-difference)
    .fetch_optional(ledger.pool())
    .await
}

/// The reasons the owner accepted failed checks of the account's
/// statements with (US-34), by document and check (its code), with the
/// difference each holds for.
async fn accepted(
    ledger: &Ledger,
    account: i64,
) -> sqlx::Result<HashMap<(i64, String), (i64, String)>> {
    let rows: Vec<(i64, String, i64, String)> = sqlx::query_as(
        "SELECT accepted.document_id, check_kind, accepted.difference, reason \
         FROM statement_check_accepted AS accepted \
         JOIN statement_import USING (document_id) WHERE account_id = ?",
    )
    .bind(account)
    .fetch_all(ledger.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|(document, check, difference, reason)| ((document, check), (difference, reason)))
        .collect())
}

/// How each statement imported to `account` continues the others, by
/// document id: how it misses the closing balance of the account's
/// statement before it, or the history if it is the first, with the likely
/// reason and whether the owner accepted it. Every statement an importer
/// read for the account takes part, one not read in full with its balances
/// unknown; one set aside (US-27), replaced or overlapping another, has
/// nothing read recorded. Those that continue are left out.
pub(super) async fn of_account(
    ledger: &Ledger,
    account: i64,
) -> sqlx::Result<HashMap<i64, Continuity>> {
    let read: HashMap<i64, Read> = sqlx::query_as::<_, Read>(
        "SELECT document_id, number, currency, opening, closing, at_cutover \
         FROM statement_import WHERE account_id = ? AND importer IS NOT NULL",
    )
    .bind(account)
    .fetch_all(ledger.pool())
    .await?
    .into_iter()
    .map(|read| (read.document_id, read))
    .collect();
    let Some(currency) = read.values().find_map(|read| read.currency.clone()) else {
        return Ok(HashMap::new());
    };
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
                number: read.number,
                balances: read
                    .opening
                    .zip(read.closing)
                    .map(|(opening, closing)| Balances {
                        opening,
                        closing,
                        at_cutover: read.at_cutover,
                    }),
            })
        })
        .collect();
    let money = |amount| Money {
        currency: currency.clone(),
        amount,
    };
    let accepted = accepted(ledger, account).await?;
    // The owner's reason, if they accepted the check failing by
    // `difference`.
    let accepted_at = |document: i64, check: Check, difference: i64| {
        accepted
            .get(&(document, check.code().to_string()))
            .filter(|(at, _)| *at == difference)
            .map(|(_, reason)| reason.clone())
    };
    let mut found: HashMap<i64, Continuity> = HashMap::new();
    for found_break in breaks(&statements) {
        found
            .entry(found_break.statement)
            .or_default()
            .discontinuity = Some(Discontinuity {
            previous: documents
                .iter()
                .find(|document| document.id == found_break.previous)
                .expect("among the statements")
                .as_other_statement(),
            difference: money(found_break.difference),
            likely: found_break.likely,
            accepted: accepted_at(
                found_break.statement,
                Check::Continuity,
                found_break.difference,
            ),
        });
    }
    // Statements of the whole history replace KMyMoney's transactions of
    // the account (US-82): there is no balance of its own to check them
    // against.
    let whole = documents
        .iter()
        .any(|document| super::whole_history::of_whole_history(document));
    if !whole
        && let Some(history) = history_balance(ledger, account).await?
        && let Some(against) = against_history(&statements, history)
    {
        let in_kmymoney = in_kmymoney(ledger, account, against.difference).await?.map(
            |(date, statement_text, amount)| Suspect {
                date,
                statement_text,
                amount: money(amount),
            },
        );
        found.entry(against.statement).or_default().against_kmymoney = Some(AgainstKmymoney {
            difference: money(against.difference),
            in_kmymoney,
            accepted: accepted_at(against.statement, Check::Kmymoney, against.difference),
        });
    }
    let unreconciled: Vec<(i64, String, String, i64, i64)> = sqlx::query_as(
        "SELECT document_id, name, isin, difference, unknown FROM statement_unreconciled \
         WHERE document_id IN (SELECT document_id FROM statement_import WHERE account_id = ?) \
         ORDER BY document_id, name, isin",
    )
    .bind(account)
    .fetch_all(ledger.pool())
    .await?;
    for (document, security, isin, difference, unknown) in unreconciled {
        found
            .entry(document)
            .or_default()
            .unreconciled
            .push(Unreconciled {
                security,
                isin,
                difference,
                unknown: unknown as u64,
            });
    }
    Ok(found)
}

/// How the statement `document`, imported to `account`, continues the
/// others: see [`of_account`].
pub(super) async fn continuity(
    ledger: &Ledger,
    document: i64,
    account: i64,
) -> sqlx::Result<Continuity> {
    Ok(of_account(ledger, account)
        .await?
        .remove(&document)
        .unwrap_or_default())
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;
    use my_money_types::{Numbers, Period};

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
            number: None,
            balances: Some(Balances {
                opening,
                closing,
                at_cutover: Some(opening),
            }),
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
                    likely: None,
                },
                Break {
                    statement: 7,
                    previous: 9,
                    difference: -5_00,
                    likely: None,
                },
            ]
        );
    }

    #[test]
    fn a_break_after_days_and_numbers_no_statement_has_is_likely_a_statement_missing() {
        let mut january = statement(1, "2025-01-01", "2025-01-31", 100_00, 150_00);
        january.number = Some(1);
        let mut march = statement(3, "2025-03-01", "2025-03-31", 90_00, 120_00);
        march.number = Some(3);

        assert_eq!(
            breaks(&[january, march])[0].likely,
            Some(Gap::Missing {
                days: Some(Period {
                    start: Some("2025-02-01".into()),
                    end: "2025-02-28".into(),
                }),
                numbers: Some(Numbers { first: 2, last: 2 }),
            })
        );
    }

    #[test]
    fn a_break_between_overlapping_periods_is_likely_the_overlap() {
        let statements = [
            statement(1, "2025-01-01", "2025-01-31", 100_00, 150_00),
            statement(2, "2025-01-20", "2025-02-28", 140_00, 90_00),
        ];

        assert_eq!(breaks(&statements)[0].likely, Some(Gap::Overlap));
    }

    #[test]
    fn a_break_between_statements_following_each_other_has_no_likely_reason() {
        let statements = [
            statement(1, "2025-01-01", "2025-01-31", 100_00, 150_00),
            statement(2, "2025-02-01", "2025-02-28", 140_00, 90_00),
        ];

        assert_eq!(breaks(&statements)[0].likely, None);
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

    #[test]
    fn the_first_statement_by_period_is_checked_against_the_history_by_its_balance_on_the_last_day_of_it()
     {
        // Uploaded out of order: February's first. January's starts in
        // December: 80,00 then, 100,00 on 31.12.2024.
        let mut january = statement(8, "2024-12-01", "2025-01-31", 80_00, 150_00);
        january.balances.as_mut().unwrap().at_cutover = Some(100_00);
        let statements = [
            statement(7, "2025-02-01", "2025-02-28", 150_00, 90_00),
            january,
        ];

        assert_eq!(against_history(&statements, 100_00), None);
        assert_eq!(
            against_history(&statements, 99_99),
            Some(AgainstHistory {
                statement: 8,
                difference: 1,
            })
        );
    }

    #[test]
    fn a_first_statement_whose_balance_on_the_last_day_of_the_history_is_unknown_is_not_checked() {
        let mut statements = [
            statement(1, "2025-01-01", "2025-01-31", 100_00, 150_00),
            statement(2, "2025-02-01", "2025-02-28", 150_00, 90_00),
        ];
        statements[0].balances.as_mut().unwrap().at_cutover = None;
        assert_eq!(against_history(&statements, 0), None);

        statements[0].balances = None;
        assert_eq!(against_history(&statements, 0), None);
    }
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod http_tests {
    use crate::history::{History, Leg, Transaction};
    use crate::test_app::*;
    use axum::http::StatusCode;
    use my_money_types::{
        AgainstKmymoney, ArchivedDocument, Check, Discontinuity, Gap, Money, OtherStatement,
        Period, StatementImport, Suspect, accepted_path, document_path,
    };

    fn nok(amount: i64) -> Money {
        Money {
            currency: "NOK".into(),
            amount,
        }
    }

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

    /// The owner's accounts, the DNB current account with history from
    /// KMyMoney up to `balance` on 31.12.2024, in two transactions.
    fn history_up_to(balance: i64) -> History {
        let paid = |date: &str, amount| Transaction {
            date: date.into(),
            payee: None,
            legs: vec![Leg {
                account: 0,
                amount,
                statement_text: None,
            }],
            splits: vec![],
            trades: vec![],
            opening: false,
        };
        History {
            transactions: vec![
                paid("2010-05-01", 20_000_00),
                paid("2024-12-31", balance - 20_000_00),
            ],
            ..history(accounts())
        }
    }

    /// By how much the statement `pdf` shows it misses KMyMoney's balance,
    /// in cents of NOK.
    async fn against_kmymoney(app: &App, pdf: &[u8]) -> Option<i64> {
        let opened: ArchivedDocument = get_json(app, &document_path(id_of(app, pdf).await)).await;
        match opened.import.expect("read by an importer") {
            StatementImport::Imported {
                against_kmymoney, ..
            } => against_kmymoney.map(|against| {
                assert_eq!(against.difference.currency, "NOK");
                against.difference.amount
            }),
            other => panic!("not imported: {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_first_statement_opening_with_another_balance_than_kmymoneys_on_the_last_day_is_flagged()
     {
        // January's opens with 12.345,67.
        let app = app(&history_up_to(12_345_66)).await;
        let january = sample("dnb-current");
        let february = february("NOK 33.952,25", "NOK 55.558,83");

        upload(
            &app,
            &[("februar.pdf", &february), ("januar.pdf", &january)],
        )
        .await;

        assert_eq!(against_kmymoney(&app, &january).await, Some(1));
        assert_eq!(against_kmymoney(&app, &february).await, None);
        app.ledger.close().await.unwrap();
    }

    /// January's statement of the DNB current account starting in
    /// December, its first card payment of 43,00 then: 12.302,67 on
    /// 31.12.2024.
    fn straddling() -> Vec<u8> {
        changed_all(
            "dnb-current",
            &[
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 30.11.2024",
                ),
                ("01.01.25  03.01.25", "01.12.24  03.12.24"),
            ],
        )
    }

    #[tokio::test]
    async fn an_account_made_from_a_statement_starting_before_the_cutover_is_not_checked() {
        let mut accounts = accounts();
        accounts.remove(0);
        let app = app(&history(accounts)).await;
        let straddling = straddling();
        upload(&app, &[("januar.pdf", &straddling)]).await;

        // Its number belongs to no account: it starts at the statement's
        // opening balance, on 30.11.2024.
        let filed = file_as_proposed(&app, &straddling, |new| new.name = "Brukskonto".into()).await;
        assert_eq!(filed.0, axum::http::StatusCode::NO_CONTENT);

        assert_eq!(against_kmymoney(&app, &straddling).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_first_statement_starting_before_the_cutover_counts_its_transactions_up_to_the_last_day()
     {
        let straddling = straddling();
        let app = app(&history_up_to(12_302_67)).await;

        upload(&app, &[("januar.pdf", &straddling)]).await;

        assert_eq!(against_kmymoney(&app, &straddling).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn converting_again_checks_the_first_statement_again() {
        let app = app(&history_up_to(12_345_66)).await;
        let january = sample("dnb-current");
        upload(&app, &[("januar.pdf", &january)]).await;
        assert_eq!(against_kmymoney(&app, &january).await, Some(1));

        crate::conversion::put(&app.ledger, &history_up_to(12_345_67))
            .await
            .unwrap();
        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(against_kmymoney(&app, &january).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_account_without_history_from_kmymoney_starts_at_its_first_statement_unchecked() {
        let app = app(&history(accounts())).await;
        let january = sample("dnb-current");

        upload(&app, &[("januar.pdf", &january)]).await;

        assert_eq!(against_kmymoney(&app, &january).await, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_imported_before_the_check_is_read_again_to_check_it() {
        let app = app(&history_up_to(12_345_66)).await;
        let january = sample("dnb-current");
        upload(&app, &[("januar.pdf", &january)]).await;
        // As it was imported before the check was there.
        sqlx::query("UPDATE statement_import SET at_cutover = NULL")
            .execute(app.ledger.pool())
            .await
            .unwrap();
        assert_eq!(against_kmymoney(&app, &january).await, None);

        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(against_kmymoney(&app, &january).await, Some(1));
        app.ledger.close().await.unwrap();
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
                likely: None,
                accepted: None,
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
        let flagged = discontinuity(&app, &march).await.unwrap();
        assert_eq!(flagged.difference.amount, 21_606_58);
        assert_eq!(
            flagged.likely,
            Some(Gap::Missing {
                days: Some(Period {
                    start: Some("2025-02-01".into()),
                    end: "2025-02-28".into(),
                }),
                numbers: None,
            })
        );

        upload(
            &app,
            &[("februar.pdf", &february("NOK 33.952,25", "NOK 55.558,83"))],
        )
        .await;

        assert_eq!(discontinuity(&app, &march).await, None);
        app.ledger.close().await.unwrap();
    }

    /// How the statement `pdf` shows it misses KMyMoney's balance.
    async fn against(app: &App, pdf: &[u8]) -> Option<AgainstKmymoney> {
        let opened: ArchivedDocument = get_json(app, &document_path(id_of(app, pdf).await)).await;
        match opened.import.expect("read by an importer") {
            StatementImport::Imported {
                against_kmymoney, ..
            } => against_kmymoney,
            other => panic!("not imported: {other:?}"),
        }
    }

    /// Whether the statement `pdf` is flagged (US-34).
    async fn flagged(app: &App, pdf: &[u8]) -> bool {
        let opened: ArchivedDocument = get_json(app, &document_path(id_of(app, pdf).await)).await;
        opened.import.expect("read by an importer").flagged()
    }

    /// Accepts the statement `pdf` failing `check` with `reason`.
    async fn accept(app: &App, pdf: &[u8], check: Check, reason: &str) -> StatusCode {
        request(
            app,
            "PUT",
            &accepted_path(id_of(app, pdf).await, check),
            Some(&serde_json::json!({ "reason": reason })),
        )
        .await
        .status()
    }

    #[tokio::test]
    async fn a_difference_to_kmymoney_of_one_transaction_of_its_last_month_names_it() {
        // KMyMoney has January's first card payment, 43,00, on 30.12.2024.
        let mut history = history_up_to(12_345_67);
        history.transactions.push(Transaction {
            date: "2024-12-30".into(),
            payee: None,
            legs: vec![Leg {
                account: 0,
                amount: -43_00,
                statement_text: Some("Billett".into()),
            }],
            splits: vec![],
            trades: vec![],
            opening: false,
        });
        let app = app(&history).await;
        let january = sample("dnb-current");

        upload(&app, &[("januar.pdf", &january)]).await;

        assert_eq!(
            against(&app, &january).await,
            Some(AgainstKmymoney {
                difference: nok(43_00),
                in_kmymoney: Some(Suspect {
                    date: "2024-12-30".into(),
                    statement_text: Some("Billett".into()),
                    amount: nok(-43_00),
                }),
                accepted: None,
            })
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_difference_to_kmymoney_of_no_transaction_names_none() {
        let app = app(&history_up_to(12_345_66)).await;
        let january = sample("dnb-current");

        upload(&app, &[("januar.pdf", &january)]).await;

        assert_eq!(against(&app, &january).await.unwrap().in_kmymoney, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_failed_continuity_check_accepted_with_a_reason_is_no_longer_flagged_until_taken_back()
     {
        let app = app(&history(accounts())).await;
        let march = march();
        upload(
            &app,
            &[("januar.pdf", &sample("dnb-current")), ("mars.pdf", &march)],
        )
        .await;
        assert!(flagged(&app, &march).await);

        let status = accept(
            &app,
            &march,
            Check::Continuity,
            "DNB issued no statement for February",
        )
        .await;

        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(!flagged(&app, &march).await);
        assert_eq!(
            discontinuity(&app, &march)
                .await
                .unwrap()
                .accepted
                .as_deref(),
            Some("DNB issued no statement for February")
        );

        let taken_back = request(
            &app,
            "DELETE",
            &accepted_path(id_of(&app, &march).await, Check::Continuity),
            None,
        )
        .await;

        assert_eq!(taken_back.status(), StatusCode::NO_CONTENT);
        assert!(flagged(&app, &march).await);
        assert_eq!(discontinuity(&app, &march).await.unwrap().accepted, None);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_check_against_kmymoney_accepted_is_flagged_again_once_it_fails_by_another_difference()
     {
        let app = app(&history_up_to(12_345_66)).await;
        let january = sample("dnb-current");
        upload(&app, &[("januar.pdf", &january)]).await;

        let status = accept(
            &app,
            &january,
            Check::Kmymoney,
            "An old difference in KMyMoney",
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(!flagged(&app, &january).await);

        crate::conversion::put(&app.ledger, &history_up_to(12_345_65))
            .await
            .unwrap();
        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert!(flagged(&app, &january).await);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_check_that_passes_or_a_reason_left_empty_cannot_be_accepted() {
        let app = app(&history(accounts())).await;
        let january = sample("dnb-current");
        let march = march();
        upload(&app, &[("januar.pdf", &january), ("mars.pdf", &march)]).await;

        assert_eq!(
            accept(&app, &january, Check::Continuity, "Nothing wrong").await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            accept(&app, &march, Check::Kmymoney, "Not its check").await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            accept(&app, &march, Check::Continuity, "  ").await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert!(flagged(&app, &march).await);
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
