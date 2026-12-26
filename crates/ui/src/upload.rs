//! Uploading statements (US-17): several PDFs, or zips of them (US-91),
//! chosen at once, from the
//! desktop's file dialog or the phone's file picker, sent in one batch; then
//! one line per file saying where it was filed, that it waits to be filed
//! (US-19), that it was already there, or why it was refused. The last
//! batch's lines go as soon as new files are being chosen, and a batch under
//! way shows how far it is.

use dioxus::prelude::*;
use my_money_types::{Outcome, StatementChange, UploadLine};
use wasm_bindgen::JsCast;

use crate::{Route, api, use_language};

/// The file input's id, to read the chosen files from.
const FILE_INPUT: &str = "statement-files";

/// Where the screen is: before a batch, while one is sent or read, after.
#[derive(Clone, PartialEq)]
enum State {
    Idle,
    /// `files` files on their way; once the browser tells, `sent` bytes of
    /// how many in all gone out.
    Sending {
        files: u32,
        sent: Option<(f64, f64)>,
    },
    /// All sent: the server recognizes and files them.
    Filing {
        files: u32,
    },
    Done(Vec<UploadLine>),
    Failed,
}

impl State {
    fn busy(&self) -> bool {
        matches!(self, State::Sending { .. } | State::Filing { .. })
    }
}

#[component]
pub fn UploadScreen() -> Element {
    let (language, texts) = use_language();
    let mut state = use_signal(|| State::Idle);
    let send = move |_| async move {
        let Some(input) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.get_element_by_id(FILE_INPUT))
            .and_then(|element| element.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(files) = input.files().filter(|files| files.length() > 0) else {
            return;
        };
        let count = files.length();
        state.set(State::Sending {
            files: count,
            sent: None,
        });
        let answer = api::upload(&files, move |sent, total| {
            state.set(if sent < total {
                State::Sending {
                    files: count,
                    sent: Some((sent, total)),
                }
            } else {
                State::Filing { files: count }
            });
        })
        .await;
        // Emptied, so the same files can be chosen again.
        input.set_value("");
        state.set(match answer {
            Ok(upload) => State::Done(upload.lines),
            Err(_) => State::Failed,
        });
    };
    let busy = state.read().busy();
    rsx! {
        h1 { {texts.upload} }
        p { {texts.upload_explained} }
        label { class: "choose-files",
            {texts.choose_files}
            input {
                id: FILE_INPUT,
                r#type: "file",
                multiple: true,
                accept: ".pdf,application/pdf,.zip,application/zip",
                disabled: busy,
                // The phone may take a while to hand the chosen files over:
                // the last batch's lines are gone from the moment of choosing.
                onclick: move |_| {
                    if !state.peek().busy() {
                        state.set(State::Idle);
                    }
                },
                onchange: send,
            }
        }
        match state() {
            State::Idle => rsx! {},
            State::Sending { files, sent: None } => rsx! {
                section { class: "upload-progress", role: "status",
                    p { {(texts.sending)(files)} }
                    // No value until the browser tells how much is sent.
                    progress {}
                }
            },
            State::Sending { files, sent: Some((sent, total)) } => rsx! {
                section { class: "upload-progress", role: "status",
                    p {
                        {(texts.sending)(files)}
                        " "
                        {(texts.sent_of)(language.format_decimal(megabytes(sent), 1), language.format_decimal(megabytes(total), 1))}
                    }
                    progress { max: "{total}", value: "{sent}" }
                }
            },
            State::Filing { files } => rsx! {
                section { class: "upload-progress", role: "status",
                    p { {(texts.filing)(files)} }
                    // No value: under way, for as long as it takes.
                    progress {}
                }
            },
            State::Failed => rsx! { p { role: "alert", {texts.upload_failed} } },
            State::Done(lines) => rsx! {
                ul { class: "upload-lines",
                    for line in lines.iter() {
                        li { class: outcome_class(&line.outcome),
                            span { class: "file", {line.file.clone()} }
                            span { class: "outcome", {texts.outcome(language, &line.outcome)} }
                            // Gone with what the owner set on them, as a
                            // statement it replaced had them (US-41).
                            if !line.gone.is_empty() {
                                ul { class: "changes",
                                    for gone in line.gone.iter() {
                                        li {
                                            {texts.statement_change(language, &StatementChange::Gone {
                                                transaction: gone.transaction.clone(),
                                                interpretation: Some(gone.interpretation.clone()),
                                            })}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // What was kept to file is asked about there (US-19).
                if lines.iter().any(|line| matches!(line.outcome, Outcome::ToFile(_))) {
                    p { Link { to: Route::ToFileScreen {}, {texts.go_to_file} } }
                }
                // What was not imported is listed there (US-23).
                if lines.iter().any(|line| matches!(line.outcome, Outcome::NotImported { .. })) {
                    p { Link { to: Route::NotImportedScreen {}, {texts.go_to_not_imported} } }
                }
            },
        }
    }
}

/// `bytes` in tenths of a megabyte, to show with one decimal.
fn megabytes(bytes: f64) -> i64 {
    (bytes / 100_000.0).round() as i64
}

/// The class a file's line has, by what became of it.
fn outcome_class(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Filed(_) | Outcome::Imported { .. } | Outcome::Replaced { .. } => "filed",
        Outcome::NotImported { .. } => "not-imported",
        Outcome::ToFile(_) => "to-file",
        Outcome::AlreadyThere { .. } => "already-there",
        Outcome::Refused(_) => "refused",
    }
}
