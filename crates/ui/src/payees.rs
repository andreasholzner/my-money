//! The payees (US-37): each with its number of transactions, to rename, or
//! to merge into another, which remains with the transactions and the
//! statement texts that led to both; or to mark as generic (US-83). Found by
//! typing part of the name.

use dioxus::prelude::*;
use my_money_types::{PayeeSummary, payee_key as key};

use crate::api::{self, NotRenamed};
use crate::use_language;

/// What is being done to one payee.
#[derive(Clone, Copy, PartialEq)]
enum Doing {
    Renaming(i64),
    Merging(i64),
}

/// The list, read when the screen opens and after each change.
#[component]
pub fn PayeesScreen() -> Element {
    let (_, texts) = use_language();
    let mut list = use_resource(api::payee_list);
    let mut filter = use_signal(String::new);
    let mut doing = use_signal(|| None::<Doing>);
    let done = move |changed: bool| {
        doing.set(None);
        if changed {
            list.restart();
        }
    };
    rsx! {
        h1 { {texts.payees} }
        p { {texts.payees_explained} }
        label { class: "payee-filter",
            {texts.filter_payees}
            input {
                r#type: "search",
                value: "{filter}",
                oninput: move |event| filter.set(event.value()),
            }
        }
        match &*list.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(list)) if list.payees.is_empty() => rsx! {
                p { {texts.no_payees} }
            },
            Some(Ok(list)) => {
                let wanted = filter().to_lowercase();
                let others: Vec<String> = list
                    .payees
                    .iter()
                    .filter(|payee| payee.mergeable())
                    .map(|payee| payee.name.clone())
                    .collect();
                rsx! {
                    datalist { id: "payee-names",
                        for name in others.iter() {
                            option { value: "{name}" }
                        }
                    }
                    ul { class: "payees",
                        for payee in list.payees.iter().filter(|payee| payee.name.to_lowercase().contains(&wanted)) {
                            li { key: "{payee.id}",
                                div { class: "summary",
                                    span { class: "name", {payee.name.clone()} }
                                    if payee.generic {
                                        span { class: "generic", title: texts.generic_explained, {texts.generic} }
                                    }
                                    span { class: "count", {(texts.payee_transactions)(payee.transactions)} }
                                }
                                match doing() {
                                    Some(Doing::Renaming(id)) if id == payee.id => rsx! {
                                        RenameForm { payee: payee.clone(), done }
                                    },
                                    Some(Doing::Merging(id)) if id == payee.id => rsx! {
                                        MergeForm { payee: payee.clone(), payees: list.payees.clone(), done }
                                    },
                                    _ => rsx! {
                                        div { class: "actions",
                                            button {
                                                r#type: "button",
                                                onclick: {
                                                    let id = payee.id;
                                                    move |_| doing.set(Some(Doing::Renaming(id)))
                                                },
                                                {texts.rename}
                                            }
                                            // Its transactions are another party's each (US-36),
                                            // and the names a generic one had lead nothing to it (US-83).
                                            if payee.mergeable() {
                                                button {
                                                    r#type: "button",
                                                    onclick: {
                                                        let id = payee.id;
                                                        move |_| doing.set(Some(Doing::Merging(id)))
                                                    },
                                                    {texts.merge}
                                                }
                                            }
                                            if !payee.intermediary {
                                                GenericButton { payee: payee.clone(), done }
                                            }
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Marks `payee` as generic, or takes the mark back (US-83); `done` tells
/// whether it was changed.
#[component]
fn GenericButton(payee: PayeeSummary, done: EventHandler<bool>) -> Element {
    let (_, texts) = use_language();
    let mut failed = use_signal(|| false);
    let generic = payee.generic;
    let id = payee.id;
    let toggle = move |_| async move {
        match api::mark_generic(id, !generic).await {
            Ok(()) => done.call(true),
            Err(_) => failed.set(true),
        }
    };
    rsx! {
        button { r#type: "button", title: texts.generic_explained, onclick: toggle,
            if generic { {texts.unmark_generic} } else { {texts.mark_generic} }
        }
        if failed() {
            p { role: "alert", {texts.not_saved} }
        }
    }
}

/// Renaming `payee`; `done` tells whether it was.
#[component]
fn RenameForm(payee: PayeeSummary, done: EventHandler<bool>) -> Element {
    let (_, texts) = use_language();
    let mut name = use_signal(|| payee.name.clone());
    let mut problem = use_signal(|| None::<NotRenamed>);
    let id = payee.id;
    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        match api::rename_payee(id, &name()).await {
            Ok(_) => done.call(true),
            Err(not) => problem.set(Some(not)),
        }
    };
    rsx! {
        form { class: "filing payee-form", onsubmit: submit,
            label {
                {texts.rename}
                input {
                    r#type: "text",
                    required: true,
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
            match problem() {
                Some(NotRenamed::Taken) => rsx! { p { role: "alert", {texts.payee_name_taken} } },
                Some(NotRenamed::Failed) => rsx! { p { role: "alert", {texts.not_saved} } },
                None => rsx! {},
            }
            div { class: "buttons",
                button { r#type: "submit", {texts.save} }
                button { r#type: "button", onclick: move |_| done.call(false), {texts.cancel} }
            }
        }
    }
}

/// Merging `payee` into another of `payees`, chosen by its name, offered
/// as it is typed; `done` tells whether it was merged.
#[component]
fn MergeForm(payee: PayeeSummary, payees: Vec<PayeeSummary>, done: EventHandler<bool>) -> Element {
    let (_, texts) = use_language();
    let mut name = use_signal(String::new);
    let mut problem = use_signal(|| None::<&'static str>);
    let id = payee.id;
    let submit = move |event: FormEvent| {
        let payees = payees.clone();
        async move {
            event.prevent_default();
            let typed = key(&name());
            let Some(into) = payees
                .iter()
                .find(|other| other.id != id && other.mergeable() && key(&other.name) == typed)
            else {
                problem.set(Some(texts.no_such_payee));
                return;
            };
            match api::merge_payee(id, into.id).await {
                Ok(()) => done.call(true),
                Err(_) => problem.set(Some(texts.not_saved)),
            }
        }
    };
    rsx! {
        form { class: "filing payee-form", onsubmit: submit,
            label {
                {texts.merge_into}
                input {
                    r#type: "text",
                    list: "payee-names",
                    required: true,
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
            if let Some(problem) = problem() {
                p { role: "alert", {problem} }
            }
            div { class: "buttons",
                button { r#type: "submit", {texts.merge} }
                button { r#type: "button", onclick: move |_| done.call(false), {texts.cancel} }
            }
        }
    }
}
