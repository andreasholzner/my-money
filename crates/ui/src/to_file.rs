//! The documents to file (US-19): what the app could not file by itself,
//! oldest upload first. Each opens as its PDF and is filed by hand: under a
//! bank, an account or none, as a statement with its period or a bank
//! document with its type and date. A statement whose number belongs to no
//! account goes under an account without a number, which takes it, or under
//! a new account; a bank document whose number no account has (US-21) is
//! filed by hand, filled in with what the app read of it. One uploaded by
//! mistake is deleted.

use dioxus::prelude::*;
use my_money_types::{
    AccountChoice, DocumentToFile, DocumentType, FileAs, Filing, FilingProblem, Kind, Period,
    document_pdf_path,
};

use crate::{api, use_language};

/// The bank list's choice of a new bank, which no bank's name can be.
const NEW_BANK: &str = "\u{0}new";

/// The list, read anew whenever a document of it is filed or deleted.
#[component]
pub fn ToFileScreen() -> Element {
    let (_, texts) = use_language();
    let mut list = use_resource(api::to_file);
    let changed = move |_| list.restart();
    rsx! {
        h1 { {texts.to_file_title} }
        p { {texts.to_file_explained} }
        match &*list.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(list)) if list.documents.is_empty() => rsx! {
                p { {texts.nothing_to_file} }
            },
            Some(Ok(list)) => rsx! {
                ul { class: "documents-to-file",
                    for document in list.documents.iter() {
                        DocumentItem {
                            key: "{document.id}",
                            document: document.clone(),
                            banks: list.banks.clone(),
                            accounts: list.accounts.clone(),
                            changed,
                        }
                    }
                }
            },
        }
    }
}

