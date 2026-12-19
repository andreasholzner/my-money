//! The statement archive (US-20): every filed document, by bank and then by
//! account, closed accounts included, each account's newest first. An
//! account's documents fold away, so the bank's accounts fit on the phone;
//! opened at an account, from its page, its documents are open and in view.
//! A document opens with how it is filed and who filed it, and as its PDF.

use dioxus::prelude::*;
use my_money_types::{ArchiveEntry, document_pdf_path};

use crate::{Route, api, use_language};

/// The archive; at the account `account` (its id), if given.
#[component]
pub fn ArchiveScreen(account: String) -> Element {
    let (_, texts) = use_language();
    let archive = use_resource(api::archive);
    let chosen = account.parse::<i64>().ok();
    // The chosen account in view, once its documents are shown.
    use_effect(move || {
        if matches!(&*archive.read(), Some(Ok(_)))
            && let Some(id) = chosen
            && let Some(element) = web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.get_element_by_id(&format!("account-{id}")))
        {
            element.scroll_into_view();
        }
    });
    rsx! {
        h1 { {texts.archive} }
        match &*archive.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(archive)) => {
                let found = chosen
                    .is_none_or(|id| {
                        archive.banks.iter().flat_map(|bank| &bank.accounts).any(|a| a.id == id)
                    });
                rsx! {
                    if !found {
                        p { class: "no-documents", {texts.no_documents_for_account} }
                    }
                    if archive.banks.is_empty() {
                        p { {texts.archive_empty} }
                    }
                    for bank in archive.banks.iter() {
                        section { key: "{bank.name}", class: "archive-bank",
                            h2 { {bank.name.clone()} }
                            for account in bank.accounts.iter() {
                                details {
                                    key: "{account.id}",
                                    id: "account-{account.id}",
                                    class: if account.closed { "archive-account closed" } else { "archive-account" },
                                    open: chosen == Some(account.id),
                                    summary {
                                        span { class: "name", {account.name.clone()} }
                                        if account.closed {
                                            " ({texts.closed})"
                                        }
                                        span { class: "count", {(texts.documents)(account.documents.len())} }
                                    }
                                    Entries { entries: account.documents.clone() }
                                }
                            }
                            if !bank.documents.is_empty() {
                                details { class: "archive-account no-account",
                                    summary {
                                        span { class: "name", {texts.no_account_documents} }
                                        span { class: "count", {(texts.documents)(bank.documents.len())} }
                                    }
                                    Entries { entries: bank.documents.clone() }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// An account's or a bank's documents, each leading to itself.
#[component]
fn Entries(entries: Vec<ArchiveEntry>) -> Element {
    let (language, texts) = use_language();
    rsx! {
        ul { class: "archive-documents",
            for entry in entries.iter() {
                li { key: "{entry.id}",
                    Link { to: Route::DocumentScreen { id: entry.id }, {texts.entry(language, &entry.kind)} }
                }
            }
        }
    }
}

/// A filed document: what it is, how it is filed and who filed it, and its
/// PDF, shown beside it where the screen has room and opened in the
/// browser's own viewer from the link.
#[component]
pub fn DocumentScreen(id: i64) -> Element {
    let (language, texts) = use_language();
    let document = use_resource(use_reactive((&id,), |(id,)| api::archived_document(id)));
    match &*document.read() {
        None => rsx! {
            p { {texts.loading} }
        },
        Some(Err(_)) => rsx! {
            p { role: "alert", {texts.failed} }
            Link { to: Route::ArchiveScreen { account: String::new() }, {texts.back_to_archive} }
        },
        Some(Ok(document)) => {
            let filing = &document.filing;
            let account = filing.account.as_deref().unwrap_or(texts.no_account_now);
            let back = Route::ArchiveScreen {
                account: document
                    .account_id
                    .map(|id| id.to_string())
                    .unwrap_or_default(),
            };
            rsx! {
                div { class: "archived-document",
                    h1 { {texts.entry(language, &filing.kind)} }
                    p { class: "filed-under", "{texts.filed_under}: {filing.bank} · {account}" }
                    p { class: "filed-by",
                        if document.recognized {
                            {texts.recognized_by_app}
                        } else {
                            {texts.filed_by_hand}
                        }
                    }
                    p { class: "uploaded",
                        "{texts.uploaded_as} {document.file} · {language.format_moment(&document.uploaded_at)}"
                    }
                    p { class: "links",
                        a {
                            href: document_pdf_path(id),
                            target: "_blank",
                            rel: "noopener",
                            {texts.open_pdf}
                        }
                        Link { to: back, {texts.back_to_archive} }
                    }
                    iframe {
                        class: "pdf",
                        src: document_pdf_path(id),
                        title: texts.entry(language, &filing.kind),
                    }
                }
            }
        }
    }
}
