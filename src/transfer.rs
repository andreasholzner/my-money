//! Matching transfers (US-44): money going out of one of the owner's
//! accounts and the same amount coming into another, in one currency, a few
//! days apart, is one transfer when nothing else fits either leg.

use std::collections::{HashMap, HashSet};

use sqlx::SqliteConnection;

/// A transaction's `transfer` when the app matched its legs.
const AUTOMATIC: &str = "automatic";

/// Matches the transfers of the imported legs ([`match_legs`]), at the end
/// of each change, before the payees are derived: so whenever a statement
/// is imported, replaced or read again. The two legs of a transfer are
/// joined into one transaction, of the day the money left, without a payee
/// or a category; the leg that came in keeps its own booking date. A
/// transfer matched before that no longer follows is taken apart again,
/// each leg a transaction of its own. The transfers proposed are recorded
/// anew, in place of those proposed before.
///
/// Open to matching are the legs imported from statements that the owner
/// has neither categorized nor given a payee, nor KMyMoney a category
/// (US-29): what the owner set says the transaction is income or spending.
pub(crate) async fn match_transfers(tx: &mut SqliteConnection) -> anyhow::Result<()> {
    let open: Vec<(i64, i64, String, String, i64)> = sqlx::query_as(
        "SELECT leg.id, leg.account_id, account.currency, coalesce(leg.date, txn.date), \
                leg.amount \
         FROM leg JOIN txn ON txn.id = leg.txn_id JOIN account ON account.id = leg.account_id \
         WHERE leg.document_id IS NOT NULL \
           AND (txn.transfer IS NOT NULL \
                OR NOT EXISTS (SELECT 1 FROM leg AS other \
                               WHERE other.txn_id = leg.txn_id AND other.id <> leg.id)) \
           AND NOT EXISTS (SELECT 1 FROM trade WHERE trade.txn_id = txn.id) \
           AND (txn.payee_derived = 1 OR txn.payee_id IS NULL) \
           AND NOT EXISTS (SELECT 1 FROM split WHERE split.txn_id = txn.id \
                           AND (split.origin IS NULL OR split.origin NOT IN (?, ?)))",
    )
    .bind(crate::categorize::AUTOMATIC_ORIGIN)
    .bind(crate::categorize::PROPOSED_ORIGIN)
    .fetch_all(&mut *tx)
    .await?;
    let legs: Vec<Leg> = open
        .into_iter()
        .map(|(id, account, currency, date, amount)| Leg {
            id,
            account,
            currency,
            date,
            amount,
        })
        .collect();
    let matching = match_legs(&legs);
    let mut to_join: HashSet<(i64, i64)> = matching.automatic.iter().copied().collect();

    // Those matched before: kept if they still follow, else taken apart.
    let matched: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT txn.id, leg.id, leg.amount FROM txn JOIN leg ON leg.txn_id = txn.id \
         WHERE txn.transfer IS NOT NULL ORDER BY txn.id, leg.id",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut by_txn: HashMap<i64, Vec<(i64, i64)>> = HashMap::new();
    for (txn, leg, amount) in matched {
        by_txn.entry(txn).or_default().push((leg, amount));
    }
    for (txn, legs) in by_txn {
        let pair = match legs.as_slice() {
            [(a, amount), (b, _)] if *amount < 0 => Some((*a, *b)),
            [(a, _), (b, _)] => Some((*b, *a)),
            _ => None,
        };
        if pair.is_some_and(|pair| to_join.remove(&pair)) {
            continue;
        }
        take_apart(tx, txn).await?;
    }
    let mut to_join: Vec<(i64, i64)> = to_join.into_iter().collect();
    to_join.sort();
    for (out, into) in to_join {
        join(tx, out, into).await?;
    }

    sqlx::query("DELETE FROM transfer_proposal")
        .execute(&mut *tx)
        .await?;
    for (out, into) in matching.proposed {
        sqlx::query("INSERT INTO transfer_proposal (out_leg_id, in_leg_id) VALUES (?, ?)")
            .bind(out)
            .bind(into)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

/// The transfers proposed, each as its leg out and its leg in: what the
/// list of proposed transfers (US-47) is to show.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn proposed(tx: &mut SqliteConnection) -> sqlx::Result<Vec<(i64, i64)>> {
    sqlx::query_as("SELECT out_leg_id, in_leg_id FROM transfer_proposal ORDER BY 1, 2")
        .fetch_all(&mut *tx)
        .await
}

/// Joins the leg `into` into the transaction of the leg `out`, as one
/// transfer the app matched: the leg keeps its booking date, its own
/// transaction goes, with the category guessed for it; so does that of
/// `out`, and its payee.
async fn join(tx: &mut SqliteConnection, out: i64, into: i64) -> sqlx::Result<()> {
    let (txn, date): (i64, String) = sqlx::query_as(
        "SELECT txn.id, txn.date FROM leg JOIN txn ON txn.id = leg.txn_id WHERE leg.id = ?",
    )
    .bind(into)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE leg SET txn_id = (SELECT txn_id FROM leg WHERE id = ?1), \
                        date = coalesce(date, ?2) \
         WHERE id = ?3",
    )
    .bind(out)
    .bind(&date)
    .bind(into)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM split WHERE txn_id = ?")
        .bind(txn)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM txn WHERE id = ?")
        .bind(txn)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM split WHERE txn_id = (SELECT txn_id FROM leg WHERE id = ?)")
        .bind(out)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE txn SET transfer = ?, payee_id = NULL, payee_derived = 0 \
         WHERE id = (SELECT txn_id FROM leg WHERE id = ?)",
    )
    .bind(AUTOMATIC)
    .bind(out)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Takes the transfer the app matched that the leg `leg` is in apart, if it
