//! What day it is, for every rule that depends on today: the system's in
//! the app, one fixed day in the tests, so that a test gives the same
//! result whatever the date it runs on. Moments, as when a session
//! expires or a document was uploaded, are the system's always.

use std::sync::{Arc, Mutex};

use time::{Date, OffsetDateTime};

/// The day every test's ledger sees, unless the test sets another.
#[cfg(test)]
pub const TEST_DAY: Date = time::macros::date!(2026 - 12 - 30);

/// Where today comes from. Clones share the day a test set.
#[derive(Clone)]
pub struct Clock {
    fixed: Option<Arc<Mutex<Date>>>,
}

impl Clock {
    /// Today is the system's, in UTC.
    pub fn system() -> Clock {
        Clock { fixed: None }
    }

    /// Today is `day`, until it is [set](Clock::set) to another.
    pub fn fixed(day: Date) -> Clock {
        Clock {
            fixed: Some(Arc::new(Mutex::new(day))),
        }
    }

    pub fn today(&self) -> Date {
        match &self.fixed {
            Some(day) => *day.lock().expect("no test panicked holding the day"),
            None => OffsetDateTime::now_utc().date(),
        }
    }

    /// Makes `day` today, for this clock and its clones; only a fixed one.
    #[cfg(test)]
    pub fn set(&self, day: Date) {
        let fixed = self.fixed.as_ref().expect("only a fixed clock is set");
        *fixed.lock().expect("no test panicked holding the day") = day;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn a_fixed_clock_says_its_day_and_its_clones_follow_when_it_is_set() {
        let clock = Clock::fixed(TEST_DAY);
        let clone = clock.clone();
        assert_eq!(clone.today(), TEST_DAY);
        clock.set(date!(2025 - 03 - 31));
        assert_eq!(clone.today(), date!(2025 - 03 - 31));
    }

    #[test]
    fn the_system_clock_says_the_systems_day() {
        let before = OffsetDateTime::now_utc().date();
        let today = Clock::system().today();
        assert!(before <= today && today <= OffsetDateTime::now_utc().date());
    }
}
