//! Splitting a transaction into parts (US-42), each with a category, an
//! amount and a note of its own. The last part's amount is not typed: it
//! holds what is left, so the parts add up to the transaction's amount.

use dioxus::prelude::*;
use my_money_types::{CategoryOption, Language, PartChoice, SplitLine};

use crate::{api, use_language};

/// What became of a split.
#[derive(Clone, Debug, PartialEq)]
pub enum Split {
    /// Split into these parts.
    Parts(Vec<SplitLine>),
    /// The split undone: the one category it has then, its id and name.
    Undone(i64, String),
}

/// One part as it is being typed.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    /// Tells the parts apart while they are added and removed.
    key: u32,
    category: Option<i64>,
    amount: String,
    note: String,
}

/// The split of the transaction of the row `row_id`, of `amount` in
/// `currency`, starting from its `splits`: its parts if it is split, else
/// its category, if it has one, as the first part. `done` gives what became
/// of it, `None` if cancelled.
#[component]
pub fn SplitForm(
    row_id: i64,
    amount: i64,
    currency: String,
    splits: Vec<SplitLine>,
    done: EventHandler<Option<Split>>,
) -> Element {
    let (language, texts) = use_language();
    let choices = use_resource(move || api::category_choices(row_id));
    let is_split = splits.len() > 1;
    // What undoing it gives the whole transaction, as the server does.
    let first = splits.first().map(|part| part.category_id);
    let mut drafts = use_signal(|| {
        let mut drafts: Vec<Draft> = splits
            .iter()
            .zip(0..)
            .map(|(part, key)| Draft {
                key,
                category: Some(part.category_id),
                amount: as_typed(part.amount, amount, language),
                note: part.note.clone().unwrap_or_default(),
            })
            .collect();
        // Not split: its category, if any, and a part for the rest.
        if let [one] = drafts.as_mut_slice() {
            one.amount.clear();
        }
        while drafts.len() < 2 {
            drafts.push(Draft {
                key: drafts.len() as u32,
                category: None,
                amount: String::new(),
                note: String::new(),
            });
        }
        drafts
    });
    let mut next_key = use_signal(|| splits.len().max(2) as u32);
    let mut failed = use_signal(|| false);

    // The amounts typed, `None` where one is not an amount; and what is
    // left for the last part.
    let parts: Vec<Option<i64>> = {
        let drafts = drafts.read();
        drafts[..drafts.len() - 1]
            .iter()
            .map(|draft| part_amount(&draft.amount, amount))
            .collect()
    };
    let left = parts
        .iter()
        .try_fold(amount, |left, part| left.checked_sub((*part)?));
    let complete = left.is_some_and(|left| left != 0)
        && parts.iter().all(|part| part.is_some_and(|part| part != 0))
        && drafts.read().iter().all(|draft| draft.category.is_some());

    let save = move |event: FormEvent| async move {
        event.prevent_default();
        let parts: Option<Vec<PartChoice>> = drafts
            .peek()
            .iter()
            .map(|draft| {
                Some(PartChoice {
                    category_id: draft.category?,
                    amount: part_amount(&draft.amount, amount).unwrap_or(0),
                    note: Some(draft.note.trim().to_string()).filter(|note| !note.is_empty()),
                })
            })
            .collect();
        let Some(parts) = parts else {
            return;
        };
        match api::split(row_id, parts).await {
            Ok(parts) => done.call(Some(Split::Parts(parts))),
            Err(_) => failed.set(true),
        }
    };
    let undo = move |_| async move {
        match api::undo_split(row_id).await {
            Ok(name) => done.call(Some(Split::Undone(first.unwrap_or_default(), name))),
            Err(_) => failed.set(true),
        }
    };

    // The payee's and the most used first, then all of them.
    let groups: Vec<(&'static str, Vec<CategoryOption>)> = match &*choices.read() {
        Some(Ok(choices)) => {
            let options = |ids: &[i64]| -> Vec<CategoryOption> {
                ids.iter()
                    .filter_map(|id| choices.categories.iter().find(|c| c.id == *id).cloned())
                    .collect()
            };
            vec![
                (texts.for_this_payee, options(&choices.for_payee)),
                (texts.most_used, options(&choices.most_used)),
                (texts.all_categories, choices.categories.clone()),
            ]
        }
        _ => Vec::new(),
    };
    // Each part's category is selected where it is first offered.
    let first_offered = |category: Option<i64>| {
        groups
            .iter()
            .enumerate()
            .find(|(_, (_, options))| options.iter().any(|o| Some(o.id) == category))
            .map(|(at, _)| at)
    };
    let count = drafts.read().len();
    rsx! {
        form { class: "filing split-form", onsubmit: save,
            p { class: "explained", {texts.split_explained} }
            if let Some(Err(_)) = &*choices.read() {
                p { role: "alert", {texts.failed} }
            }
            ol { class: "parts",
                for (index, draft) in drafts.read().iter().cloned().enumerate() {
                    li { key: "{draft.key}", class: "part",
                        select {
                            "aria-label": texts.category,
                            onchange: move |event| {
                                drafts.write()[index].category = event.value().parse().ok();
                            },
                            option { value: "", selected: draft.category.is_none(), {texts.choose_category} }
                            for (at, (label, options)) in groups.iter().enumerate() {
                                if !options.is_empty() {
                                    optgroup { key: "{at}", label: *label,
                                        for option in options {
                                            option {
                                                value: "{option.id}",
                                                selected: draft.category == Some(option.id)
                                                    && first_offered(draft.category) == Some(at),
                                                {option.name.clone()}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if index + 1 < count {
                            input {
                                "aria-label": texts.part_amount,
                                class: "part-amount",
                                r#type: "text",
                                inputmode: "decimal",
                                value: "{draft.amount}",
                                oninput: move |event| drafts.write()[index].amount = event.value(),
                            }
                        } else {
                            span { class: "part-amount left",
                                "{texts.left_for_last}: "
                                span { class: "amount",
                                    match left {
                                        Some(left) => language.format_money(left, &currency),
                                        None => "–".to_string(),
                                    }
                                }
                            }
                        }
                        input {
                            "aria-label": texts.part_note,
                            class: "part-note",
                            r#type: "text",
                            placeholder: texts.part_note,
                            value: "{draft.note}",
                            oninput: move |event| drafts.write()[index].note = event.value(),
                        }
                        // The last part holds what is left: it stays.
                        if count > 2 && index + 1 < count {
                            button {
                                r#type: "button",
                                class: "remove-part",
                                title: texts.remove_part,
                                "aria-label": texts.remove_part,
                                onclick: move |_| {
                                    drafts.write().remove(index);
                                },
                                "×"
                            }
                        }
                    }
                }
            }
            button {
                r#type: "button",
                class: "add-part",
                onclick: move |_| {
                    let key = next_key();
                    next_key.set(key + 1);
                    let mut drafts = drafts.write();
                    let before_last = drafts.len() - 1;
                    drafts.insert(before_last, Draft {
                        key,
                        category: None,
                        amount: String::new(),
                        note: String::new(),
                    });
                },
                {texts.add_part}
            }
            if failed() {
                p { role: "alert", {texts.not_saved} }
            }
            div { class: "buttons",
                button { r#type: "submit", disabled: !complete, {texts.save} }
                if is_split {
                    button { r#type: "button", class: "undo-split", onclick: undo, {texts.undo_split} }
                }
                button { r#type: "button", onclick: move |_| done.call(None), {texts.cancel} }
            }
        }
    }
}

/// A part's amount as typed: without a sign in the direction of the
/// transaction's `amount`, with one as signed.
fn part_amount(typed: &str, amount: i64) -> Option<i64> {
    let part = my_money_types::parse_amount(typed)?;
    let signed = typed.trim_start().starts_with(['-', '\u{2212}', '+']);
    Some(if !signed && amount < 0 { -part } else { part })
}

/// A part's `part` as it would be typed: without a sign in the direction of
/// the transaction's `amount`.
fn as_typed(part: i64, amount: i64, language: Language) -> String {
    if (part < 0) == (amount < 0) {
        language.format_decimal(part.abs(), 2)
    } else if part > 0 {
        format!("+{}", language.format_decimal(part, 2))
    } else {
        language.format_decimal(part, 2)
    }
}