/// is in one, and gives the leg's transaction then.
pub(crate) async fn leave_transfer(tx: &mut SqliteConnection, leg: i64) -> sqlx::Result<i64> {
    let (txn, matched): (i64, bool) = sqlx::query_as(
        "SELECT txn.id, txn.transfer IS NOT NULL FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE leg.id = ?",
    )
    .bind(leg)
    .fetch_one(&mut *tx)
    .await?;
    if !matched {
        return Ok(txn);
    }
    take_apart(tx, txn).await?;
    sqlx::query_scalar("SELECT txn_id FROM leg WHERE id = ?")
        .bind(leg)
        .fetch_one(&mut *tx)
        .await
}

/// Takes the transfer `txn` the app matched apart: each leg of a booking
/// date of its own becomes a transaction of its own again, of that date,
/// and what is left is a transaction like any other.
async fn take_apart(tx: &mut SqliteConnection, txn: i64) -> sqlx::Result<()> {
    let own: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, date FROM leg WHERE txn_id = ? AND date IS NOT NULL")
            .bind(txn)
            .fetch_all(&mut *tx)
            .await?;
    for (leg, date) in own {
        let own_txn = sqlx::query("INSERT INTO txn (date, payee_id) VALUES (?, NULL)")
            .bind(&date)
            .execute(&mut *tx)
            .await?
            .last_insert_rowid();
        sqlx::query("UPDATE leg SET txn_id = ?, date = NULL WHERE id = ?")
            .bind(own_txn)
            .bind(leg)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE txn SET transfer = NULL WHERE id = ?")
        .bind(txn)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM txn WHERE id = ? AND NOT EXISTS (SELECT 1 FROM leg WHERE leg.txn_id = txn.id)",
    )
    .bind(txn)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// How many days apart the two legs of a transfer may be booked, at most.
const DAYS_APART: i64 = 5;

/// An imported leg open to being matched.
#[derive(Clone, Debug)]
pub struct Leg {
    pub id: i64,
    pub account: i64,
    pub currency: String,
    /// Its booking date, `YYYY-MM-DD`.
    pub date: String,
    /// In the account's currency: negative for money going out.
    pub amount: i64,
}

/// The transfers the legs make, each as its leg out and its leg in.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Matching {
    /// Matched automatically: nothing else fits either leg.
    pub automatic: Vec<(i64, i64)>,
    /// Proposed: one of the legs has another that fits too (US-47).
    pub proposed: Vec<(i64, i64)>,
}

