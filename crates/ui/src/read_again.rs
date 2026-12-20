//! Reading statements again (US-28): after the recognizer or an importer
//! changed, the statements they read before, read all again with one tap;
//! then the statements that changed, each with what changed and leading to
//! it in the statement archive.

use dioxus::prelude::*;
use my_money_types::ReadAgain;

use crate::{Route, api, use_language};

/// Where reading again stands.
#[derive(Clone, PartialEq)]
enum State {
    Idle,
    Reading,
    Failed,
    Done(ReadAgain),
}

/// How many statements are to read again, read when the screen opens, and
/// the button that reads them.
#[component]
pub fn ReadAgainScreen() -> Element {
    let (language, texts) = use_language();
    let pending = use_resource(api::to_read_again);
    let mut state = use_signal(|| State::Idle);
    let read = move |_| async move {
        state.set(State::Reading);
        state.set(match api::read_again().await {
            Ok(changed) => State::Done(changed),
            Err(_) => State::Failed,
        });
    };
    rsx! {
        h1 { {texts.read_again_title} }
        match (state(), &*pending.read()) {
            (State::Idle, None) => rsx! {
                p { {texts.loading} }
            },
            (State::Idle, Some(Err(_))) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            (State::Idle, Some(Ok(pending))) if pending.statements == 0 => rsx! {
                p { {texts.nothing_to_read_again} }
            },
            (State::Idle, Some(Ok(pending))) => rsx! {
                p { {(texts.statements_to_read_again)(&pending.banks.join(", "), pending.statements)} }
                p { {texts.read_again_explained} }
                button { class: "read-again", onclick: read, {texts.read_again_button} }
            },
            (State::Reading, _) => rsx! {
                section { role: "status",
                    p { {texts.reading_again} }
                    progress {}
                }
            },
            (State::Failed, _) => rsx! {
                p { role: "alert", {texts.read_again_failed} }
            },
            (State::Done(changed), _) if changed.statements.is_empty() => rsx! {
                p { {texts.nothing_changed} }
            },
            (State::Done(changed), _) => rsx! {
                p { {texts.all_read_again} }
                ul { class: "read-again",
                    for statement in changed.statements.iter() {
                        li { key: "{statement.id}",
                            if statement.filing.is_some() {
                                Link { to: Route::DocumentScreen { id: statement.id },
                                    {texts.filed_now(language, statement.filing.as_ref())}
                                }
                            } else {
                                Link { to: Route::ToFileScreen {},
                                    {texts.filed_now(language, None)}
                                }
                            }
                            ul { class: "changes",
                                for change in statement.changes.iter() {
                                    li { {texts.statement_change(language, change)} }
                                }
                            }
                        }
                    }
                }
            },
        }
    }
}
