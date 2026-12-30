//! The driver's rules, through a depot import of the tests' own: letters
//! filed by hand under DKB, which has no depot import, each saying one
//! digit, the one put in its text.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;

use my_money_types::{DepotMismatch, Mismatched, Money};
use sqlx::SqliteConnection;

use super::{Booked, DepotImport, Filed};
use crate::history::Account;
use crate::import::depot_mismatch::Difference;
use crate::ledger::Ledger;
use crate::recognition::Bank;
use crate::test_app::*;

thread_local! {
    /// The digits the letters said, by document, as kept.
    static KEPT: RefCell<Vec<(i64, u8)>> = const { RefCell::new(Vec::new()) };
    /// Whether the letters list what they say as mismatches.
    static LISTING: Cell<bool> = const { Cell::new(true) };
}

/// The digit of each letter read, as read: each test's letters say
/// digits of their own, as the reading runs beside the test's thread.
static READ: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The tests' depot import, its reader of version `VERSION`.
struct Letters<const VERSION: u8>;

impl<const VERSION: u8> DepotImport for Letters<VERSION> {
    type Fact = u8;
    const NAME: &'static str = if VERSION == 1 {
        "letters-1"
    } else {
        "letters-2"
    };
    const WHAT: &'static str = "a letter of the tests";
    const BANK: Bank = Bank::Dkb;

    /// The digit put in the letter: `9` cannot be read in full.
    fn read(pdf: &[u8], _: Option<&str>) -> Option<Vec<u8>> {
        let at = pdf.windows(9).position(|w| w == b"enteendri")? - 1;
        READ.lock().unwrap().push(pdf[at]);
        (pdf[at] != b'9').then(|| vec![pdf[at]])
    }

    async fn keep(_: &mut SqliteConnection, document: i64, fact: u8) -> sqlx::Result<()> {
        KEPT.with(|kept| kept.borrow_mut().push((document, fact)));
        Ok(())
    }

    /// Lists each letter's digit as a security the depot does not hold.
    async fn book(tx: &mut SqliteConnection, filed: &[Filed]) -> anyhow::Result<Booked> {
        let depot: i64 = sqlx::query_scalar("SELECT id FROM account WHERE depot")
            .fetch_one(&mut *tx)
            .await?;
        let mut booked = Booked::default();
        if !LISTING.get() {
            return Ok(booked);
        }
        for filed in filed {
            let said = KEPT.with(|kept| {
                kept.borrow()
                    .iter()
                    .rfind(|(document, _)| *document == filed.document)
                    .map(|(_, digit)| *digit)
            });
            if let Some(digit) = said {
                booked.differences.push(Difference {
                    document: filed.document,
                    depot,
                    security: (digit as char).to_string(),
                    day: "2025-01-31".into(),
                    printed: 1,
                    held: 0,
                });
            }
        }
        Ok(booked)
    }

    /// The cash of each letter's account at two month ends, out of order.
    async fn checks(ledger: &Ledger) -> anyhow::Result<Vec<DepotMismatch>> {
        let letters: Vec<i64> = sqlx::query_scalar("SELECT id FROM document WHERE bank = 'DKB'")
            .fetch_all(ledger.pool())
            .await?;
        Ok(letters
            .into_iter()
            .flat_map(|document| {
                ["2025-03-31", "2025-02-28"].map(|day| DepotMismatch {
                    document,
                    day: day.into(),
                    what: cash(),
                })
            })
            .collect())
    }
}

fn cash() -> Mismatched {
    let nok = |amount| Money {
        amount,
        currency: "NOK".into(),
    };
    Mismatched::Cash {
        account: "Kasse".into(),
        printed: nok(1),
        booked: nok(0),
    }
}

fn kept() -> Vec<u8> {
    KEPT.with(|kept| kept.borrow().iter().map(|(_, digit)| *digit).collect())
}

