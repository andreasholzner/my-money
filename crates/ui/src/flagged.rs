//! Flagged statements (US-34): a statement that fails a check is imported
//! anyway and flagged with the difference and the likely reason, on its
//! page in the archive, in the list the things to do lead to, and on its
//! account's page. A failed check of continuity or against KMyMoney can be
//! accepted with a reason of the owner's own on the statement's page, and
//! that taken back; one that does not add up cannot.

use dioxus::prelude::*;
use my_money_types::{AgainstKmymoney, Check, Discontinuity, Incomplete, StatementImport};

use crate::{Route, api, use_language};

/// The list, read when the screen opens.
#[component]
pub fn FlaggedScreen() -> Element {
    let (language, texts) = use_language();
    let list = use_resource(api::flagged);
    rsx! {
        h1 { {texts.flagged_title} }
        p { {texts.flagged_explained} }
        match &*list.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(list)) => rsx! {
                if list.statements.is_empty() {
                    p { {texts.nothing_flagged} }
                } else {
                    ul { class: "flagged",
                        for flagged in list.statements.iter() {
                            li { key: "{flagged.statement.id}",
                                Link { to: Route::DocumentScreen { id: flagged.statement.id },
                                    "{flagged.bank} · {flagged.account} · {texts.period(language, &flagged.statement.period)}"
                                }
                                Flags { id: flagged.statement.id, import: flagged.import.clone() }
                            }
                        }
                    }
                }
                // What documents of a depot say that the ledger does not
                // hold (US-94), each leading to its document.
                if !list.depots.is_empty() {
                    h2 { {texts.depot_mismatches_title} }
                    p { {texts.depot_mismatches_explained} }
                    ul { class: "depot-mismatches",
                        for mismatch in list.depots.iter() {
                            li { role: "alert",
                                Link { to: Route::DocumentScreen { id: mismatch.document },
                                    {texts.depot_mismatch(language, mismatch)}
                                }
                            }
                        }
                    }
                }
            },
        }
    }
}

/// The flagged statements of the account `account`, each leading to its
/// page in the archive; nothing if none is.
#[component]
pub fn AccountFlags(account: i64) -> Element {
    let (language, texts) = use_language();
    let list = use_resource(api::flagged);
    let read = list.read();
    let Some(Ok(list)) = &*read else {
        return rsx! {};
    };
    let flagged: Vec<_> = list
        .statements
        .iter()
        .filter(|flagged| flagged.account_id == account)
        .collect();
    if flagged.is_empty() {
        return rsx! {};
    }
    rsx! {
        section { class: "account-flagged",
            h2 { {texts.flagged_on_account} }
            ul { class: "flagged",
                for flagged in flagged {
                    li { key: "{flagged.statement.id}",
                        Link { to: Route::DocumentScreen { id: flagged.statement.id },
                            {texts.period(language, &flagged.statement.period)}
                        }
                        Flags { id: flagged.statement.id, import: flagged.import.clone() }
                    }
                }
            }
        }
    }
}

