//! The statements most likely missing (US-30): gaps between an account's
//! statements, and statements overdue. Each account's rhythm comes from its
//! own statements: the usual interval between them.
//!
//! Every statement filed under an account counts, imported or not, except
//! one replaced by a later issued one (US-27), whose days that one covers.

use std::collections::{BTreeMap, BTreeSet};

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{Gap, Kind, Missing, MissingStatement, MissingStatements, Numbers, Period};
use time::{Date, Duration, OffsetDateTime, format_description::well_known::Iso8601, macros::date};

use crate::archive;
use crate::ledger::Ledger;

/// Only statements missing from the cutover on count: before it, the
/// history comes from KMyMoney.
const CUTOVER: Date = date!(2025 - 01 - 01);

/// How much later than its usual interval a statement may come before it is
/// overdue.
const GRACE: Duration = Duration::weeks(2);

/// The interval of an account with a single statement: monthly.
const MONTHLY: Duration = Duration::days(31);

/// GET [`my_money_types::MISSING_PATH`].
pub async fn list(State(ledger): State<Ledger>) -> Response {
    match missing_statements(&ledger, OffsetDateTime::now_utc().date()).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => {
            tracing::error!("Listing the statements missing failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The statements most likely missing on `today`, of every account, by bank
/// and account name.
pub async fn missing_statements(ledger: &Ledger, today: Date) -> anyhow::Result<MissingStatements> {
    let accounts = crate::account_number::accounts(ledger).await?;
    let replaced: BTreeSet<i64> = sqlx::query_scalar(
        "SELECT document_id FROM statement_set_aside WHERE replaced_by IS NOT NULL",
    )
    .fetch_all(ledger.pool())
    .await?
    .into_iter()
    .collect();
    let numbers: BTreeMap<i64, i64> = sqlx::query_as::<_, (i64, i64)>(
        "SELECT document_id, number FROM statement_import WHERE number IS NOT NULL",
    )
    .fetch_all(ledger.pool())
    .await?
    .into_iter()
    .collect();
    let mut by_account: BTreeMap<i64, (String, Vec<Statement>)> = BTreeMap::new();
    for placed in archive::filed(ledger).await? {
        let id = placed.document.id;
        if replaced.contains(&id) {
            continue;
        }
        let archive::Where::Filed {
            filing,
            account: Some(account),
        } = placed.place
        else {
            continue;
        };
        let Kind::Statement(period) = filing.kind else {
            continue;
        };
        let Ok(end) = day(&period.end) else {
            continue;
        };
        let start = period.start.as_deref().map(day).transpose().ok().flatten();
        by_account
            .entry(account)
            .or_insert_with(|| (filing.bank, Vec::new()))
            .1
            .push(Statement {
                start,
                end,
                number: numbers.get(&id).copied(),
            });
    }
    let mut gaps = Vec::new();
    for account in &accounts {
        let Some((bank, statements)) = by_account.get(&account.id) else {
            continue;
        };
        for (count, missing) in missing(statements, !account.closed, today) {
            gaps.push(MissingStatement {
                account_id: account.id,
                bank: bank.clone(),
                account: account.name.clone(),
                statements: count,
                missing,
            });
        }
    }
    // Stable: each account's gaps stay oldest first.
    gaps.sort_by(|a, b| (&a.bank, &a.account).cmp(&(&b.bank, &b.account)));
    Ok(MissingStatements { missing: gaps })
}

/// How many statements are most likely missing on `today`, in all.
pub async fn count(ledger: &Ledger, today: Date) -> anyhow::Result<u64> {
    let listed = missing_statements(ledger, today).await?;
    Ok(listed.missing.iter().map(|gap| gap.statements).sum())
}

/// The day `YYYY-MM-DD`.
pub(crate) fn day(text: &str) -> Result<Date, time::error::Parse> {
    Date::parse(text, &Iso8601::DATE)
}

/// One of an account's statements in the archive, as far as gaps go: its
/// period, and its number if its importer read one.
#[derive(Clone, Debug)]
pub struct Statement {
    /// `None` for an account's first statement.
    pub start: Option<Date>,
    pub end: Date,
    pub number: Option<i64>,
}

/// What of an account's `statements` is most likely missing on `today`,
/// with how many statements each, oldest first. Only an `open` account's
/// statements are overdue.
pub fn missing(statements: &[Statement], open: bool, today: Date) -> Vec<(u64, Missing)> {
    let mut statements = statements.to_vec();
    statements.sort_by_key(|statement| (statement.end, statement.start));
    let interval = usual_interval(&statements);
    let mut found = Vec::new();
    let mut covered: Option<Date> = None;
    let mut last: Option<&Statement> = None;
    for statement in &statements {
        let (days, numbers) = last.map_or((None, None), |last| between(last, statement));
        if days.is_some() || numbers.is_some() {
            let by_days = days.map_or(0, |(from, to)| {
                how_many(to - from + Duration::days(1), interval)
            });
            let by_numbers = numbers.map_or(0, |numbers| (numbers.last - numbers.first + 1) as u64);
            found.push((
                by_days.max(by_numbers),
                Missing::Gap {
                    days: days.map(|(from, to)| Period {
                        start: Some(from.to_string()),
                        end: to.to_string(),
                    }),
                    numbers,
                },
            ));
        }
        covered = covered.max(Some(statement.end));
        last = Some(statement);
    }
    if let Some(covered) = covered.filter(|_| open) {
        let covered = covered.max(CUTOVER - Duration::days(1));
        let late = (today - covered - GRACE).whole_days() - 1;
        if late >= interval.whole_days() {
            found.push((
                (late / interval.whole_days()) as u64,
                Missing::Overdue {
                    since: (covered + Duration::days(1)).to_string(),
                },
            ));
        }
    }
    found
}

/// What is most likely missing between `earlier` and `later`, the
/// statements following each other by their end: the days from the cutover
/// on that neither covers, and the numbers skipped.
fn between(earlier: &Statement, later: &Statement) -> (Option<(Date, Date)>, Option<Numbers>) {
    let days = match later.start {
        Some(start) if start > earlier.end + Duration::days(1) => Some((
            (earlier.end + Duration::days(1)).max(CUTOVER),
            start - Duration::days(1),
        ))
        .filter(|(from, to)| from <= to),
        _ => None,
    };
    (days, skipped(earlier, later))
}

/// Why `later` most likely does not continue `earlier`, the statement
/// before it by period (US-34): a statement missing between them, by the
/// days neither covers or the numbers skipped; or their periods overlap.
pub fn gap(earlier: &Statement, later: &Statement) -> Option<Gap> {
    if later.start.is_some_and(|start| start <= earlier.end) {
        return Some(Gap::Overlap);
    }
    match between(earlier, later) {
        (None, None) => None,
        (days, numbers) => Some(Gap::Missing {
            days: days.map(|(from, to)| Period {
                start: Some(from.to_string()),
                end: to.to_string(),
            }),
            numbers,
        }),
    }
}

/// The numbers skipped between `earlier` and `later`, the statements
/// following each other. Numbers start again at 1 each year, so only those
/// of one year count.
fn skipped(earlier: &Statement, later: &Statement) -> Option<Numbers> {
    let (Some(earlier_number), Some(later_number)) = (earlier.number, later.number) else {
        return None;
    };
    (earlier.end >= CUTOVER
        && earlier.end.year() == later.end.year()
        && later_number > earlier_number + 1)
        .then_some(Numbers {
            first: earlier_number + 1,
            last: later_number - 1,
        })
}

/// The usual interval between the ends of `statements`, sorted by their
/// end: the median, or [`MONTHLY`] for a single statement.
fn usual_interval(statements: &[Statement]) -> Duration {
    let mut intervals: Vec<Duration> = statements
        .windows(2)
        .map(|pair| pair[1].end - pair[0].end)
        .filter(|interval| interval.is_positive())
        .collect();
    intervals.sort();
    intervals
        .get(intervals.len() / 2)
        .copied()
        .unwrap_or(MONTHLY)
}

/// How many statements of `interval` most likely fit into `days`: at least
/// one.
fn how_many(days: Duration, interval: Duration) -> u64 {
    let statements = (days.whole_days() as f64 / interval.whole_days() as f64).round();
    statements.max(1.0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use my_money_types::{Numbers, Period};
    use time::macros::date;

    const TODAY: Date = date!(2025 - 12 - 20);

    fn statement(start: Date, end: Date, number: Option<i64>) -> Statement {
        Statement {
            start: Some(start),
            end,
            number,
        }
    }

    /// The monthly statements of 2025 from `first` to `last` month, numbered
    /// by month.
    fn months(first: u8, last: u8) -> Vec<Statement> {
        (first..=last)
            .map(|month| {
                let month = time::Month::try_from(month).unwrap();
                let start = Date::from_calendar_date(2025, month, 1).unwrap();
                let end = Date::from_calendar_date(2025, month, month.length(2025)).unwrap();
                statement(start, end, Some(month as i64))
            })
            .collect()
    }

    fn gap(start: &str, end: &str) -> Missing {
        Missing::Gap {
            days: Some(Period {
                start: Some(start.into()),
                end: end.into(),
            }),
            numbers: None,
        }
    }

    #[test]
    fn monthly_statements_without_gaps_up_to_last_month_miss_nothing() {
        assert_eq!(missing(&months(1, 11), true, TODAY), vec![]);
    }

    #[test]
    fn days_no_statement_covers_between_two_are_a_gap_of_as_many_statements_as_fit() {
        let mut statements = months(1, 3);
        statements.extend(months(6, 11));
        for statement in &mut statements {
            statement.number = None;
        }

        assert_eq!(
            missing(&statements, true, TODAY),
            vec![(2, gap("2025-04-01", "2025-05-31"))]
        );
    }

    #[test]
    fn a_statement_missing_by_its_days_and_its_number_is_one_gap_with_both() {
        let mut statements = months(1, 11);
        statements.remove(5);

        assert_eq!(
            missing(&statements, true, TODAY),
            vec![(
                1,
                Missing::Gap {
                    days: Some(Period {
                        start: Some("2025-06-01".into()),
                        end: "2025-06-30".into(),
                    }),
                    numbers: Some(Numbers { first: 6, last: 6 }),
                }
            )]
        );
    }

    #[test]
    fn numbers_skipped_with_the_days_covered_are_a_gap_of_as_many_statements() {
        let mut statements = months(1, 11);
        for statement in &mut statements[5..] {
            statement.number = statement.number.map(|number| number + 2);
        }

        assert_eq!(
            missing(&statements, true, TODAY),
            vec![(
                2,
                Missing::Gap {
                    days: None,
                    numbers: Some(Numbers { first: 6, last: 7 }),
                }
            )]
        );
    }

    #[test]
    fn numbers_start_again_at_one_each_year() {
        let mut statements = vec![
            statement(date!(2025 - 11 - 01), date!(2025 - 11 - 30), Some(11)),
            statement(date!(2025 - 12 - 01), date!(2025 - 12 - 31), Some(12)),
            statement(date!(2026 - 01 - 01), date!(2026 - 01 - 31), Some(1)),
            statement(date!(2026 - 02 - 01), date!(2026 - 02 - 28), Some(2)),
        ];
        assert_eq!(missing(&statements, true, date!(2026 - 03 - 20)), vec![]);

        // Without December's, its number is not known to be missing: the
        // days are.
        statements.remove(1);
        assert_eq!(
            missing(&statements, true, date!(2026 - 03 - 20)),
            vec![(1, gap("2025-12-01", "2025-12-31"))]
        );
    }

    #[test]
    fn an_open_account_is_overdue_once_its_last_statement_ended_more_than_its_interval_and_two_weeks_ago()
     {
        // The last ended on 31.10., the interval is 31 days: due by 15.12.
        let statements = months(1, 10);
        assert_eq!(missing(&statements, true, date!(2025 - 12 - 15)), vec![]);
        assert_eq!(
            missing(&statements, true, date!(2025 - 12 - 16)),
            vec![(
                1,
                Missing::Overdue {
                    since: "2025-11-01".into()
                }
            )]
        );
        // November's and December's by 15.01.
        assert_eq!(missing(&statements, true, date!(2026 - 01 - 15))[0].0, 1);
        assert_eq!(
            missing(&statements, true, date!(2026 - 01 - 16)),
            vec![(
                2,
                Missing::Overdue {
                    since: "2025-11-01".into()
                }
            )]
        );
    }

    #[test]
    fn the_interval_is_the_accounts_own() {
        let quarters = vec![
            statement(date!(2025 - 01 - 01), date!(2025 - 03 - 31), None),
            statement(date!(2025 - 04 - 01), date!(2025 - 06 - 30), None),
            statement(date!(2025 - 07 - 01), date!(2025 - 09 - 30), None),
        ];
        // 92 days and two weeks after 30.09.: 14.01.
        assert_eq!(missing(&quarters, true, date!(2026 - 01 - 14)), vec![]);
        assert_eq!(
            missing(&quarters, true, date!(2026 - 01 - 15)),
            vec![(
                1,
                Missing::Overdue {
                    since: "2025-10-01".into()
                }
            )]
        );
    }

    #[test]
    fn an_account_with_a_single_statement_counts_as_monthly() {
        let single = vec![statement(
            date!(2025 - 10 - 01),
            date!(2025 - 10 - 31),
            None,
        )];
        assert_eq!(missing(&single, true, date!(2025 - 12 - 15)), vec![]);
        assert_eq!(missing(&single, true, date!(2025 - 12 - 16)).len(), 1);
    }

    #[test]
    fn a_closed_account_is_never_overdue_but_can_have_gaps() {
        let mut statements = months(1, 3);
        statements.extend(months(5, 6));
        assert_eq!(
            missing(&statements, false, TODAY),
            vec![(
                1,
                Missing::Gap {
                    days: Some(Period {
                        start: Some("2025-04-01".into()),
                        end: "2025-04-30".into(),
                    }),
                    numbers: Some(Numbers { first: 4, last: 4 }),
                }
            )]
        );
    }

    #[test]
    fn gaps_before_2025_do_not_count() {
        let statements = vec![
            statement(date!(2024 - 01 - 01), date!(2024 - 01 - 31), Some(1)),
            statement(date!(2024 - 03 - 01), date!(2024 - 03 - 31), Some(3)),
            statement(date!(2024 - 04 - 01), date!(2024 - 04 - 30), Some(5)),
        ];
        assert_eq!(missing(&statements, false, TODAY), vec![]);
    }

    #[test]
    fn a_gap_into_2025_counts_from_1_january_2025() {
        let statements = vec![
            statement(date!(2024 - 10 - 01), date!(2024 - 10 - 31), Some(10)),
            statement(date!(2024 - 11 - 01), date!(2024 - 11 - 30), Some(11)),
            statement(date!(2025 - 02 - 01), date!(2025 - 02 - 28), Some(2)),
        ];
        assert_eq!(
            missing(&statements, false, TODAY),
            vec![(1, gap("2025-01-01", "2025-01-31"))]
        );
    }

    #[test]
    fn an_open_account_whose_last_statement_ended_before_2025_misses_those_from_2025_on() {
        let statements = vec![
            statement(date!(2023 - 05 - 01), date!(2023 - 05 - 31), Some(5)),
            statement(date!(2023 - 06 - 01), date!(2023 - 06 - 30), Some(6)),
        ];
        // January to October 2025 are due by 20.12.2025, 30 days each.
        assert_eq!(
            missing(&statements, true, TODAY),
            vec![(
                11,
                Missing::Overdue {
                    since: "2025-01-01".into()
                }
            )]
        );
    }
}

#[cfg(test)]
mod http_tests {
    use crate::test_app::*;
    use my_money_types::{
        MISSING_PATH, Missing, MissingStatements, Period, THINGS_TO_DO_PATH, ThingToDo, ThingsToDo,
    };

    /// DNB's March statement of the current account: January's, its period
    /// changed.
    fn march() -> Vec<u8> {
        changed_all(
            "dnb-current",
            &[
                ("Ny saldo per 31.01.2025", "Ny saldo per 31.03.2025"),
                (
                    "Saldo forrige utskrift 31.12.2024",
                    "Saldo forrige utskrift 28.02.2025",
                ),
            ],
        )
    }

    #[tokio::test]
    async fn statements_missing_are_listed_by_account_and_counted_in_the_things_to_do() {
        let app = app(&history(accounts())).await;
        upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("mars.pdf", &march()),
            ],
        )
        .await;

        let listed: MissingStatements = get_json(&app, MISSING_PATH).await;

        let gaps: Vec<_> = listed
            .missing
            .iter()
            .map(|gap| (gap.bank.as_str(), gap.account.as_str(), &gap.missing))
            .collect();
        assert_eq!(
            gaps,
            vec![
                (
                    "DNB",
                    "DNB brukskonto",
                    &Missing::Gap {
                        days: Some(Period {
                            start: Some("2025-02-01".into()),
                            end: "2025-02-28".into(),
                        }),
                        numbers: None,
                    }
                ),
                (
                    "DNB",
                    "DNB brukskonto",
                    &Missing::Overdue {
                        since: "2025-04-01".into()
                    }
                ),
            ]
        );
        assert_eq!(listed.missing[0].statements, 1);
        let total: u64 = listed.missing.iter().map(|gap| gap.statements).sum();
        let things: ThingsToDo = get_json(&app, THINGS_TO_DO_PATH).await;
        assert!(
            things
                .lines
                .contains(&ThingToDo::Missing { statements: total }),
            "{things:?}"
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn without_statements_nothing_is_missing() {
        let app = app(&history(accounts())).await;

        let listed: MissingStatements = get_json(&app, MISSING_PATH).await;

        assert_eq!(listed.missing, vec![]);
        let things: ThingsToDo = get_json(&app, THINGS_TO_DO_PATH).await;
        assert!(
            !things
                .lines
                .iter()
                .any(|line| matches!(line, ThingToDo::Missing { .. })),
            "{things:?}"
        );
        app.ledger.close().await.unwrap();
    }
}
