//! Reading statements again (US-28): each recognized statement keeps which
//! version of its bank's recognizer read it, and each statement read for
//! import which version of its importer. After a deploy that raised one of
//! them, the things to do have a line, and one tap reads them all again
//! from the archive. The facts become what the statement now says; what the
//! owner set stays on every transaction still there (ADR-0008).

use std::collections::{BTreeSet, HashMap, HashSet};

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{
    Facts, Filing, GoneTransaction, Interpretation, Money, ReadAgain, ReadTransaction,
    StatementChange, StatementChanged, ToReadAgain,
};

use super::IMPORTERS;
use super::store::read_statements_again;
use crate::archive::{self, Document, Recorded, Source};
use crate::categorize::{AUTOMATIC_ORIGIN, PROPOSED_ORIGIN};
use crate::language::Language;
use crate::ledger::{Changing, Ledger};
use crate::recognition::{self, Bank, Recognized};

/// Whether `importer`, as recorded with a statement, is the version the
/// app has now.
pub(super) fn is_current_importer(importer: &str) -> bool {
    IMPORTERS.split(' ').any(|current| current == importer)
}

/// A statement as far as telling whether it is to be read again needs.
struct ReadBy {
    id: i64,
    bank: Option<String>,
    recognizer: Option<String>,
    importer: Option<String>,
}

impl ReadBy {
    /// Whether the recognizer of its bank changed since it was recognized.
    fn recognizer_changed(&self) -> bool {
        let current = self
            .bank
            .as_deref()
            .and_then(Bank::named)
            .map(Bank::recognizer);
        self.recognizer.as_deref() != current
    }

    /// Whether the importer that read it changed since.
    fn importer_changed(&self) -> bool {
        self.importer
            .as_deref()
            .is_some_and(|importer| !is_current_importer(importer))
    }
}

/// Every statement the app recognized, with the versions that read it.
async fn versions(ledger: &Ledger) -> sqlx::Result<Vec<ReadBy>> {
    let importers: HashMap<i64, Option<String>> =
        sqlx::query_as("SELECT document_id, importer FROM statement_import")
            .fetch_all(ledger.pool())
            .await?
            .into_iter()
            .collect();
    Ok(archive::all(ledger)
        .await?
        .into_iter()
        .map(|placed| placed.document)
        .filter(Document::is_read_statement)
        .map(|document| ReadBy {
            id: document.id,
            importer: importers.get(&document.id).cloned().flatten(),
            bank: document.bank,
            recognizer: document.recognizer,
        })
        .collect())
}

/// The statements to read again, and the banks they are of.
pub async fn to_read_again(ledger: &Ledger) -> sqlx::Result<ToReadAgain> {
    let stale: Vec<ReadBy> = versions(ledger)
        .await?
        .into_iter()
        .filter(|statement| statement.recognizer_changed() || statement.importer_changed())
        .collect();
    let banks: BTreeSet<String> = stale.iter().filter_map(|s| s.bank.clone()).collect();
    Ok(ToReadAgain {
        banks: banks.into_iter().collect(),
        statements: stale.len() as u64,
    })
}

/// The statements whose importer changed.
async fn importer_changed(ledger: &Ledger) -> sqlx::Result<HashSet<i64>> {
    Ok(versions(ledger)
        .await?
        .into_iter()
        .filter(ReadBy::importer_changed)
        .map(|statement| statement.id)
        .collect())
}