/// How the statement `id` fails its checks (US-31–US-33), each with the
/// difference and the likely reason, or the owner's reason for accepting
/// it. Given `changed`, on the statement's page, a failed check of
/// continuity or against KMyMoney can be accepted, and that taken back;
/// `changed` is called once it is.
#[component]
pub fn Flags(id: i64, import: StatementImport, changed: Option<EventHandler>) -> Element {
    let accepting = changed.is_some();
    let (language, texts) = use_language();
    let StatementImport::Imported {
        incomplete,
        discontinuity,
        against_kmymoney,
        unreconciled,
        ..
    } = import
    else {
        return rsx! {};
    };
    rsx! {
        // It does not add up (US-31): only a fixed importer clears it.
        if let Some(Incomplete { difference, likely }) = incomplete {
            div { class: "flag does-not-add-up", role: "alert",
                p {
                    "{texts.does_not_add_up}: "
                    {language.format_money(difference.amount, &difference.currency)}
                }
                if let Some(likely) = likely {
                    p { class: "likely", {texts.misread(language, &likely)} }
                }
                if accepting {
                    p { class: "cannot-accept", {texts.cannot_accept} }
                }
            }
        }
        // It does not continue the one before (US-32): leading there.
        if let Some(Discontinuity { previous, difference, likely, accepted }) = discontinuity {
            div {
                class: if accepted.is_some() { "flag accepted" } else { "flag does-not-continue" },
                role: if accepted.is_none() { "alert" },
                p {
                    Link { to: Route::DocumentScreen { id: previous.id },
                        {texts.does_not_continue(language, &previous)}
                    }
                    ", {texts.difference}: "
                    {language.format_money(difference.amount, &difference.currency)}
                }
                if let Some(likely) = likely {
                    p { class: "likely", {texts.gap(language, &likely)} }
                }
                AcceptedReason { id, check: Check::Continuity, accepted: accepted.clone(), changed }
            }
        }
        // Its month of the depot does not add up (US-82): only the
        // documents that give the units clear it.
        if !unreconciled.is_empty() {
            div { class: "flag unreconciled", role: "alert",
                for security in unreconciled.iter() {
                    p { {texts.unreconciled(language, security)} }
                }
            }
        }
        // It does not continue the history from KMyMoney (US-33).
        if let Some(AgainstKmymoney { difference, in_kmymoney, accepted }) = against_kmymoney {
            div {
                class: if accepted.is_some() { "flag accepted" } else { "flag not-kmymoneys-balance" },
                role: if accepted.is_none() { "alert" },
                p {
                    "{texts.not_kmymoneys_balance}: "
                    {language.format_money(difference.amount, &difference.currency)}
                }
                if let Some(suspect) = in_kmymoney {
                    p { class: "likely", {texts.in_kmymoney(language, &suspect)} }
                }
                AcceptedReason { id, check: Check::Kmymoney, accepted: accepted.clone(), changed }
            }
        }
    }
}

/// The owner's reason for accepting a failed `check` of the statement
/// `id`, if they did, and given `changed`, the form to accept it or the
/// button to take that back.
#[component]
fn AcceptedReason(
    id: i64,
    check: Check,
    accepted: Option<String>,
    changed: Option<EventHandler>,
) -> Element {
    let (_, texts) = use_language();
    let accepting = changed.is_some();
    let mut reason = use_signal(String::new);
    let mut failed = use_signal(|| false);
    let accept = move |event: FormEvent| async move {
        event.prevent_default();
        let given = reason.peek().trim().to_string();
        match api::accept(id, check, &given).await {
            Ok(()) => {
                failed.set(false);
                reason.set(String::new());
                if let Some(changed) = changed {
                    changed.call(());
                }
            }
            Err(_) => failed.set(true),
        }
    };
    let take_back = move |_| async move {
        match api::take_back(id, check).await {
            Ok(()) => {
                failed.set(false);
                if let Some(changed) = changed {
                    changed.call(());
                }
            }
            Err(_) => failed.set(true),
        }
    };
    rsx! {
        if let Some(accepted) = accepted {
            p { class: "accepted-reason", "{texts.accepted}: {accepted}" }
            if accepting {
                button { class: "take-back", r#type: "button", onclick: take_back, {texts.take_back} }
            }
        } else if accepting {
            form { class: "accept", onsubmit: accept,
                label {
                    {texts.accept_reason}
                    input {
                        r#type: "text",
                        placeholder: texts.accept_example,
                        value: "{reason}",
                        oninput: move |event| reason.set(event.value()),
                    }
                }
                button { r#type: "submit", disabled: reason().trim().is_empty(), {texts.accept} }
            }
        }
        if failed() {
            p { role: "alert", {texts.failed} }
        }
    }
}