fn times_read(digit: u8) -> usize {
    READ.lock()
        .unwrap()
        .iter()
        .filter(|read| **read == digit)
        .count()
}

/// An app with a depot, and the letter saying `digit` filed by hand under
/// DKB.
async fn with_letter(digit: u8) -> App {
    let app = app(&history(vec![Account {
        depot: true,
        ..account("Depot", "DKB", Some("5555555"))
    }]))
    .await;
    let letter = another_bank_document(digit);
    upload(&app, &[("brev.pdf", &letter)]).await;
    let how = serde_json::json!({
        "how": "by_hand",
        "bank": "DKB",
        "account": null,
        "kind": {"bank_document": {"date": "2025-01-31"}},
    });
    let id = id_of(&app, &letter).await;
    let response = request(&app, "POST", &my_money_types::filing_path(id), Some(&how)).await;
    assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);
    app
}

#[tokio::test]
async fn a_document_is_read_once_and_anew_by_a_new_reader() {
    let app = with_letter(1).await;

    super::run::<Letters<1>>(&app.ledger).await.unwrap();
    super::run::<Letters<1>>(&app.ledger).await.unwrap();
    assert_eq!(kept(), [b'1']);

    super::run::<Letters<2>>(&app.ledger).await.unwrap();
    assert_eq!(kept(), [b'1', b'1']);
    assert_eq!(times_read(b'1'), 2);
}

#[tokio::test]
async fn a_document_that_cannot_be_read_in_full_says_nothing_and_is_read_again_only_by_a_new_reader()
 {
    let app = with_letter(9).await;

    super::run::<Letters<1>>(&app.ledger).await.unwrap();
    super::run::<Letters<1>>(&app.ledger).await.unwrap();
    assert!(kept().is_empty());
    assert_eq!(times_read(b'9'), 1);
    assert!(
        crate::import::flagged(&app.ledger)
            .await
            .unwrap()
            .depots
            .is_empty()
    );

    super::run::<Letters<2>>(&app.ledger).await.unwrap();
    assert_eq!(times_read(b'9'), 2);
}

#[tokio::test]
async fn a_banks_mismatches_are_listed_anew_at_each_run_and_another_banks_run_leaves_them() {
    let app = with_letter(3).await;
    let listed = async || crate::import::flagged(&app.ledger).await.unwrap().depots;
    let letter = id_of(&app, &another_bank_document(3)).await;
    let three = DepotMismatch {
        document: letter,
        day: "2025-01-31".into(),
        what: Mismatched::Units {
            depot: "Depot".into(),
            security: "3".into(),
            printed: 1,
            held: 0,
        },
    };

    super::run::<Letters<1>>(&app.ledger).await.unwrap();
    assert_eq!(listed().await, std::slice::from_ref(&three));

    // Every other bank's import runs at a change.
    app.ledger.change(async |_| Ok(())).await.unwrap();
    assert_eq!(listed().await, [three]);

    LISTING.set(false);
    super::run::<Letters<1>>(&app.ledger).await.unwrap();
    assert!(listed().await.is_empty());
}

#[tokio::test]
async fn a_banks_checks_are_listed_with_its_kept_mismatches_by_document_then_day() {
    let app = with_letter(4).await;
    let letter = id_of(&app, &another_bank_document(4)).await;
    super::run::<Letters<1>>(&app.ledger).await.unwrap();

    let listed = super::mismatches_of::<(Letters<1>,)>(&app.ledger)
        .await
        .unwrap();
    let days: Vec<(i64, &str, bool)> = listed
        .iter()
        .map(|mismatch| {
            let units = matches!(mismatch.what, Mismatched::Units { .. });
            (mismatch.document, mismatch.day.as_str(), units)
        })
        .collect();
    assert_eq!(
        days,
        [
            (letter, "2025-01-31", true),
            (letter, "2025-02-28", false),
            (letter, "2025-03-31", false),
        ]
    );
}
