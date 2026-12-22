//! The proposed transfers (US-47): each leg the app could not match by
//! itself, with its candidates on the owner's other accounts. One is
//! confirmed, or the leg is no transfer and goes to the review list. And
//! the open transfers (US-48): each leg whose other leg is not imported
//! yet, with the account it is to be found on.

use dioxus::prelude::*;
use my_money_types::{OpenTransfer, ProposedTransfer, TransferLeg};

use crate::{Route, api, use_language};

/// The list, read when the screen opens and after each decision.
#[component]
pub fn TransfersScreen() -> Element {
    let (_, texts) = use_language();
    let mut list = use_resource(api::proposed_transfers);
    rsx! {
        h1 { {texts.transfers_title} }
        p { {texts.transfers_explained} }
        match &*list.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(proposed)) if proposed.transfers.is_empty() => rsx! {
                p { {texts.nothing_proposed} }
            },
            Some(Ok(proposed)) => rsx! {
                ul { class: "proposed-transfers",
                    for transfer in proposed.transfers.iter() {
                        Proposed {
                            key: "{transfer.leg.id}",
                            transfer: transfer.clone(),
                            decided: move |_| list.restart(),
                        }
                    }
                }
            },
        }
    }
}

/// A leg and its candidates; `decided` is called once one is confirmed or
/// the leg rejected.
#[component]
fn Proposed(transfer: ProposedTransfer, decided: EventHandler) -> Element {
    let (_, texts) = use_language();
    let mut failed = use_signal(|| false);
    let leg = transfer.leg.id;
    rsx! {
        li {
            div { class: "leg",
                LegLine { leg: transfer.leg.clone() }
                button {
                    r#type: "button",
                    class: "not-a-transfer",
                    onclick: move |_| async move {
                        match api::not_a_transfer(leg).await {
                            Ok(()) => decided.call(()),
                            Err(_) => failed.set(true),
                        }
                    },
                    {texts.not_a_transfer}
                }
            }
            h3 { {texts.candidates} }
            ol { class: "candidates",
                for candidate in transfer.candidates.iter() {
                    li { key: "{candidate.id}",
                        LegLine { leg: candidate.clone() }
                        button {
                            r#type: "button",
                            class: "confirm-transfer",
                            onclick: {
                                let other = candidate.id;
                                move |_| async move {
                                    match api::join_transfer(leg, other).await {
                                        Ok(()) => decided.call(()),
                                        Err(_) => failed.set(true),
                                    }
                                }
                            },
                            {texts.confirm_transfer}
                        }
                    }
                }
            }
            if failed() {
                p { role: "alert", {texts.not_saved} }
            }
        }
    }
}

/// The open transfers, the oldest first, read when the screen opens.
#[component]
pub fn OpenTransfersScreen() -> Element {
    let (_, texts) = use_language();
    let list = use_resource(api::open_transfers);
    rsx! {
        h1 { {texts.open_transfers_title} }
        p { {texts.open_transfers_explained} }
        match &*list.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(open)) if open.transfers.is_empty() => rsx! {
                p { {texts.nothing_open} }
            },
            Some(Ok(open)) => rsx! {
                ul { class: "open-transfers",
                    for transfer in open.transfers.iter() {
                        Open { key: "{transfer.leg.id}", transfer: transfer.clone() }
                    }
                }
            },
        }
    }
}

/// An open transfer: its leg, and the account its other leg is to be
/// found on.
#[component]
fn Open(transfer: OpenTransfer) -> Element {
    let (_, texts) = use_language();
    rsx! {
        li { class: if transfer.old { "old" },
            LegLine { leg: transfer.leg.clone() }
            p { class: "other-leg",
                "⇄ {texts.other_leg_on} {transfer.to.name}"
                if transfer.old {
                    span { class: "origin", " · {texts.older_than_two_weeks}" }
                }
            }
        }
    }
}

/// One leg: its date, account, statement text and amount, leading to its
/// row on its account.
#[component]
pub fn LegLine(leg: TransferLeg) -> Element {
    let (language, _) = use_language();
    let text = leg
        .statement_text
        .as_deref()
        .map(|text| text.lines().collect::<Vec<_>>().join(" "));
    rsx! {
        Link { class: "leg-line", to: Route::AccountScreen { id: leg.account_id, at: leg.id.to_string() },
            span { class: "date", {language.format_date(&leg.date)} }
            span { class: "account", {leg.account_name.clone()} }
            if let Some(text) = text {
                span { class: "text", {text} }
            }
            span { class: "amount", {language.format_money(leg.amount, &leg.currency)} }
        }
    }
}
