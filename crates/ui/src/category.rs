//! Choosing a transaction's category with a few taps (US-41): the
//! categories used most for its payee first, then those used most overall,
//! each set with one tap; then the whole tree, which a search narrows down
//! by its German and Norwegian names alike.

use dioxus::prelude::*;
use my_money_types::CategoryOption;

use crate::{api, use_language};

/// The picker for the transaction of the row `row_id`, read when it opens.
/// `done` gives the category's id and name as set, or `None` if cancelled.
/// With `onsplit`, it offers to split the transaction instead (US-42).
#[component]
pub fn CategoryPicker(
    row_id: i64,
    done: EventHandler<Option<(i64, String)>>,
    onsplit: Option<EventHandler<()>>,
) -> Element {
    let (_, texts) = use_language();
    let choices = use_resource(move || api::category_choices(row_id));
    let mut search = use_signal(String::new);
    let mut failed = use_signal(|| false);
    let choose = move |category_id: i64| async move {
        match api::choose_category(row_id, category_id).await {
            Ok(name) => done.call(Some((category_id, name))),
            Err(_) => failed.set(true),
        }
    };
    rsx! {
        section { class: "category-picker", "aria-label": texts.choose_category,
            match &*choices.read() {
                None => rsx! {
                    p { {texts.loading} }
                },
                Some(Err(_)) => rsx! {
                    p { role: "alert", {texts.failed} }
                },
                Some(Ok(choices)) => {
                    let options = |ids: &[i64]| -> Vec<CategoryOption> {
                        ids.iter()
                            .filter_map(|id| {
                                choices.categories.iter().find(|c| c.id == *id).cloned()
                            })
                            .collect()
                    };
                    let for_payee = options(&choices.for_payee);
                    let most_used = options(&choices.most_used);
                    let searched = search.read().trim().to_string();
                    let tree: Vec<CategoryOption> = choices
                        .categories
                        .iter()
                        .filter(|c| searched.is_empty() || c.found_by(&searched))
                        .cloned()
                        .collect();
                    rsx! {
                        if searched.is_empty() {
                            Quick { title: texts.for_this_payee, options: for_payee, chosen: choose }
                            Quick { title: texts.most_used, options: most_used, chosen: choose }
                        }
                        label { class: "category-search",
                            span { {texts.search_category} }
                            input {
                                r#type: "search",
                                value: "{search}",
                                oninput: move |event| search.set(event.value()),
                            }
                        }
                        if tree.is_empty() {
                            p { {texts.no_category_found} }
                        } else {
                            h3 { {texts.all_categories} }
                            ul { class: "category-tree",
                                for option in tree {
                                    li { key: "{option.id}",
                                        button {
                                            r#type: "button",
                                            class: "depth-{option.depth.min(3)}",
                                            onclick: move |_| choose(option.id),
                                            // In the tree, its parents stand above it;
                                            // found, it is named in full.
                                            if searched.is_empty() {
                                                {leaf(&option.name)}
                                            } else {
                                                {option.name.clone()}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if failed() {
                p { role: "alert", {texts.not_saved} }
            }
            div { class: "buttons",
                if let Some(onsplit) = onsplit {
                    button { r#type: "button", class: "split", onclick: move |_| onsplit.call(()), {texts.split} }
                }
                button { r#type: "button", onclick: move |_| done.call(None), {texts.cancel} }
            }
        }
    }
}

/// The last part of a `Parent › Name` name.
fn leaf(name: &str) -> String {
    name.rsplit(" › ").next().unwrap_or(name).to_string()
}

/// A short list of categories under `title`, each chosen with one tap;
/// nothing if there are none.
#[component]
fn Quick(title: &'static str, options: Vec<CategoryOption>, chosen: EventHandler<i64>) -> Element {
    if options.is_empty() {
        return rsx! {};
    }
    rsx! {
        h3 { {title} }
        div { class: "category-quick",
            for option in options {
                button {
                    key: "{option.id}",
                    r#type: "button",
                    onclick: move |_| chosen.call(option.id),
                    {option.name.clone()}
                }
            }
        }
    }
}
