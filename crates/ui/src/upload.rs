//! Uploading statements (US-17): several PDFs chosen at once, from the
//! desktop's file dialog or the phone's file picker, sent in one batch; then
//! one line per file saying where it was filed, that it was already there,
//! or why it was refused.

use dioxus::prelude::*;
use my_money_types::{Outcome, UploadLine};
use wasm_bindgen::JsCast;

use crate::{api, use_language};

/// The file input's id, to read the chosen files from.
const FILE_INPUT: &str = "statement-files";

/// Where the screen is: before a batch, while one is sent, after.
#[derive(Clone, PartialEq)]
enum State {
    Idle,
    Uploading,
    Done(Vec<UploadLine>),
    Failed,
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
        state.set(State::Uploading);
        let answer = api::upload(&files).await;
        // Emptied, so the same files can be chosen again.
        input.set_value("");
        state.set(match answer {
            Ok(upload) => State::Done(upload.lines),
            Err(_) => State::Failed,
        });
    };
    rsx! {
        h1 { {texts.upload} }
        p { {texts.upload_explained} }
        label { class: "choose-files",
            {texts.choose_files}
            input {
                id: FILE_INPUT,
                r#type: "file",
                multiple: true,
                accept: ".pdf,application/pdf",
                disabled: state() == State::Uploading,
                onchange: send,
            }
        }
        match state() {
            State::Idle => rsx! {},
            State::Uploading => rsx! { p { role: "status", {texts.uploading} } },
            State::Failed => rsx! { p { role: "alert", {texts.upload_failed} } },
            State::Done(lines) => rsx! {
                ul { class: "upload-lines",
                    for line in lines {
                        li { class: outcome_class(&line.outcome),
                            span { class: "file", {line.file.clone()} }
                            span { class: "outcome", {texts.outcome(language, &line.outcome)} }
                        }
                    }
                }
            },
        }
    }
}

/// The class a file's line has, by what became of it.
fn outcome_class(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Filed(_) => "filed",
        Outcome::AlreadyThere { .. } => "already-there",
        Outcome::Refused(_) => "refused",
    }
}
