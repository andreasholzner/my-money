//! The statements most likely missing (US-30): gaps between an account's
//! statements and statements overdue, by bank and account, each leading to
//! the account's documents in the archive.

use dioxus::prelude::*;

use crate::{Route, api, use_language};

/// The list, read when the screen opens.
#[component]
pub fn MissingScreen() -> Element {
    let (language, texts) = use_language();
    let list = use_resource(api::missing);
    rsx! {
        h1 { {texts.missing_title} }
        p { {texts.missing_explained} }
        match &*list.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(list)) if list.missing.is_empty() => rsx! {
                p { {texts.nothing_missing} }
            },
            Some(Ok(list)) => rsx! {
                ul { class: "missing",
                    for gap in list.missing.iter() {
                        li {
                            Link { to: Route::ArchiveScreen { account: gap.account_id.to_string() },
                                "{gap.bank} · {gap.account}"
                            }
                            p { {texts.missing(language, &gap.missing, gap.statements)} }
                        }
                    }
                }
            },
        }
    }
}