/// POST [`my_money_types::READ_AGAIN_PATH`]: reads every statement to read
/// again, and answers with what changed, categories named in `language`.
pub async fn read_again(State(ledger): State<Ledger>, language: Language) -> Response {
    match read_all_again(&ledger, language).await {
        Ok(changed) => Json(changed).into_response(),
        Err(error) => {
            tracing::error!("Reading the statements again failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Reads the statements whose recognizer changed again, refiling those now
/// recognized otherwise, then those whose importer changed or that were
/// refiled; and gives what changed in the ledger and the archive. One that
/// cannot be read from the archive stays as it was, still to read again.
async fn read_all_again(ledger: &Ledger, language: Language) -> anyhow::Result<ReadAgain> {
    ledger
        .change(async |ledger| {
            let before = Snapshot::take(ledger, language).await?;
            let mut again = recognize_again(ledger).await?;
            again.extend(importer_changed(ledger).await?);
            read_statements_again(ledger, &again).await?;
            let after = Snapshot::take(ledger, language).await?;
            Ok(after.changes_since(&before))
        })
        .await
}

/// Recognizes again each statement whose recognizer changed: one now read
/// otherwise moves to its new place in the archive, or into the list to
/// file if it is not recognized as a statement any more. Gives those that
/// moved.
async fn recognize_again(ledger: &Changing<'_>) -> anyhow::Result<HashSet<i64>> {
    let stale: HashSet<i64> = versions(ledger)
        .await?
        .into_iter()
        .filter(ReadBy::recognizer_changed)
        .map(|statement| statement.id)
        .collect();
    let mut moved = HashSet::new();
    for document in archive::all(ledger).await?.into_iter().map(|p| p.document) {
        if !stale.contains(&document.id) {
            continue;
        }
        match recognize_one_again(ledger, &document).await {
            Ok(true) => {
                moved.insert(document.id);
            }
            Ok(false) => {}
            Err(error) => tracing::error!("Recognizing {} again failed: {error:#}", document.path),
        }
    }
    Ok(moved)
}

/// Recognizes the statement `document` again; whether it moved. Only as a
/// statement: one recognized as anything else now goes into the list to
/// file (US-28).
async fn recognize_one_again(ledger: &Changing<'_>, document: &Document) -> anyhow::Result<bool> {
    let path = ledger.archive_dir().join(&document.path);
    let recognized = tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        Ok(recognition::recognize(&std::fs::read(path)?))
    })
    .await??
    .filter(|recognized| matches!(recognized, Recognized::Statement(_)));
    match archive::record(ledger, Source::Archived(document), recognized.as_ref()).await? {
        Recorded::Recorded { changed, .. } => Ok(changed),
        Recorded::AlreadyThere(_) => Ok(false),
    }
}

/// A statement as the owner sees it: how it is filed, and whether it is
/// imported.
#[derive(Debug, PartialEq)]
struct StatementState {
    filing: Option<Filing>,
    /// Its period's last day, to list it by.
    end: String,
    imported: bool,
}

/// A transaction imported from a statement, with what the owner set on it.
struct LegState {
    document: i64,
    transaction: ReadTransaction,
    interpretation: Option<Interpretation>,
}

/// The recognized statements and their transactions in the ledger, at one
/// moment.
struct Snapshot {
    statements: HashMap<i64, StatementState>,
    /// By the leg's id: a transaction kept on reading again keeps it.
    legs: HashMap<i64, LegState>,
}

/// A leg imported from a statement, as recorded.
#[derive(sqlx::FromRow)]
struct LegRow {
    id: i64,
    txn_id: i64,
    document_id: i64,
    date: String,
    amount: i64,
    currency: String,
    statement_text: Option<String>,
    payee: Option<String>,
    date_of_use: Option<String>,
    value_date: Option<String>,
    other_party: Option<String>,
    kind: Option<String>,
    bank_category: Option<String>,
    iban: Option<String>,
    bic: Option<String>,
    reference: Option<String>,
    original_amount: Option<i64>,
    original_currency: Option<String>,
    exchange_rate: Option<String>,
    card_fee: Option<i64>,
    archive_reference: Option<String>,
}

impl LegRow {
    fn facts(&self) -> Facts {
        Facts {
            date_of_use: self.date_of_use.clone(),
            value_date: self.value_date.clone(),
            other_party: self.other_party.clone(),
            kind: self.kind.clone(),
            bank_category: self.bank_category.clone(),
            iban: self.iban.clone(),
            bic: self.bic.clone(),
            reference: self.reference.clone(),
            original: match (self.original_amount, &self.original_currency) {
                (Some(amount), Some(currency)) => Some(Money {
                    currency: currency.clone(),
                    amount,
                }),
                _ => None,
            },
            exchange_rate: self.exchange_rate.clone(),
            card_fee: self.card_fee,
            archive_reference: self.archive_reference.clone(),
        }
    }
}

impl Snapshot {
    async fn take(ledger: &Ledger, language: Language) -> anyhow::Result<Snapshot> {
        let mut documents = archive::all(ledger).await?;
        documents.retain(|placed| placed.document.is_statement());
        let imported: HashSet<i64> = sqlx::query_scalar(
            "SELECT document_id FROM statement_import \
             WHERE importer IS NOT NULL AND problem IS NULL",
        )
        .fetch_all(ledger.pool())
        .await?
        .into_iter()
        .collect();
        let statements = documents
            .iter()
            .map(|placed| {
                let document = &placed.document;
                (
                    document.id,
                    StatementState {
                        filing: placed.filed().map(|(filing, _)| filing.clone()),
                        end: document.period_end.clone().unwrap_or_default(),
                        imported: imported.contains(&document.id),
                    },
                )
            })
            .collect();

        let legs = imported_legs(ledger, language).await?;
        Ok(Snapshot { statements, legs })
    }

    /// What changed from `before` to this, by statement, oldest period
    /// first. A statement now imported has its transactions come in, and
    /// one no longer imported its transactions leave, without listing
    /// them: only those gone with what the owner set on them.
    fn changes_since(&self, before: &Snapshot) -> ReadAgain {
        let mut statements = Vec::new();
        for (&id, now) in &self.statements {
            let was = before.statements.get(&id);
            let mut changes = Vec::new();
            let refiled = was.is_some_and(|was| was.filing != now.filing);
            if let Some(was) = was.filter(|_| refiled) {
                changes.push(StatementChange::Refiled {
                    was: was.filing.clone(),
                });
            }
            let was_imported = was.is_some_and(|was| was.imported);
            match (was_imported, now.imported) {
                (false, true) => changes.push(StatementChange::NowImported),
                (true, false) => changes.push(StatementChange::NoLongerImported),
                _ => {}
            }
            // Of its transactions, by date, then as read.
            let mut transactions: Vec<(&str, i64, StatementChange)> = Vec::new();
            for (leg_id, leg) in self.legs.iter().filter(|(_, leg)| leg.document == id) {
                let change = match before.legs.get(leg_id) {
                    Some(old) if old.transaction == leg.transaction => continue,
                    Some(old) => StatementChange::Changed {
                        was: old.transaction.clone(),
                        now: leg.transaction.clone(),
                    },
                    None if !was_imported => continue,
                    None => StatementChange::Added {
                        transaction: leg.transaction.clone(),
                    },
                };
                transactions.push((&leg.transaction.date, *leg_id, change));
            }
            for (leg_id, leg) in before.legs.iter().filter(|(_, leg)| leg.document == id) {
                if self.legs.contains_key(leg_id) || (!now.imported && leg.interpretation.is_none())
                {
                    continue;
                }
                transactions.push((
                    &leg.transaction.date,
                    *leg_id,
                    StatementChange::Gone {
                        transaction: leg.transaction.clone(),
                        interpretation: leg.interpretation.clone(),
                    },
                ));
            }
            transactions.sort_by_key(|(date, leg, _)| (*date, *leg));
            changes.extend(transactions.into_iter().map(|(_, _, change)| change));
            if !changes.is_empty() {
                statements.push((
                    &now.end,
                    StatementChanged {
                        id,
                        filing: now.filing.clone(),
                        changes,
                    },
                ));
            }
        }
        statements.sort_by(|a, b| (a.0, a.1.id).cmp(&(b.0, b.1.id)));
        ReadAgain {
            statements: statements.into_iter().map(|(_, s)| s).collect(),
        }
    }
}

/// Every transaction imported from a statement, by its leg's id, with what
/// the owner set on it, categories named in `language`.
async fn imported_legs(
    ledger: &Ledger,
    language: Language,
) -> anyhow::Result<HashMap<i64, LegState>> {
    let rows: Vec<LegRow> = sqlx::query_as(
        "SELECT leg.id, leg.txn_id, leg.document_id, txn.date, leg.amount, account.currency, \
                leg.statement_text, \
                CASE WHEN txn.payee_derived = 0 THEN payee.name END AS payee, \
                leg.date_of_use, leg.value_date, \
                leg.other_party, leg.kind, leg.bank_category, leg.iban, leg.bic, \
                leg.reference, leg.original_amount, leg.original_currency, \
                leg.exchange_rate, leg.card_fee, leg.archive_reference \
         FROM leg JOIN txn ON txn.id = leg.txn_id JOIN account ON account.id = leg.account_id \
              LEFT JOIN payee ON payee.id = txn.payee_id \
         WHERE leg.document_id IS NOT NULL",
    )
    .fetch_all(ledger.pool())
    .await?;
    let name_column = match language {
        Language::German => "name_de",
        Language::Norwegian => "name_no",
    };
    let splits: Vec<(i64, Option<String>, String)> = sqlx::query_as(&format!(
        "SELECT split.txn_id, parent.{name_column}, category.{name_column} \
         FROM split JOIN category ON category.id = split.category_id \
              LEFT JOIN category AS parent ON parent.id = category.parent_id \
         WHERE split.txn_id IN (SELECT txn_id FROM leg WHERE document_id IS NOT NULL) \
           AND (split.origin IS NULL OR split.origin NOT IN (?, ?)) \
         ORDER BY split.id"
    ))
    // A category the app came to itself (US-38, US-39) is nothing the
    // owner set.
    .bind(AUTOMATIC_ORIGIN)
    .bind(PROPOSED_ORIGIN)
    .fetch_all(ledger.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let categories: Vec<String> = splits
                .iter()
                .filter(|(txn, _, _)| *txn == row.txn_id)
                .map(|(_, parent, name)| match parent {
                    Some(parent) => format!("{parent} › {name}"),
                    None => name.clone(),
                })
                .collect();
            let interpretation =
                (row.payee.is_some() || !categories.is_empty()).then(|| Interpretation {
                    payee: row.payee.clone(),
                    categories,
                });
            (
                row.id,
                LegState {
                    document: row.document_id,
                    transaction: ReadTransaction {
                        date: row.date.clone(),
                        amount: row.amount,
                        currency: row.currency.clone(),
                        statement_text: row.statement_text.clone(),
                        facts: row.facts(),
                    },
                    interpretation,
                },
            )
        })
        .collect())
}

