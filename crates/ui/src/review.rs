//! The transactions to review (US-40): every transaction from 2025 on
//! without a category or with a proposed one, by payee, the payee with the
//! most first. A group's proposal is confirmed for all of it with one tap;
//! each transaction leads to its row on its account, where it is opened.

use dioxus::prelude::*;
use my_money_types::{AccountName, ReviewGroup, ReviewRow};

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
                            accounts: review.accounts.clone(),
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
fn Group(group: ReviewGroup, accounts: Vec<AccountName>, confirmed: EventHandler) -> Element {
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
                        accounts: accounts.clone(),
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
/// (US-41), or it is set to a transfer to another of the owner's
/// `accounts` instead (US-47): `set` is called once it is.
#[component]
fn Row(
    row: ReviewRow,
    accounts: Vec<AccountName>,
    proposed: Option<String>,
    set: EventHandler,
) -> Element {
    let (language, texts) = use_language();
    let mut picking = use_signal(|| false);
    let mut choosing_account = use_signal(|| false);
    let mut failed = use_signal(|| false);
    let others: Vec<AccountName> = accounts
        .into_iter()
        .filter(|account| account.id != row.account_id)
        .collect();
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
                onclick: move |_| {
                    picking.toggle();
                    choosing_account.set(false);
                },
                {texts.choose_category}
            }
            button {
                r#type: "button",
                class: "transfer-to",
                "aria-expanded": if choosing_account() { "true" } else { "false" },
                onclick: move |_| {
                    choosing_account.toggle();
                    picking.set(false);
                },
                {texts.transfer_to}
            }
            if choosing_account() {
                select {
                    class: "transfer-account",
                    "aria-label": texts.transfer_to,
                    onchange: move |event| async move {
                        let Ok(account) = event.value().parse::<i64>() else {
                            return;
                        };
                        match api::set_transfer_to(id, account).await {
                            Ok(()) => {
                                choosing_account.set(false);
                                set.call(());
                            }
                            Err(_) => failed.set(true),
                        }
                    },
                    option { value: "", selected: true, disabled: true, {texts.transfer_to} }
                    for account in others.iter() {
                        option { key: "{account.id}", value: "{account.id}", {account.name.clone()} }
                    }
                }
                if failed() {
                    p { role: "alert", {texts.not_saved} }
                }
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