/// The transfers `legs` make.
pub fn match_legs(legs: &[Leg]) -> Matching {
    let day = |leg: &Leg| julian_day(&leg.date);
    // Each leg's candidates on the other side, in the order given.
    let mut candidates: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut pairs = Vec::new();
    for out in legs.iter().filter(|leg| leg.amount < 0) {
        for into in legs.iter().filter(|leg| leg.amount == -out.amount) {
            let fits = into.account != out.account
                && into.currency == out.currency
                && matches!((day(out), day(into)), (Some(a), Some(b)) if (a - b).abs() <= DAYS_APART);
            if fits {
                candidates.entry(out.id).or_default().push(into.id);
                candidates.entry(into.id).or_default().push(out.id);
                pairs.push((out.id, into.id));
            }
        }
    }
    let fits_only_one = |id: i64| candidates.get(&id).is_some_and(|them| them.len() == 1);
    let (automatic, proposed) = pairs
        .into_iter()
        .partition(|&(out, into)| fits_only_one(out) && fits_only_one(into));
    Matching {
        automatic,
        proposed,
    }
}

/// The day `date`, `YYYY-MM-DD`, as a number counting on from one day to
/// the next.
fn julian_day(date: &str) -> Option<i64> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    Some(time::Date::parse(date, format).ok()?.to_julian_day().into())
}

