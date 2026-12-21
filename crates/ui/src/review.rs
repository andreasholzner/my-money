//! The transactions to review (US-40): every transaction from 2025 on
//! without a category or with a proposed one, by payee, the payee with the
//! most first. A group's proposal is confirmed for all of it with one tap;
//! each transaction leads to its row on its account, where it is opened.

use dioxus::prelude::*;
use my_money_types::{ReviewGroup, ReviewRow};

use crate::category::CategoryPicker;
use crate::{Route, api, use_language};

/// The list, read when the screen opens and after each confirmation.
#[component]
pub fn ReviewScreen() -> Element {
    let (_, texts) = use_language();
    let mut list = use_resource(api::review);
    rsx! {
        h1 { {texts.review_title} }
        p { {texts.review_explained} }
        match &*list.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(review)) if review.groups.is_empty() => rsx! {
                p { {texts.nothing_to_review} }
            },
            Some(Ok(review)) => rsx! {
                ul { class: "review",
                    for group in review.groups.iter() {
                        Group {
                            key: "{group.rows[0].id}",
                            group: group.clone(),
                            confirmed: move |_| list.restart(),
                        }
                    }
                }
            },
        }
    }
}

/// One payee's transactions, with its proposals to confirm; `confirmed`
/// is called once one is.
#[component]
fn Group(group: ReviewGroup, confirmed: EventHandler) -> Element {
    let (_, texts) = use_language();
    let mut failed = use_signal(|| false);
    let payee = group
        .payee
        .clone()
        .unwrap_or_else(|| texts.no_payee.to_string());
    rsx! {
        li {
            div { class: "summary",
                span { class: "name", {payee} }
                if group.payee_intermediary {
                    span { class: "intermediary", title: texts.intermediary_explained, {texts.intermediary} }
                }
                span { class: "count", {(texts.payee_transactions)(group.rows.len() as u64)} }
                if group.split_last_time {
                    span { class: "split-last-time", {texts.split_last_time} }
                }
            }
            if !group.proposals.is_empty() {
                div { class: "proposals",
                    for proposal in group.proposals.iter() {
                        button {
                            key: "{proposal.category_id}",
                            r#type: "button",
                            onclick: {
                                let (category_id, rows) = (proposal.category_id, proposal.rows.clone());
                                move |_| {
                                    let rows = rows.clone();
                                    async move {
                                        match api::confirm_proposal(category_id, rows).await {
                                            Ok(()) => confirmed.call(()),
                                            Err(_) => failed.set(true),
                                        }
                                    }
                                }
                            },
                            {(texts.confirm)(&proposal.category, proposal.rows.len())}
                        }
                    }
                    if failed() {
                        p { role: "alert", {texts.not_saved} }
                    }
                }
            }
            ol { class: "rows",
                for row in group.rows.iter() {
                    Row {
                        key: "{row.id}",
                        row: row.clone(),
                        proposed: row.proposed.and_then(|id| {
                            group.proposals.iter().find(|proposal| proposal.category_id == id).map(|proposal| proposal.category.clone())
                        }),
                        set: move |_| confirmed.call(()),
                    }
                }
            }
        }
    }
}

/// A transaction to review, leading to its row on its account; with the
/// category `proposed` for it, if one is. Its category is set here too
/// (US-41): `set` is called once it is.
#[component]
fn Row(row: ReviewRow, proposed: Option<String>, set: EventHandler) -> Element {
    let (language, texts) = use_language();
    let mut picking = use_signal(|| false);
    let id = row.id;
    let text = row
        .statement_text
        .as_deref()
        .map(|text| text.lines().collect::<Vec<_>>().join(" "));
    rsx! {
        li {
            Link { to: Route::AccountScreen { id: row.account_id, at: row.id.to_string() },
                span { class: "date", {language.format_date(&row.date)} }
                span { class: "account", {row.account_name.clone()} }
                if let Some(text) = text {
                    span { class: "text", {text} }
                }
                if let Some(category) = proposed {
                    span { class: "proposed", "{texts.proposed}: {category}" }
                }
                span { class: "amount", {language.format_money(row.amount, &row.currency)} }
            }
            button {
                r#type: "button",
                class: "choose-category",
                "aria-expanded": if picking() { "true" } else { "false" },
                onclick: move |_| picking.toggle(),
                {texts.choose_category}
            }
            if picking() {
                CategoryPicker {
                    row_id: id,
                    done: move |chosen: Option<(i64, String)>| {
                        picking.set(false);
                        if chosen.is_some() {
                            set.call(());
                        }
                    },
                }
            }
        }
    }
}
