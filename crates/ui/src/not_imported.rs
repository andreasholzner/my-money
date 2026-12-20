//! The statements filed but not imported (US-23): those an importer could
//! not read in full or that overlap another in part (US-27), oldest period
//! first, each with why and leading to it in the statement archive.

use dioxus::prelude::*;

use crate::{Route, api, use_language};

/// The list, read when the screen opens.
#[component]
pub fn NotImportedScreen() -> Element {
    let (language, texts) = use_language();
    let list = use_resource(api::not_imported);
    rsx! {
        h1 { {texts.not_imported_title} }
        p { {texts.not_imported_explained} }
        match &*list.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(list)) if list.statements.is_empty() => rsx! {
                p { {texts.nothing_not_imported} }
            },
            Some(Ok(list)) => rsx! {
                ul { class: "not-imported",
                    for statement in list.statements.iter() {
                        li { key: "{statement.id}",
                            Link { to: Route::DocumentScreen { id: statement.id },
                                {texts.filing(language, &statement.filing)}
                            }
                            p { class: "problem", {texts.import_problem(language, &statement.problem)} }
                        }
                    }
                }
            },
        }
    }
}