#[cfg(test)]
// Amounts in øre, written as whole kroner and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    fn leg(id: i64, account: i64, date: &str, amount: i64) -> Leg {
        Leg {
            id,
            account,
            currency: "NOK".into(),
            date: date.into(),
            amount,
        }
    }

    #[test]
    fn money_out_of_one_account_and_into_another_is_one_transfer() {
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            leg(2, 20, "2025-01-18", 10_000_00),
        ];
        assert_eq!(
            match_legs(&legs),
            Matching {
                automatic: vec![(1, 2)],
                proposed: vec![],
            }
        );
    }

    #[test]
    fn two_legs_into_other_accounts_that_fit_make_proposals_not_a_transfer() {
        let legs = [
            leg(1, 10, "2025-01-17", -10_000_00),
            leg(2, 20, "2025-01-18", 10_000_00),
            leg(3, 30, "2025-01-20", 10_000_00),
        ];
        assert_eq!(
            match_legs(&legs),
            Matching {
                automatic: vec![],
                proposed: vec![(1, 2), (1, 3)],
            }
        );
    }

    #[test]
    fn a_leg_out_fitting_one_whose_leg_in_fits_another_too_is_proposed() {
        // The leg in has two candidates, though the second leg out has
        // only it: neither is matched.
        let legs = [
            leg(1, 10, "2025-01-17", -500_00),
            leg(2, 20, "2025-01-18", 500_00),
            leg(3, 30, "2025-01-19", -500_00),
        ];
        assert_eq!(
            match_legs(&legs),
            Matching {
                automatic: vec![],
                proposed: vec![(1, 2), (3, 2)],
            }
        );
    }

    #[test]
    fn legs_booked_up_to_five_days_apart_either_way_fit() {
        let legs = [
            leg(1, 10, "2025-01-30", -100_00),
            leg(2, 20, "2025-02-04", 100_00),
            leg(3, 10, "2025-03-10", -200_00),
            leg(4, 20, "2025-03-05", 200_00),
        ];
        assert_eq!(match_legs(&legs).automatic, vec![(1, 2), (3, 4)]);
    }

    #[test]
    fn legs_six_days_apart_do_not_fit() {
        let legs = [
            leg(1, 10, "2025-01-30", -100_00),
            leg(2, 20, "2025-02-05", 100_00),
        ];
        assert_eq!(match_legs(&legs), Matching::default());
    }

    #[test]
    fn legs_in_other_currencies_or_amounts_or_on_one_account_do_not_fit() {
        let euro = Leg {
            currency: "EUR".into(),
            ..leg(2, 20, "2025-01-17", 100_00)
        };
        let legs = [
            leg(1, 10, "2025-01-17", -100_00),
            euro,
            leg(3, 30, "2025-01-17", 100_01),
            leg(4, 10, "2025-01-17", 100_00),
        ];
        assert_eq!(match_legs(&legs), Matching::default());
    }

    /// Through the app, with statements uploaded.
    mod in_the_ledger {
        use axum::http::StatusCode;
        use my_money_types::{
            AccountNumber, Categorized, OtherSide, READ_AGAIN_PATH, REVIEW_PATH, Review,
            TransactionPage, TransactionRow, account_number_path, transactions_path,
        };

        use crate::history::History;
        use crate::kmymoney_pairs::{Pair, PairSplit};
        use crate::test_app::{self, App, changed_all, sample};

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

        /// The savings account's statement of 2025, with 10,000 kroner
        /// coming in, booked on `date` (`DD.MM.YY`): on 18 January it fits
        /// the current account's 10,000 going out on the 17th.
        fn savings_with(date: &str) -> Vec<u8> {
            changed_all(
                "dnb-sparekonto",
                &[
                    ("22.07.25  22.07.25", &format!("{date}  {date}")),
                    ("170.000,00", " 10.000,00"),
                    // So that it still adds up.
                    ("120.000,00", " 20.000,00"),
                    ("152.250,00", " 92.250,00"),
                ],
            )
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

        async fn reviewed_amounts(app: &App) -> Vec<i64> {
            let review: Review = test_app::get_json(app, REVIEW_PATH).await;
            review
                .groups
                .iter()
                .flat_map(|group| group.rows.iter().map(|row| row.amount))
                .collect()
        }

        #[tokio::test]
        async fn money_out_of_one_account_into_another_is_one_automatic_transfer() {
            let app = app().await;
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings_with("18.01.25")),
                ],
            )
            .await;

            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert_eq!(
                out.transfer,
                Some(OtherSide {
                    account_id: account_id(&app, "DNB Sparekonto").await,
                    account_name: "DNB Sparekonto".into(),
                    row_id: into.id,
                    amount: 10_000_00,
                    currency: "NOK".into(),
                    automatic: true,
                })
            );
            assert_eq!(
                into.transfer.as_ref().map(|other| other.row_id),
                Some(out.id)
            );
            assert!(into.transfer.as_ref().unwrap().automatic);
            // Each leg on the day its statement booked it.
            assert_eq!(out.date, "2025-01-17");
            assert_eq!(into.date, "2025-01-18");
            for leg in [&out, &into] {
                assert_eq!(leg.payee, None);
                assert_eq!(leg.category, Categorized::None);
            }
            let reviewed = reviewed_amounts(&app).await;
            assert!(!reviewed.contains(&-10_000_00));
            assert!(!reviewed.contains(&10_000_00));
        }

        /// Sets the number of the account `name`: a statement of the
        /// number it had goes with it, one of the number it gets comes.
        async fn set_number(app: &App, name: &str, number: &str) {
            let id = account_id(app, name).await;
            let number = AccountNumber {
                number: Some(number.into()),
                iban: None,
            };
            let response = test_app::request(
                app,
                "PUT",
                &account_number_path(id),
                Some(&serde_json::to_value(number).unwrap()),
            )
            .await;
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
        }

        #[tokio::test]
        async fn a_transfer_whose_leg_leaves_the_ledger_is_taken_apart_and_matched_again_when_it_comes_back()
         {
            let app = app().await;
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings_with("18.01.25")),
                ],
            )
            .await;

            // The current account's statement leaves the ledger: the leg
            // that came in is a transaction of its own again, on its day,
            // with a payee.
            set_number(&app, "DNB brukskonto", "1234.56.00000").await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert_eq!(into.transfer, None);
            assert_eq!(into.date, "2025-01-18");
            assert!(into.payee.is_some());

            // It comes back: matched again.
            set_number(&app, "DNB brukskonto", "1234.56.78903").await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert!(into.transfer.as_ref().unwrap().automatic);
            assert_eq!(into.payee, None);

            // The savings account's leaves: the leg that went out is alone.
            set_number(&app, "DNB Sparekonto", "1234.60.00000").await;
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            assert_eq!(out.transfer, None);
            assert_eq!(out.date, "2025-01-17");
            assert!(out.payee.is_some());
            assert!(reviewed_amounts(&app).await.contains(&-10_000_00));
        }

        #[tokio::test]
        async fn a_transfer_another_leg_fits_too_is_taken_apart_and_both_are_proposed() {
            let app = app().await;
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings_with("18.01.25")),
                ],
            )
            .await;
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            assert!(out.transfer.is_some());

            // Another savings account's statement, with 10,000 kroner coming
            // in on the 19th: it fits as well.
            let pluss = changed_all(
                "dnb-savings",
                &[
                    ("31.03.25  01.04.25", "19.01.25  19.01.25"),
                    ("50.000,00", "10.000,00"),
                    ("152.250,00", "112.250,00"),
                ],
            );
            test_app::upload(&app, &[("pluss.pdf", &pluss)]).await;

            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            let other = row(&app, "DNB Sparekonto Pluss", 10_000_00).await;
            for leg in [&out, &into, &other] {
                assert_eq!(leg.transfer, None);
                assert!(leg.payee.is_some());
            }
            assert_eq!(out.date, "2025-01-17");
            assert_eq!(into.date, "2025-01-18");
            assert!(reviewed_amounts(&app).await.contains(&-10_000_00));

            let mut tx = app.ledger.pool().acquire().await.unwrap();
            let mut expected = vec![(out.id, into.id), (out.id, other.id)];
            expected.sort();
            assert_eq!(super::super::proposed(&mut tx).await.unwrap(), expected);
        }

        #[tokio::test]
        async fn statements_read_again_keep_the_transfer_and_each_legs_date() {
            let app = app().await;
            let savings = savings_with("18.01.25");
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings),
                ],
            )
            .await;

            // As if an older importer had read both (US-28).
            for of in [sample("dnb-current"), savings] {
                sqlx::query("UPDATE statement_import SET importer = 'dnb-0' WHERE document_id = ?")
                    .bind(test_app::id_of(&app, &of).await)
                    .execute(app.ledger.pool())
                    .await
                    .unwrap();
            }
            let response = test_app::request(&app, "POST", READ_AGAIN_PATH, None).await;
            assert_eq!(response.status(), StatusCode::OK);

            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert_eq!(out.transfer.unwrap().row_id, into.id);
            assert_eq!(into.transfer.unwrap().row_id, out.id);
            assert_eq!(out.date, "2025-01-17");
            assert_eq!(into.date, "2025-01-18");
        }

        #[tokio::test]
        async fn a_leg_kmymoney_categorized_is_taken_out_of_its_transfer_with_the_category() {
            let app = app().await;
            sqlx::query("INSERT INTO category (name_de, name_no) VALUES ('Zinsen', 'Renter')")
                .execute(app.ledger.pool())
                .await
                .unwrap();
            let savings = savings_with("18.01.25");
            test_app::upload(
                &app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("sparekonto.pdf", &savings),
                ],
            )
            .await;
            assert!(
                row(&app, "DNB Sparekonto", 10_000_00)
                    .await
                    .transfer
                    .is_some()
            );

            // KMyMoney had the money coming in as income (US-29).
            let read = crate::import::read(&savings).unwrap().result.unwrap();
            let printed = read
                .transactions
                .iter()
                .find(|printed| printed.amount == 10_000_00)
                .unwrap();
            test_app::send_pairs(
                &app,
                vec![Pair {
                    account: "DNB Sparekonto".into(),
                    bank: "DNB".into(),
                    date: printed.booking_date.clone(),
                    amount: 10_000_00,
                    statement_text: printed.statement_text.clone(),
                    payee: None,
                    splits: vec![PairSplit {
                        category: "Zinsen".into(),
                        amount: 10_000_00,
                        currency: "NOK".into(),
                    }],
                    take_over: true,
                }],
            )
            .await;

            let into = row(&app, "DNB Sparekonto", 10_000_00).await;
            assert_eq!(into.transfer, None);
            assert_eq!(into.date, "2025-01-18");
            assert_eq!(
                into.category,
                Categorized::One {
                    name: "Zinsen".into()
                }
            );
            let out = row(&app, "DNB brukskonto", -10_000_00).await;
            assert_eq!(out.transfer, None);
            assert_eq!(out.category, Categorized::None);
        }
    }
}