/// What the owner set on the transactions imported from statements, at one
/// moment: to tell those gone since carrying it, when a later statement
/// replaces one (US-27, US-41).
pub struct Interpreted(HashMap<i64, LegState>);

impl Interpreted {
    pub async fn take(ledger: &Ledger, language: Language) -> anyhow::Result<Interpreted> {
        let mut legs = imported_legs(ledger, language).await?;
        legs.retain(|_, leg| leg.interpretation.is_some());
        Ok(Interpreted(legs))
    }

    /// Those gone from the ledger by now, by date.
    pub async fn gone_since(self, ledger: &Ledger) -> anyhow::Result<Vec<GoneTransaction>> {
        let there: HashSet<i64> = sqlx::query_scalar("SELECT id FROM leg")
            .fetch_all(ledger.pool())
            .await?
            .into_iter()
            .collect();
        let mut gone: Vec<(i64, GoneTransaction)> = self
            .0
            .into_iter()
            .filter(|(id, _)| !there.contains(id))
            .filter_map(|(id, leg)| {
                Some((
                    id,
                    GoneTransaction {
                        transaction: leg.transaction,
                        interpretation: leg.interpretation?,
                    },
                ))
            })
            .collect();
        gone.sort_by(|(a, x), (b, y)| (&x.transaction.date, a).cmp(&(&y.transaction.date, b)));
        Ok(gone.into_iter().map(|(_, gone)| gone).collect())
    }
}

