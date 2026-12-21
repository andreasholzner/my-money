//! The statement archive (US-20): every filed document, by bank and then by
//! account, closed accounts included, each account's newest first. An
//! account's documents fold away, so the bank's accounts fit on the phone;
//! opened at an account, from its page, its documents are open and in view.
//! A document opens with how it is filed and who filed it, and as its PDF;
//! one filed by hand or a bank document the app recognized is refiled with
//! the form used for filing, or sent back to the list to file (US-22).

use dioxus::prelude::*;
use my_money_types::{
    ArchiveEntry, ArchivedDocument, Discontinuity, FilingProblem, StatementImport,
    document_pdf_path,
};

use crate::to_file::HandForm;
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
                                        span { class: "name", {texts.general_documents} }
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
    // What became of refiling it, and of which document: said beside the
    // form, and kept while the document is read anew.
    let message = use_signal(|| None::<(i64, Said)>);
    let mut resource = document;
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
            let account = filing.account.as_deref().unwrap_or(texts.general_documents);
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
                    if let Some(import) = &document.import {
                        StatementRead { import: import.clone() }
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
                    // A statement the app recognized is filed as it reads it.
                    if !document.refilable {
                        p { class: "read-from-document", {texts.read_from_document} }
                    } else {
                        Refile {
                            document: document.clone(),
                            message,
                            refiled: move |_| resource.restart(),
                        }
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

/// What an importer read of a statement (US-23): its number, balances and
/// how many of its transactions are imported, flagged if they do not add up
/// (US-31), do not continue the statement before it (US-32) or, for the
/// account's first, KMyMoney's balance (US-33), or why none is; or which
/// statement replaces it or which it overlaps (US-27).
#[component]
fn StatementRead(import: StatementImport) -> Element {
    let (language, texts) = use_language();
    match import {
        StatementImport::Imported {
            number,
            opening,
            closing,
            transactions,
            importer,
            difference,
            discontinuity,
            against_kmymoney,
        } => rsx! {
            // It does not add up (US-31): imported anyway, flagged.
            if let Some(difference) = difference {
                p { class: "does-not-add-up", role: "alert",
                    "{texts.does_not_add_up}: "
                    {language.format_money(difference.amount, &difference.currency)}
                }
            }
            // It does not continue the one before (US-32): leading there.
            if let Some(Discontinuity { previous, difference }) = discontinuity {
                p { class: "does-not-continue", role: "alert",
                    Link { to: Route::DocumentScreen { id: previous.id },
                        {texts.does_not_continue(language, &previous)}
                    }
                    ", {texts.difference}: "
                    {language.format_money(difference.amount, &difference.currency)}
                }
            }
            // It does not continue the history from KMyMoney (US-33).
            if let Some(difference) = against_kmymoney {
                p { class: "not-kmymoneys-balance", role: "alert",
                    "{texts.not_kmymoneys_balance}: "
                    {language.format_money(difference.amount, &difference.currency)}
                }
            }
            dl { class: "statement-read",
                if let Some(number) = number {
                    dt { {texts.statement_number} }
                    dd { "{number}" }
                }
                dt { {texts.opening_balance} }
                dd { class: "amount", {language.format_money(opening.amount, &opening.currency)} }
                dt { {texts.closing_balance} }
                dd { class: "amount", {language.format_money(closing.amount, &closing.currency)} }
                dt { {texts.imported_transactions} }
                dd { "{transactions}" }
                dt { {texts.read_by} }
                dd { "{importer}" }
            }
        },
        StatementImport::NotImported { problem, importer } => rsx! {
            p { class: "not-imported", role: "alert",
                "{texts.not_imported}: {texts.import_problem(language, &problem)} ({importer})"
            }
        },
        // Set aside (US-27): leading to the other statement.
        StatementImport::Replaced(by) => rsx! {
            p { class: "replaced",
                Link { to: Route::DocumentScreen { id: by.id },
                    {texts.replaced_by_statement(language, &by)}
                }
            }
        },
        StatementImport::Overlaps(other) => rsx! {
            p { class: "not-imported", role: "alert",
                "{texts.not_imported}: "
                Link { to: Route::DocumentScreen { id: other.id },
                    {texts.overlaps_statement(language, &other)}
                }
            }
        },
    }
}

/// What became of refiling a document.
#[derive(Clone, Copy, PartialEq)]
pub enum Said {
    Done(&'static str),
    Failed(&'static str),
}

/// Refiling a filed document with the form used for filing, filled in with
/// its filing, or sending it back to the list to file.
#[component]
fn Refile(
    document: ArchivedDocument,
    message: Signal<Option<(i64, Said)>>,
    refiled: EventHandler,
) -> Element {
    let (_, texts) = use_language();
    let id = document.id;
    // The banks and accounts to file under, as filing offers them.
    let choices = use_resource(api::to_file);
    let mut message = message;
    let filed = move |result: Result<(), Option<FilingProblem>>| match result {
        Ok(()) => {
            message.set(Some((id, Said::Done(texts.refiled))));
            refiled.call(());
        }
        Err(_) => message.set(Some((id, Said::Failed(texts.filing_failed)))),
    };
    let send_back = move |_| async move {
        match api::send_back(id).await {
            Ok(()) => {
                navigator().push(Route::ToFileScreen {});
            }
            Err(_) => message.set(Some((id, Said::Failed(texts.filing_failed)))),
        }
    };
    rsx! {
        section { class: "refile",
            h2 { {texts.refile} }
            match &*choices.read() {
                None => rsx! {
                    p { {texts.loading} }
                },
                Some(Err(_)) => rsx! {
                    p { role: "alert", {texts.failed} }
                },
                Some(Ok(choices)) => rsx! {
                    HandForm {
                        id,
                        was: Some(document.filing.clone()),
                        banks: choices.banks.clone(),
                        accounts: choices.accounts.clone(),
                        filed,
                    }
                },
            }
            // Only this document's: the screen stays as another one opens.
            match message().filter(|(of, _)| *of == id) {
                Some((_, Said::Failed(text))) => rsx! {
                    p { role: "alert", {text} }
                },
                Some((_, Said::Done(text))) => rsx! {
                    p { role: "status", {text} }
                },
                None => rsx! {},
            }
            button { class: "send-back", r#type: "button", onclick: send_back, {texts.back_to_list} }
        }
    }
}
