//! The documents to file (US-19): what the app could not file by itself,
//! oldest upload first. Each opens as its PDF and is filed by hand: under a
//! bank, an account or none, as a statement with its period or a bank
//! document with its type and date. A statement whose number belongs to no
//! account goes under an account without a number, which takes it, or under
//! the accounts proposed for it, filled in from it and changed as the
//! owner likes (US-92); a bank document whose number no account has (US-21) is
//! filed by hand, filled in with what the app read of it. One uploaded by
//! mistake is deleted.

use dioxus::prelude::*;
use my_money_types::{
    AccountChoice, DocumentToFile, DocumentType, FileAs, FileMany, Filing, FilingProblem, Kind,
    KindOfMany, NewAccountDetails, Period, Proposed, ProposedAccounts, document_pdf_path,
    parse_amount,
};

use crate::{api, use_language};

/// The bank list's choice of a new bank, which no bank's name can be.
const NEW_BANK: &str = "\u{0}new";

/// The list, read anew whenever a document of it is filed or deleted. The
/// documents to file by hand can be ticked, one by one or all, and filed
/// together (US-90).
#[component]
pub fn ToFileScreen() -> Element {
    let (_, texts) = use_language();
    let mut list = use_resource(api::to_file);
    let mut ticked = use_signal(Vec::<i64>::new);
    let mut outcome = use_signal(|| None::<String>);
    let mut failed_many = use_signal(|| false);
    let changed = move |_| list.restart();
    // Read anew either way: a batch that failed partway has filed some.
    let filed_many = move |done: Result<Vec<String>, ()>| {
        ticked.set(Vec::new());
        failed_many.set(done.is_err());
        outcome.set(
            done.ok()
                .filter(|not_dated| !not_dated.is_empty())
                .map(|not_dated| (texts.not_dated)(&not_dated)),
        );
        list.restart();
    };
    rsx! {
        h1 { {texts.to_file_title} }
        p { {texts.to_file_explained} }
        if let Some(message) = outcome() {
            p { class: "filed-many", role: "status", {message} }
        }
        if failed_many() {
            p { class: "filed-many", role: "alert", {texts.filing_failed} }
        }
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
            Some(Ok(list)) => {
                let tickable: Vec<i64> = list
                    .documents
                    .iter()
                    .filter(|document| by_hand(document))
                    .map(|document| document.id)
                    .collect();
                let chosen: Vec<i64> = ticked()
                    .into_iter()
                    .filter(|id| tickable.contains(id))
                    .collect();
                let all = !tickable.is_empty() && chosen.len() == tickable.len();
                rsx! {
                    if !tickable.is_empty() {
                        label { class: "tick-all",
                            input {
                                r#type: "checkbox",
                                checked: all,
                                onchange: move |event| {
                                    ticked.set(if event.checked() { tickable.clone() } else { Vec::new() });
                                },
                            }
                            {texts.tick_all}
                        }
                    }
                    if !chosen.is_empty() {
                        ManyForm {
                            documents: chosen,
                            banks: list.banks.clone(),
                            accounts: list.accounts.clone(),
                            filed: filed_many,
                        }
                    }
                    ul { class: "documents-to-file",
                        for document in list.documents.iter() {
                            DocumentItem {
                                key: "{document.id}",
                                document: document.clone(),
                                banks: list.banks.clone(),
                                accounts: list.accounts.clone(),
                                ticked,
                                changed,
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Whether `document` is filed with the form for documents the app did not
/// recognize, not as a statement it read: one that can be ticked to file
/// with others.
fn by_hand(document: &DocumentToFile) -> bool {
    !matches!(&document.read, Some(read) if matches!(read.kind, Kind::Statement(_)))
}

/// Filing the documents ticked together (US-90): bank, account or none,
/// kind, and a bank document's type, given once for all; each is dated by
/// its file's name. Those whose names have no date are left in the list and
/// named; what came of it, failed or not, is the list's to show, read anew.
#[component]
fn ManyForm(
    documents: Vec<i64>,
    banks: Vec<String>,
    accounts: Vec<AccountChoice>,
    filed: EventHandler<Result<Vec<String>, ()>>,
) -> Element {
    let (_, texts) = use_language();
    let bank = use_signal(String::new);
    let new_bank = use_signal(String::new);
    let account = use_signal(String::new);
    let statement = use_signal(|| true);
    let document_type = use_signal(|| None::<DocumentType>);
    let count = documents.len();
    let submit = move |event: FormEvent| {
        let documents = documents.clone();
        async move {
            event.prevent_default();
            let how = FileMany {
                documents,
                bank: chosen_bank(bank(), new_bank()),
                account: Some(account()).filter(|a| !a.is_empty()),
                kind: if statement() {
                    KindOfMany::Statement
                } else {
                    KindOfMany::BankDocument {
                        document_type: document_type(),
                    }
                },
            };
            filed.call(
                api::file_many(&how)
                    .await
                    .map(|done| done.not_dated)
                    .map_err(|_| ()),
            );
        }
    };
    rsx! {
        form { class: "filing file-many", onsubmit: submit,
            h2 { {(texts.file_ticked)(count)} }
            p { {texts.dated_by_name} }
            WhereFields { bank, new_bank, account, banks, accounts }
            KindField { statement }
            if !statement() {
                DocumentTypeField { document_type }
            }
            button { r#type: "submit", {texts.file_it} }
        }
    }
}

/// The bank to file under: the one chosen, or the new one's name.
fn chosen_bank(bank: String, new_bank: String) -> String {
    if bank == NEW_BANK {
        new_bank.trim().to_string()
    } else {
        bank
    }
}

/// Where a document is filed by hand: its bank, one of the ledger's or a
/// new one, and an account of the bank or none.
#[component]
fn WhereFields(
    bank: Signal<String>,
    new_bank: Signal<String>,
    account: Signal<String>,
    banks: Vec<String>,
    accounts: Vec<AccountChoice>,
) -> Element {
    let (_, texts) = use_language();
    let bank_accounts: Vec<AccountChoice> = accounts
        .iter()
        .filter(|a| bank() != NEW_BANK && a.bank.as_deref() == Some(bank().as_str()))
        .cloned()
        .collect();
    rsx! {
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
    }
}

/// Whether a document filed by hand is a statement or a bank document.
#[component]
fn KindField(statement: Signal<bool>) -> Element {
    let (_, texts) = use_language();
    rsx! {
        label {
            {texts.kind}
            select {
                aria_label: texts.kind,
                onchange: move |event| statement.set(event.value() == "statement"),
                option { value: "statement", selected: statement(), {texts.statement} }
                option { value: "bank_document", selected: !statement(), {texts.bank_document} }
            }
        }
    }
}

/// What a bank document filed by hand is about, if the owner says (US-21).
#[component]
fn DocumentTypeField(document_type: Signal<Option<DocumentType>>) -> Element {
    let (_, texts) = use_language();
    rsx! {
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
    }
}

/// One document of the list, with the way to file it and to delete it.
#[component]
fn DocumentItem(
    document: DocumentToFile,
    banks: Vec<String>,
    accounts: Vec<AccountChoice>,
    ticked: Signal<Vec<i64>>,
    changed: EventHandler,
) -> Element {
    let (language, texts) = use_language();
    let id = document.id;
    let tickable = by_hand(&document);
    let mut failed = use_signal(|| None::<String>);
    let delete = move |_| async move {
        let sure = web_sys::window()
            .and_then(|window| window.confirm_with_message(texts.confirm_delete).ok())
            .unwrap_or(false);
        if !sure {
            return;
        }
        match api::delete_document(id).await {
            Ok(()) => changed.call(()),
            Err(_) => failed.set(Some(texts.failed.to_string())),
        }
    };
    let filed = move |result: Result<(), Option<FilingProblem>>| match result {
        Ok(()) => changed.call(()),
        Err(problem) => failed.set(Some(match problem {
            Some(FilingProblem::NameTaken) => texts.name_taken.to_string(),
            Some(FilingProblem::NoOpeningBalance) => texts.no_opening_balance.to_string(),
            Some(FilingProblem::NotItsNumber) => texts.not_its_number.to_string(),
            Some(FilingProblem::NumberTaken { account }) => (texts.number_taken)(&account),
            _ => texts.filing_failed.to_string(),
        })),
    };
    rsx! {
        li { class: "document-to-file",
            h2 { {document.file.clone()} }
            if tickable {
                label { class: "tick",
                    input {
                        r#type: "checkbox",
                        checked: ticked().contains(&id),
                        onchange: move |event| {
                            ticked.with_mut(|ticked| {
                                ticked.retain(|&other| other != id);
                                if event.checked() {
                                    ticked.push(id);
                                }
                            });
                        },
                    }
                    {texts.tick}
                }
            }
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
                    ReadForm {
                        id,
                        accounts,
                        proposed: document.proposed.clone(),
                        filed,
                    }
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
    let bank = use_signal(|| before.as_ref().map(|w| w.bank.clone()).unwrap_or_default());
    let new_bank = use_signal(String::new);
    let account = use_signal(|| {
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
    let statement = use_signal(|| was_statement);
    let mut start = use_signal(|| was_start.unwrap_or_default());
    let mut end = use_signal(|| was_end);
    let mut date = use_signal(|| was_date.unwrap_or_default());
    let document_type = use_signal(|| was_type);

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
            bank: chosen_bank(bank(), new_bank()),
            account: Some(account()).filter(|a| !a.is_empty()),
            kind,
        };
        filed.call(api::file_document(id, &how).await);
    };
    rsx! {
        form { class: "filing", onsubmit: submit,
            WhereFields { bank, new_bank, account, banks, accounts }
            KindField { statement }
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
                DocumentTypeField { document_type }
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

/// Filing a statement whose accounts the ledger does not have: under an
/// account without a number, which takes the statement's, or under the
/// accounts proposed for it (US-92), filled in and chosen, so one tap files
/// it; each field can be changed before.
#[component]
fn ReadForm(
    id: i64,
    accounts: Vec<AccountChoice>,
    proposed: Option<ProposedAccounts>,
    filed: EventHandler<Result<(), Option<FilingProblem>>>,
) -> Element {
    let (language, texts) = use_language();
    let proposed = proposed.unwrap_or(ProposedAccounts {
        account: Proposed::New(NewAccountDetails {
            name: String::new(),
            bank: String::new(),
            number: None,
            iban: None,
            currency: String::new(),
            opening: None,
        }),
        depot: None,
    });
    // A statement of an account the ledger has waits only for its depot;
    // one naming a depot the ledger lacks waits for it under any account.
    let account_is_new = matches!(proposed.account, Proposed::New(_));
    let depot_is_new = matches!(proposed.depot, Some(Proposed::New(_)));
    let unnumbered: Vec<AccountChoice> = if account_is_new && !depot_is_new {
        accounts.into_iter().filter(|a| !a.numbered).collect()
    } else {
        vec![]
    };
    let mut new = use_signal(|| true);
    let mut account = use_signal(String::new);
    let initial = proposed.clone();
    let new_account = use_signal(|| match &initial.account {
        Proposed::New(details) => Some(details.clone()),
        Proposed::Existing { .. } => None,
    });
    let mut opening = use_signal(|| match &initial.account {
        Proposed::New(NewAccountDetails {
            opening: Some(amount),
            ..
        }) => language.format_decimal(*amount, 2),
        _ => String::new(),
    });
    let new_depot = use_signal(|| match &initial.depot {
        Some(Proposed::New(details)) => Some(details.clone()),
        _ => None,
    });
    let mut not_an_amount = use_signal(|| false);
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
                let mut account = new_account();
                if let Some(account) = &mut account {
                    account.opening = match opening().trim() {
                        "" => None,
                        text => match parse_amount(text) {
                            Some(amount) => Some(amount),
                            None => {
                                not_an_amount.set(true);
                                return;
                            }
                        },
                    };
                }
                FileAs::NewAccount {
                    account,
                    depot: new_depot(),
                }
            } else {
                FileAs::UnderAccount { account: chosen }
            };
            not_an_amount.set(false);
            filed.call(api::file_document(id, &how).await);
        }
    };
    let field = move |mut details: Signal<Option<NewAccountDetails>>,
                      label: &'static str,
                      get: fn(&NewAccountDetails) -> String,
                      set: fn(&mut NewAccountDetails, String),
                      required: bool| {
        let value = details().as_ref().map(get).unwrap_or_default();
        rsx! {
            label {
                {label}
                input {
                    aria_label: label,
                    r#type: "text",
                    required,
                    value: "{value}",
                    oninput: move |event: FormEvent| {
                        if let Some(details) = details.write().as_mut() {
                            set(details, event.value());
                        }
                    },
                }
            }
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
                label { class: "choice",
                    input {
                        r#type: "radio",
                        name: "how-{id}",
                        checked: new_now,
                        onchange: move |_| new.set(true),
                    }
                    {texts.new_account}
                }
            }
            if new_now {
                fieldset { class: "proposed",
                    legend { {texts.proposed_account} }
                    match &proposed.account {
                        Proposed::Existing { name } => rsx! {
                            p { class: "existing", {(texts.existing_taken)(name)} }
                        },
                        Proposed::New(_) => rsx! {
                            {field(new_account, texts.new_account_name, |d| d.name.clone(), |d, v| d.name = v, true)}
                            {field(new_account, texts.bank, |d| d.bank.clone(), |d, v| d.bank = v, true)}
                            {field(new_account, texts.account_number, |d| d.number.clone().unwrap_or_default(), move |d, v| d.number = Some(v).filter(|v| !v.trim().is_empty()), false)}
                            {field(new_account, "IBAN", |d| d.iban.clone().map(|iban| my_money_types::iban_in_groups(&iban)).unwrap_or_default(), |d, v| d.iban = Some(v).filter(|v| !v.trim().is_empty()), false)}
                            {field(new_account, texts.currency, |d| d.currency.clone(), |d, v| d.currency = v, true)}
                            label {
                                {texts.opening_balance}
                                input {
                                    aria_label: texts.opening_balance,
                                    r#type: "text",
                                    inputmode: "decimal",
                                    value: "{opening}",
                                    oninput: move |event| opening.set(event.value()),
                                }
                            }
                        },
                    }
                }
                match &proposed.depot {
                    None => rsx! {},
                    Some(Proposed::Existing { name }) => rsx! {
                        fieldset { class: "proposed",
                            legend { {texts.proposed_depot} }
                            p { class: "existing", {(texts.existing_taken)(name)} }
                        }
                    },
                    Some(Proposed::New(_)) => rsx! {
                        fieldset { class: "proposed",
                            legend { {texts.proposed_depot} }
                            {field(new_depot, texts.new_depot_name, |d| d.name.clone(), |d, v| d.name = v, true)}
                            {field(new_depot, texts.depot_number, |d| d.number.clone().unwrap_or_default(), |d, v| d.number = Some(v), true)}
                            {field(new_depot, texts.currency, |d| d.currency.clone(), |d, v| d.currency = v, true)}
                        }
                    },
                }
            }
            if not_an_amount() {
                p { role: "alert", {texts.not_an_amount} }
            }
            button { r#type: "submit", {texts.file_it} }
        }
    }
}
