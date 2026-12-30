//! The things to do (US-11): what most likely needs doing, shown as lines in
//! the app's notifications, since the app never contacts the owner
//! (ADR-0007). Each line is worked out when asked for, from the ledger.
//!
//! A dismissed line is held only in memory, for every device alike: it stays
//! away until the machine stops when idle, and is back on the next use if it
//! is still due. Nothing about it is stored.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{
    DepotMismatch, NoPrice, TaskKind, ThingToDo, ThingsToDo, ThingsToDoQuery, ToReadAgain,
};
use time::{Duration, OffsetDateTime};

use crate::archive;
use crate::backup;
use crate::ledger::Ledger;
use crate::versions::Versions;

/// How old the last confirmed backup may be before the things to do remind
/// of it (US-12).
const BACKUP_DUE_AFTER: Duration = Duration::days(90);

/// The things to do of this run of the server: the ledger and the versions
/// they are worked out from, and the kinds dismissed since it started.
/// Clones share them.
#[derive(Clone)]
pub struct Reminders {
    ledger: Ledger,
    versions: Versions,
    dismissed: Arc<Mutex<BTreeSet<TaskKind>>>,
}

impl Reminders {
    /// The things to do of a server just started: nothing dismissed.
    pub fn new(ledger: Ledger, versions: Versions) -> Reminders {
        Reminders {
            ledger,
            versions,
            dismissed: Arc::default(),
        }
    }

    /// Every line due and not dismissed for an app built from `app`, in the
    /// order of [`TaskKind`].
    async fn lines(&self, app: Option<&str>) -> anyhow::Result<Vec<ThingToDo>> {
        let (today, now) = (self.ledger.today(), OffsetDateTime::now_utc());
        let flagged = crate::import::flagged(&self.ledger).await?;
        let due = [
            self.versions.reload_line(app),
            to_file_line(archive::to_file(&self.ledger).await?.len()),
            not_imported_line(crate::import::not_imported_count(&self.ledger).await?),
            read_again_line(crate::import::to_read_again(&self.ledger).await?),
            missing_line(crate::missing::count(&self.ledger, today).await?),
            flagged_line(flagged.statements.len()),
            depot_mismatches_line(&flagged.depots),
            proposed_transfers_line(crate::transfer::review::count(&self.ledger).await?),
            open_transfers_line(crate::transfer::open::old_count(&self.ledger, today).await?),
            to_review_line(crate::review::count(&self.ledger).await?),
            no_exchange_rate_line(crate::transfer::rates_missing(&self.ledger).await?),
            no_prices_line(crate::online_price::not_fetched(&self.ledger).await?),
            backup_line(backup::last_confirmed(&self.ledger).await?, now),
            self.versions.deploy_line().await,
        ];
        let dismissed = self.dismissed.lock().expect("never poisoned");
        let mut lines: Vec<ThingToDo> = due
            .into_iter()
            .flatten()
            .filter(|line| !dismissed.contains(&line.kind()))
            .collect();
        lines.sort_by_key(ThingToDo::kind);
        Ok(lines)
    }
}

/// The line of the documents to file (US-19): due while any waits.
fn to_file_line(documents: usize) -> Option<ThingToDo> {
    (documents > 0).then_some(ThingToDo::ToFile {
        documents: documents as u64,
    })
}

/// The line of the statements filed but not imported (US-23): due while
/// any is.
fn not_imported_line(statements: u64) -> Option<ThingToDo> {
    (statements > 0).then_some(ThingToDo::NotImported { statements })
}

/// The line of the statements to read again (US-28): due while any is.
fn read_again_line(pending: ToReadAgain) -> Option<ThingToDo> {
    (pending.statements > 0).then_some(ThingToDo::ReadAgain(pending))
}

/// The line of the statements most likely missing (US-30): due while any
/// is.
fn missing_line(statements: u64) -> Option<ThingToDo> {
    (statements > 0).then_some(ThingToDo::Missing { statements })
}

/// The line of the flagged statements (US-34): due while any is.
fn flagged_line(statements: usize) -> Option<ThingToDo> {
    (statements > 0).then_some(ThingToDo::Flagged {
        statements: statements as u64,
    })
}