/// GET [`my_money_types::READ_AGAIN_PATH`].
pub async fn pending(State(ledger): State<Ledger>) -> Response {
    match to_read_again(&ledger).await {
        Ok(pending) => Json(pending).into_response(),
        Err(error) => {
            tracing::error!("Finding the statements to read again failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::{Recognized, recognition};
    use crate::test_app::*;
    use axum::http::StatusCode;
    use my_money_types::{
        Facts, Filing, Interpretation, Kind, Period, READ_AGAIN_PATH, ReadAgain, ReadTransaction,
        StatementChange, StatementChanged, THINGS_TO_DO_PATH, ThingToDo, ThingsToDo, ToReadAgain,
    };

    /// Reads the statements to read again, as the tap does.
    async fn read_again(app: &App) -> ReadAgain {
        let response = request(app, "POST", READ_AGAIN_PATH, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_str(&text(response).await).unwrap()
    }

    async fn run(app: &App, sql: &str) {
        sqlx::query(sql).execute(app.ledger.pool()).await.unwrap();
    }

    /// Records the document `id` as an older recognizer read it: `recognized`.
    async fn read_by_older(app: &App, id: i64, recognized: &Recognized) {
        app.ledger
            .change(async |ledger| {
                crate::archive::record_as_read_by(ledger, id, recognized, "dnb-0").await
            })
            .await
            .unwrap();
    }

    fn dnb_current() -> Filing {
        Filing {
            bank: "DNB".into(),
            account: Some("DNB brukskonto".into()),
            kind: Kind::Statement(Period {
                start: Some("2025-01-01".into()),
                end: "2025-01-31".into(),
            }),
        }
    }

    fn nok(date: &str, amount: i64, text: &str, facts: Facts) -> ReadTransaction {
        ReadTransaction {
            date: date.into(),
            amount,
            currency: "NOK".into(),
            statement_text: Some(text.into()),
            facts,
        }
    }

    /// The facts the January sample prints of a line, besides its dates.
    fn printed(use_: &str, booking: &str, archive: &str) -> Facts {
        Facts {
            date_of_use: Some(use_.into()),
            value_date: Some(booking.into()),
            archive_reference: Some(archive.into()),
            ..Facts::default()
        }
    }

    async fn things_to_do(app: &App) -> Vec<ThingToDo> {
        let things: ThingsToDo = get_json(app, THINGS_TO_DO_PATH).await;
        things.lines
    }

    /// As if the statement `of` had been read by an older version of its
    /// importer, `importer`.
    async fn read_by(app: &App, of: &[u8], importer: &str) {
        sqlx::query("UPDATE statement_import SET importer = ? WHERE document_id = ?")
            .bind(importer)
            .bind(id_of(app, of).await)
            .execute(app.ledger.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn statements_read_by_an_older_importer_are_a_line_of_the_things_to_do() {
        let app = app(&history(accounts())).await;
        upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("n26.pdf", &sample("n26")),
                ("sparing.pdf", &sample("dnb-savings")),
            ],
        )
        .await;
        assert!(
            !things_to_do(&app)
                .await
                .iter()
                .any(|line| matches!(line, ThingToDo::ReadAgain(_)))
        );

        read_by(&app, &sample("n26"), "n26-0").await;
        read_by(&app, &sample("dnb-savings"), "dnb-1").await;

        let expected = ToReadAgain {
            banks: vec!["DNB".into(), "N26".into()],
            statements: 2,
        };
        assert!(
            things_to_do(&app)
                .await
                .contains(&ThingToDo::ReadAgain(expected.clone()))
        );
        let pending: ToReadAgain = get_json(&app, READ_AGAIN_PATH).await;
        assert_eq!(pending, expected);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn reading_again_makes_the_facts_what_the_statement_says_and_keeps_what_the_owner_set() {
        let app = app(&history(accounts())).await;
        upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("n26.pdf", &sample("n26")),
            ],
        )
        .await;
        let january = id_of(&app, &sample("dnb-current")).await;
        // As an older importer read January: the first card payment's
        // amount wrong, the card's fee missed, a line read that is none.
        run(&app, "UPDATE leg SET amount = -430 WHERE amount = -4300").await;
        run(&app, "DELETE FROM leg WHERE amount = -29500").await;
        run(&app, &format!(
            "INSERT INTO txn (id, date) VALUES (9001, '2025-01-15'); \
             INSERT INTO leg (txn_id, account_id, amount, statement_text, document_id) \
             SELECT 9001, account_id, -100, 'Sum', document_id FROM leg WHERE document_id = {january} LIMIT 1; \
             INSERT INTO txn (id, date) VALUES (9003, '2025-01-15'); \
             INSERT INTO leg (txn_id, account_id, amount, statement_text, document_id) \
             SELECT 9003, account_id, -200, 'Rest', document_id FROM leg WHERE document_id = {january} LIMIT 1"
        )).await;
        // The payees derived for them, as for every imported transaction
        // (US-35).
        app.ledger.change(async |_| Ok(())).await.unwrap();
        // What the owner set on the card payment and on the line that is
        // none: payees of ids of their own, as the derived ones (US-35)
        // take the first.
        run(
            &app,
            "INSERT INTO payee (id, name) VALUES (9001, 'Troms fylkestrafikk'), (9002, 'Nobody')",
        )
        .await;
        run(
            &app,
            "UPDATE txn SET payee_id = 9001, payee_derived = 0 \
             WHERE id = (SELECT txn_id FROM leg WHERE amount = -430)",
        )
        .await;
        run(
            &app,
            "UPDATE txn SET payee_id = 9002, payee_derived = 0 WHERE id = 9001",
        )
        .await;
        // A category the app came to itself, proposed (US-39) or
        // automatic (US-38), on the line that is none: nothing the owner
        // set either.
        run(
            &app,
            "INSERT INTO category (id, name_de, name_no) VALUES (9001, 'Reisen', 'Reise'); \
             INSERT INTO split (txn_id, category_id, amount, currency, origin) \
             VALUES (9003, 9001, -100, 'NOK', 'proposed'), (9003, 9001, -100, 'NOK', 'automatic')",
        )
        .await;
        read_by(&app, &sample("dnb-current"), "dnb-1").await;
        // N26's read again too, unchanged.
        read_by(&app, &sample("n26"), "n26-0").await;

        let result = read_again(&app).await;

        let card = |amount| {
            nok(
                "2025-01-03",
                amount,
                "Visa\nVipps:troms Billett",
                printed("2025-01-01", "2025-01-03", "785113770"),
            )
        };
        assert_eq!(
            result,
            ReadAgain {
                statements: vec![StatementChanged {
                    id: january,
                    filing: Some(dnb_current()),
                    // By date.
                    changes: vec![
                        StatementChange::Added {
                            transaction: nok(
                                "2025-01-02",
                                -295_00,
                                "Visa-kostnad\nÅrspris Kort Med Visa - 2025",
                                printed("2025-01-02", "2025-01-02", "785113771"),
                            )
                        },
                        StatementChange::Changed {
                            was: card(-4_30),
                            now: card(-43_00)
                        },
                        StatementChange::Gone {
                            transaction: nok("2025-01-15", -1_00, "Sum", Facts::default()),
                            interpretation: Some(Interpretation {
                                payee: Some("Nobody".into()),
                                categories: vec![],
                            }),
                        },
                        // Its payee only derived and its category only
                        // proposed: nothing the owner set.
                        StatementChange::Gone {
                            transaction: nok("2025-01-15", -2_00, "Rest", Facts::default()),
                            interpretation: None,
                        },
                    ],
                }],
            }
        );
        // The payee stays on the card payment, now with its right amount.
        let payee: Option<String> = sqlx::query_scalar(
            "SELECT payee.name FROM leg JOIN txn ON txn.id = leg.txn_id \
             JOIN payee ON payee.id = txn.payee_id WHERE leg.amount = -4300",
        )
        .fetch_optional(app.ledger.pool())
        .await
        .unwrap();
        assert_eq!(payee.as_deref(), Some("Troms fylkestrafikk"));
        let legs: i64 = sqlx::query_scalar("SELECT count(*) FROM leg WHERE document_id = ?")
            .bind(january)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        assert_eq!(legs, 18);
        // Nothing is left to read again.
        let pending: ToReadAgain = get_json(&app, READ_AGAIN_PATH).await;
        assert_eq!(pending, ToReadAgain::default());
        assert_eq!(read_again(&app).await, ReadAgain::default());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_not_imported_is_imported_once_its_importer_reads_it() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let january = id_of(&app, &sample("dnb-current")).await;
        // As an older importer failed on it.
        run(
            &app,
            &format!(
                "DELETE FROM leg WHERE document_id = {january}; \
             UPDATE statement_import SET importer = 'dnb-1', currency = NULL, opening = NULL, \
                    closing = NULL, number = NULL, problem = 'layout' \
             WHERE document_id = {january}"
            ),
        )
        .await;
        assert!(
            things_to_do(&app)
                .await
                .contains(&ThingToDo::ReadAgain(ToReadAgain {
                    banks: vec!["DNB".into()],
                    statements: 1
                }))
        );

        let result = read_again(&app).await;

        assert_eq!(
            result.statements,
            vec![StatementChanged {
                id: january,
                filing: Some(dnb_current()),
                changes: vec![StatementChange::NowImported],
            }]
        );
        let legs: i64 = sqlx::query_scalar("SELECT count(*) FROM leg WHERE document_id = ?")
            .bind(january)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        assert_eq!(legs, 18);
        assert!(!things_to_do(&app).await.iter().any(|line| matches!(
            line,
            ThingToDo::NotImported { .. } | ThingToDo::ReadAgain(_)
        )));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_recognized_with_another_period_moves_there_with_its_transactions() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;
        let january = id_of(&app, &sample("dnb-current")).await;
        run(
            &app,
            "INSERT INTO payee (id, name) VALUES (9001, 'Ishavskraft')",
        )
        .await;
        run(
            &app,
            "UPDATE txn SET payee_id = 9001, payee_derived = 0 \
             WHERE id = (SELECT txn_id FROM leg WHERE amount = -47291)",
        )
        .await;
        // As an older recognizer read its period wrong, and filed it so.
        let right = "DNB/NO1212345678903/2025-01-01_2025-01-31.pdf";
        let mut wrongly = recognition::recognize(&sample("dnb-current")).unwrap();
        if let Recognized::Statement(statement) = &mut wrongly {
            statement.period.start = Some("2025-01-02".into());
        }
        read_by_older(&app, january, &wrongly).await;

        let result = read_again(&app).await;

        let mut was = dnb_current();
        was.kind = Kind::Statement(Period {
            start: Some("2025-01-02".into()),
            end: "2025-01-31".into(),
        });
        assert_eq!(
            result.statements,
            vec![StatementChanged {
                id: january,
                filing: Some(dnb_current()),
                changes: vec![StatementChange::Refiled { was: Some(was) }],
            }]
        );
        assert_eq!(archive(&app).await, vec![right.to_string()]);
        let payee: Option<String> = sqlx::query_scalar(
            "SELECT payee.name FROM leg JOIN txn ON txn.id = leg.txn_id \
             JOIN payee ON payee.id = txn.payee_id WHERE leg.amount = -47291",
        )
        .fetch_optional(app.ledger.pool())
        .await
        .unwrap();
        assert_eq!(payee.as_deref(), Some("Ishavskraft"));
        let pending: ToReadAgain = get_json(&app, READ_AGAIN_PATH).await;
        assert_eq!(pending, ToReadAgain::default());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_no_longer_recognized_goes_to_the_list_to_file_and_leaves_the_ledger() {
        let app = app(&history(accounts())).await;
        // A letter, as an older recognizer took it for January's statement.
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let letter = id_of(&app, &bank_document()).await;
        let january = recognition::recognize(&sample("dnb-current")).unwrap();
        read_by_older(&app, letter, &january).await;

        let result = read_again(&app).await;

        assert_eq!(
            result.statements,
            vec![StatementChanged {
                id: letter,
                filing: None,
                changes: vec![StatementChange::Refiled {
                    was: Some(dnb_current())
                }],
            }]
        );
        let to_file: my_money_types::ToFile = get_json(&app, my_money_types::TO_FILE_PATH).await;
        assert_eq!(to_file.documents.len(), 1);
        let pending: ToReadAgain = get_json(&app, READ_AGAIN_PATH).await;
        assert_eq!(pending, ToReadAgain::default());
        app.ledger.close().await.unwrap();
    }
}