/// One document of the list, with the way to file it and to delete it.
#[component]
fn DocumentItem(
    document: DocumentToFile,
    banks: Vec<String>,
    accounts: Vec<AccountChoice>,
    changed: EventHandler,
) -> Element {
    let (language, texts) = use_language();
    let id = document.id;
    let mut failed = use_signal(|| None::<&'static str>);
    let delete = move |_| async move {
        let sure = web_sys::window()
            .and_then(|window| window.confirm_with_message(texts.confirm_delete).ok())
            .unwrap_or(false);
        if !sure {
            return;
        }
        match api::delete_document(id).await {
            Ok(()) => changed.call(()),
            Err(_) => failed.set(Some(texts.failed)),
        }
    };
    let filed = move |result: Result<(), Option<FilingProblem>>| match result {
        Ok(()) => changed.call(()),
        Err(problem) => failed.set(Some(match problem {
            Some(FilingProblem::NameTaken) => texts.name_taken,
            Some(FilingProblem::NoOpeningBalance) => texts.no_opening_balance,
            _ => texts.filing_failed,
        })),
    };
    rsx! {
        li { class: "document-to-file",
            h2 { {document.file.clone()} }
            p { class: "uploaded", "{texts.uploaded} {language.format_moment(&document.uploaded_at)}" }
            p { class: "read", {texts.read(language, &document.read)} }
            if let Some(was) = &document.was {
                p { class: "was", "{texts.was_filed} {texts.filing(language, was)}" }
            }
            p {
                a {
                    href: document_pdf_path(id),
                    target: "_blank",
                    rel: "noopener",
                    {texts.open_pdf}
                }
            }
            match &document.read {
                Some(read) if matches!(read.kind, Kind::Statement(_)) => rsx! {
                    ReadForm { id, accounts, filed }
                },
                read => rsx! {
                    HandForm {
                        id,
                        // A bank document the app read: filled in with that.
                        was: document.was.clone().or_else(|| read.as_ref().map(|read| Filing {
                            bank: read.bank.clone(),
                            account: None,
                            kind: read.kind.clone(),
                        })),
                        banks,
                        accounts,
                        filed,
                    }
                },
            }
            if let Some(message) = failed() {
                p { role: "alert", {message} }
            }
            button { class: "delete", r#type: "button", onclick: delete, {texts.delete} }
        }
    }
}

/// Filing a document the app did not recognize: bank, account or none,
/// kind and its date or period, and a bank document's type; filled in with
/// how it was filed before, or with what the app read of it, if anything.
/// Refiling a filed document (US-22) is the same form, filled in with its
/// filing.
#[component]
pub fn HandForm(
    id: i64,
    was: Option<my_money_types::Filing>,
    banks: Vec<String>,
    accounts: Vec<AccountChoice>,
    filed: EventHandler<Result<(), Option<FilingProblem>>>,
) -> Element {
    let (_, texts) = use_language();
    let before = was.clone();
    let mut bank = use_signal(|| before.as_ref().map(|w| w.bank.clone()).unwrap_or_default());
    let mut new_bank = use_signal(String::new);
    let mut account = use_signal(|| {
        before
            .as_ref()
            .and_then(|w| w.account.clone())
            .filter(|name| accounts.iter().any(|a| &a.name == name))
            .unwrap_or_default()
    });
    let (was_statement, was_start, was_end, was_date, was_type) =
        match before.as_ref().map(|w| &w.kind) {
            Some(Kind::Statement(period)) => {
                (true, period.start.clone(), period.end.clone(), None, None)
            }
            Some(Kind::BankDocument {
                date,
                document_type,
            }) => (
                false,
                None,
                String::new(),
                Some(date.clone()),
                *document_type,
            ),
            None => (true, None, String::new(), None, None),
        };
    let mut statement = use_signal(|| was_statement);
    let mut start = use_signal(|| was_start.unwrap_or_default());
    let mut end = use_signal(|| was_end);
    let mut date = use_signal(|| was_date.unwrap_or_default());
    let mut document_type = use_signal(|| was_type);

    let chosen_bank = move || {
        if bank() == NEW_BANK {
            new_bank().trim().to_string()
        } else {
            bank()
        }
    };
    let bank_accounts: Vec<AccountChoice> = accounts
        .iter()
        .filter(|a| bank() != NEW_BANK && a.bank.as_deref() == Some(bank().as_str()))
        .cloned()
        .collect();
    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        let kind = if statement() {
            Kind::Statement(Period {
                start: Some(start()).filter(|s| !s.is_empty()),
                end: end(),
            })
        } else {
            Kind::BankDocument {
                date: date(),
                document_type: document_type(),
            }
        };
        let how = FileAs::ByHand {
            bank: chosen_bank(),
            account: Some(account()).filter(|a| !a.is_empty()),
            kind,
        };
        filed.call(api::file_document(id, &how).await);
    };
    rsx! {
        form { class: "filing", onsubmit: submit,
            label {
                {texts.bank}
                select {
                    aria_label: texts.bank,
                    required: true,
                    onchange: move |event| {
                        bank.set(event.value());
                        account.set(String::new());
                    },
                    option { value: "", selected: bank().is_empty(), "—" }
                    for name in banks.iter() {
                        option { value: "{name}", selected: bank() == *name, {name.clone()} }
                    }
                    option { value: NEW_BANK, selected: bank() == NEW_BANK, {texts.new_bank} }
                }
            }
            if bank() == NEW_BANK {
                label {
                    {texts.new_bank_name}
                    input {
                        aria_label: texts.new_bank_name,
                        r#type: "text",
                        required: true,
                        value: "{new_bank}",
                        oninput: move |event| new_bank.set(event.value()),
                    }
                }
            }
            label {
                {texts.account}
                select {
                    aria_label: texts.account,
                    onchange: move |event| account.set(event.value()),
                    option { value: "", selected: account().is_empty(), {texts.no_account_choice} }
                    for choice in bank_accounts.iter() {
                        option {
                            value: "{choice.name}",
                            selected: account() == choice.name,
                            {choice.name.clone()}
                        }
                    }
                }
            }
            label {
                {texts.kind}
                select {
                    aria_label: texts.kind,
                    onchange: move |event| statement.set(event.value() == "statement"),
                    option { value: "statement", selected: statement(), {texts.statement} }
                    option { value: "bank_document", selected: !statement(), {texts.bank_document} }
                }
            }
            if statement() {
                label {
                    {texts.period_from}
                    input {
                        aria_label: texts.period_from,
                        r#type: "date",
                        value: "{start}",
                        oninput: move |event| start.set(event.value()),
                    }
                }
                label {
                    {texts.period_to}
                    input {
                        aria_label: texts.period_to,
                        r#type: "date",
                        required: true,
                        value: "{end}",
                        oninput: move |event| end.set(event.value()),
                    }
                }
            } else {
                label {
                    {texts.document_type}
                    select {
                        aria_label: texts.document_type,
                        onchange: move |event| {
                            document_type.set(DocumentType::from_code(&event.value()));
                        },
                        option { value: "", selected: document_type().is_none(), "—" }
                        for choice in DocumentType::ALL {
                            option {
                                value: choice.code(),
                                selected: document_type() == Some(choice),
                                {texts.document_type_name(choice)}
                            }
                        }
                    }
                }
                label {
                    {texts.date}
                    input {
                        aria_label: texts.date,
                        r#type: "date",
                        required: true,
                        value: "{date}",
                        oninput: move |event| date.set(event.value()),
                    }
                }
            }
            button { r#type: "submit", {texts.file_it} }
        }
    }
}

/// Filing a statement whose number belongs to no account: under an account
/// without a number, which takes the statement's, or under a new account.
#[component]
fn ReadForm(
    id: i64,
    accounts: Vec<AccountChoice>,
    filed: EventHandler<Result<(), Option<FilingProblem>>>,
) -> Element {
    let (_, texts) = use_language();
    let unnumbered: Vec<AccountChoice> = accounts.into_iter().filter(|a| !a.numbered).collect();
    let mut new = use_signal(|| unnumbered.is_empty());
    let mut account = use_signal(String::new);
    let mut name = use_signal(String::new);
    // As the accounts are now: another document filed meanwhile may have
    // given the last account without a number one, or the chosen one.
    let new_now = new() || unnumbered.is_empty();
    let account_now = Some(account())
        .filter(|chosen| unnumbered.iter().any(|a| &a.name == chosen))
        .unwrap_or_default();
    let chosen = account_now.clone();
    let submit = move |event: FormEvent| {
        let chosen = chosen.clone();
        async move {
            event.prevent_default();
            let how = if new_now {
                FileAs::NewAccount { name: name() }
            } else {
                FileAs::UnderAccount { account: chosen }
            };
            filed.call(api::file_document(id, &how).await);
        }
    };
    rsx! {
        form { class: "filing", onsubmit: submit,
            if !unnumbered.is_empty() {
                label { class: "choice",
                    input {
                        r#type: "radio",
                        name: "how-{id}",
                        checked: !new_now,
                        onchange: move |_| new.set(false),
                    }
                    {texts.existing_account}
                }
                if !new_now {
                    label {
                        {texts.account}
                        select {
                            aria_label: texts.account,
                            required: true,
                            onchange: move |event| account.set(event.value()),
                            option { value: "", selected: account_now.is_empty(), "—" }
                            for choice in unnumbered.iter() {
                                option {
                                    value: "{choice.name}",
                                    selected: account_now == choice.name,
                                    {choice.name.clone()}
                                    if let Some(bank) = &choice.bank {
                                        " ({bank})"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            label { class: "choice",
                input {
                    r#type: "radio",
                    name: "how-{id}",
                    checked: new_now,
                    onchange: move |_| new.set(true),
                }
                {texts.new_account}
            }
            if new_now {
                label {
                    {texts.new_account_name}
                    input {
                        aria_label: texts.new_account_name,
                        r#type: "text",
                        required: true,
                        value: "{name}",
                        oninput: move |event| name.set(event.value()),
                    }
                }
            }
            button { r#type: "submit", {texts.file_it} }
        }
    }
}