/// The line of the documents of a depot saying what the ledger does not
/// hold (US-94): due while any does.
fn depot_mismatches_line(mismatches: &[DepotMismatch]) -> Option<ThingToDo> {
    let documents: BTreeSet<i64> = mismatches.iter().map(|m| m.document).collect();
    (!documents.is_empty()).then_some(ThingToDo::DepotMismatches {
        documents: documents.len() as u64,
    })
}

/// The line of the proposed transfers (US-47): due while any is.
fn proposed_transfers_line(transfers: u64) -> Option<ThingToDo> {
    (transfers > 0).then_some(ThingToDo::ProposedTransfers { transfers })
}

/// The line of the open transfers older than two weeks (US-48): due while
/// any is.
fn open_transfers_line(transfers: u64) -> Option<ThingToDo> {
    (transfers > 0).then_some(ThingToDo::OpenTransfers { transfers })
}

/// The line of the transactions to review (US-40): due while any is.
fn to_review_line(transactions: u64) -> Option<ThingToDo> {
    (transactions > 0).then_some(ThingToDo::ToReview { transactions })
}

/// The line of the exchange rates matching transfers could not fetch
/// (US-46): due while any is missing.
fn no_exchange_rate_line(missing: bool) -> Option<ThingToDo> {
    missing.then_some(ThingToDo::NoExchangeRate)
}

/// The line of the securities whose prices could not be fetched online
/// (US-59), each with why: due while any could not.
fn no_prices_line(securities: Vec<NoPrice>) -> Option<ThingToDo> {
    (!securities.is_empty()).then_some(ThingToDo::NoPrices { securities })
}

/// The backup's line (US-12): due when the last confirmed backup is more than
/// [`BACKUP_DUE_AFTER`] old at `now`, or there has been none.
pub fn backup_line(confirmed_at: Option<OffsetDateTime>, now: OffsetDateTime) -> Option<ThingToDo> {
    match confirmed_at {
        None => Some(ThingToDo::Backup { days_ago: None }),
        Some(confirmed_at) if now - confirmed_at > BACKUP_DUE_AFTER => Some(ThingToDo::Backup {
            days_ago: Some((now - confirmed_at).whole_days()),
        }),
        Some(_) => None,
    }
}

/// GET [`my_money_types::THINGS_TO_DO_PATH`].
pub async fn list(
    State(reminders): State<Reminders>,
    Query(query): Query<ThingsToDoQuery>,
) -> Response {
    match reminders.lines(query.app.as_deref()).await {
        Ok(lines) => Json(ThingsToDo { lines }).into_response(),
        Err(error) => {
            tracing::error!("Working out the things to do failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// POST [`my_money_types::DISMISS_ROUTE`]: the kind's line stays away, on
/// every device, until the server stops, however its count changes
/// meanwhile. A reload's line is not dismissed (US-77).
pub async fn dismiss(State(reminders): State<Reminders>, Path(kind): Path<String>) -> Response {
    let Some(kind) = TaskKind::from_code(&kind) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !kind.dismissable() {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    }
    reminders
        .dismissed
        .lock()
        .expect("never poisoned")
        .insert(kind);
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    const NOW: OffsetDateTime = datetime!(2026-12-19 12:00:00 UTC);

    #[test]
    fn a_backup_never_confirmed_is_due() {
        assert_eq!(
            backup_line(None, NOW),
            Some(ThingToDo::Backup { days_ago: None })
        );
    }

    #[test]
    fn a_backup_up_to_90_days_old_is_not_due() {
        assert_eq!(
            backup_line(Some(datetime!(2026-12-18 12:00:00 UTC)), NOW),
            None
        );
        assert_eq!(
            backup_line(Some(datetime!(2026-09-20 12:00:00 UTC)), NOW),
            None
        );
    }

    #[test]
    fn a_backup_more_than_90_days_old_is_due_with_its_age_in_whole_days() {
        assert_eq!(
            backup_line(Some(datetime!(2026-09-20 11:59:59 UTC)), NOW),
            Some(ThingToDo::Backup { days_ago: Some(90) })
        );
        assert_eq!(
            backup_line(Some(datetime!(2026-06-01 18:00:00 UTC)), NOW),
            Some(ThingToDo::Backup {
                days_ago: Some(200)
            })
        );
    }
}
