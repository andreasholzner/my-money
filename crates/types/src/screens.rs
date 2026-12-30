//! The screens of the single-page app (ADR-0006), listed once: the server
//! serves the app at each and switches the language back to it (US-7); the
//! SPA's router has a route for each, which its tests hold to this list.

/// A screen of the app: its path, as the server declares it, ids written
/// `{name}`, and the one query it may carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub path: &'static str,
    /// The query's key, its value an id or empty.
    pub query: Option<&'static str>,
}

/// The settings screen, where the server's page of a new API key leads
/// back to (US-8).
pub const SETTINGS_SCREEN: &str = "/settings";

/// Every screen of the app, each with the story that made it.
pub const SCREENS: &[Screen] = &[
    // The start screen (US-70).
    screen("/"),
    // An account's transactions (US-16), from a row on if given.
    Screen {
        path: "/accounts/{id}",
        query: Some("at"),
    },
    // Every security of every depot (US-61); a security's page (US-60).
    screen("/securities"),
    screen("/securities/{id}"),
    // The settings (US-8, US-12, US-77, US-78).
    screen(SETTINGS_SCREEN),
    // Uploading statements (US-17); the documents to file (US-19).
    screen("/upload"),
    screen("/to-file"),
    // The statements filed but not imported (US-23), to read again
    // (US-28), most likely missing (US-30), flagged (US-34).
    screen("/not-imported"),
    screen("/read-again"),
    screen("/missing"),
    screen("/flagged"),
    // The transactions to review (US-40).
    screen("/review"),
    // The proposed transfers (US-47); the open ones (US-48).
    screen("/transfers"),
    screen("/transfers/open"),
    // The payees (US-37); the categories (US-43).
    screen("/payees"),
    screen("/categories"),
    // Income and spending per category (US-50); chosen categories over
    // the years (US-52).
    screen("/reports/spending"),
    screen("/reports/trends"),
    // The statement archive (US-20), at an account's documents if given;
    // a document of it.
    Screen {
        path: "/archive",
        query: Some("account"),
    },
    screen("/archive/{id}"),
];

/// A screen that takes no query.
const fn screen(path: &'static str) -> Screen {
    Screen { path, query: None }
}

impl Screen {
    /// Whether `path`, with its query, is this screen: each id one or more
    /// digits, the query this screen's key with digits or nothing.
    pub fn matches(&self, path: &str) -> bool {
        let (path, query) = match path.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (path, None),
        };
        let query_fits = match (query, self.query) {
            (None, _) => true,
            (Some(query), Some(key)) => query
                .strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
                .is_some_and(|value| value.is_empty() || digits(value)),
            (Some(_), None) => false,
        };
        let mut given = path.split('/');
        let mut declared = self.path.split('/');
        let path_fits = loop {
            match (given.next(), declared.next()) {
                (None, None) => break true,
                (Some(given), Some(declared)) if declared.starts_with('{') => {
                    if !digits(given) {
                        break false;
                    }
                }
                (Some(given), Some(declared)) if given == declared => {}
                _ => break false,
            }
        };
        query_fits && path_fits
    }
}

/// Whether `text` is an id: one or more ASCII digits.
fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCOUNT: Screen = Screen {
        path: "/accounts/{id}",
        query: Some("at"),
    };

    #[test]
    fn a_screen_is_its_path_with_digits_for_its_ids_and_its_query() {
        for path in ["/accounts/12", "/accounts/12?at=345", "/accounts/12?at="] {
            assert!(ACCOUNT.matches(path), "{path}");
        }
    }

    #[test]
    fn a_path_that_only_looks_like_the_screen_is_not_it() {
        for path in [
            "/accounts/",
            "/accounts",
            "/accounts/x",
            "/accounts/12/",
            "/accounts/12/../../x",
            "/accounts//12",
            "//accounts/12",
            "https://example.com/accounts/12",
            "/accounts/12?at=//example.com",
            "/accounts/12?at=3&x=4",
            "/accounts/12?account=3",
            "/accounts/12?",
        ] {
            assert!(!ACCOUNT.matches(path), "{path}");
        }
    }

    #[test]
    fn an_id_is_one_whole_segment() {
        let document = screen("/archive/{id}");
        assert!(document.matches("/archive/34"));
        for path in [
            "/archive/",
            "/archive/34/../x",
            "/archive/3x",
            "/archive/34?account=1",
        ] {
            assert!(!document.matches(path), "{path}");
        }
    }

    #[test]
    fn a_screen_without_a_query_takes_none() {
        let securities = Screen {
            path: "/securities",
            query: None,
        };
        assert!(securities.matches("/securities"));
        assert!(!securities.matches("/securities?at="));
        assert!(!securities.matches("/securities/"));
    }

    #[test]
    fn the_start_screen_is_only_the_root() {
        let start = Screen {
            path: "/",
            query: None,
        };
        assert!(start.matches("/"));
        assert!(!start.matches(""));
        assert!(!start.matches("//"));
        assert!(!start.matches("/x"));
    }
}
