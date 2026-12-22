//! The category tree (US-43): categories created at the top or under any
//! other, each with a German and a Norwegian name; renamed and moved, their
//! subcategories along; merged into another, or deleted, a warning naming
//! how many transactions are left without a category.

use dioxus::prelude::*;
use my_money_types::{CategoryNames, CategoryNode, Language};

use crate::api::{self, NotSaved};
use crate::use_language;

/// What is being done in the tree.
#[derive(Clone, Copy, PartialEq)]
enum Doing {
    /// A new category, under this one or at the top.
    Creating(Option<i64>),
    Changing(i64),
    Merging(i64),
    Deleting(i64),
}

/// The tree, read when the screen opens and after each change.
#[component]
pub fn CategoriesScreen() -> Element {
    let (language, texts) = use_language();
    let mut tree = use_resource(api::category_tree);
    let mut doing = use_signal(|| None::<Doing>);
    let done = move |changed: bool| {
        doing.set(None);
        if changed {
            tree.restart();
        }
    };
    rsx! {
        h1 { {texts.categories} }
        p { {texts.categories_explained} }
        if doing() == Some(Doing::Creating(None)) {
            if let Some(Ok(tree)) = &*tree.read() {
                CategoryForm { id: None, parent_id: None, tree: tree.categories.clone(), done }
            }
        } else {
            button {
                class: "new-category",
                r#type: "button",
                onclick: move |_| doing.set(Some(Doing::Creating(None))),
                {texts.new_category}
            }
        }
        match &*tree.read() {
            None => rsx! {
                p { {texts.loading} }
            },
            Some(Err(_)) => rsx! {
                p { role: "alert", {texts.failed} }
            },
            Some(Ok(tree)) if tree.categories.is_empty() => rsx! {
                p { {texts.no_categories} }
            },
            Some(Ok(tree)) => rsx! {
                ul { class: "categories",
                    for node in tree.categories.iter() {
                        li { key: "{node.id}", class: "depth-{node.depth.min(5)}",
                            div { class: "summary",
                                span { class: "name", {own_name(node, language)} }
                                span { class: "other-name", {own_name(node, language.other())} }
                                span { class: "count", {(texts.payee_transactions)(node.transactions)} }
                            }
                            match doing() {
                                Some(Doing::Changing(id)) if id == node.id => rsx! {
                                    CategoryForm { id: Some(node.id), parent_id: node.parent_id, tree: tree.categories.clone(), done }
                                },
                                Some(Doing::Creating(Some(id))) if id == node.id => rsx! {
                                    CategoryForm { id: None, parent_id: Some(node.id), tree: tree.categories.clone(), done }
                                },
                                Some(Doing::Merging(id)) if id == node.id => rsx! {
                                    MergeForm { id: node.id, tree: tree.categories.clone(), done }
                                },
                                Some(Doing::Deleting(id)) if id == node.id => rsx! {
                                    DeleteForm { id: node.id, transactions: node.transactions, done }
                                },
                                _ => rsx! {
                                    Actions { node: node.clone(), doing }
                                },
                            }
                        }
                    }
                }
            },
        }
    }
}

/// What can be done to `node`; merged or deleted only without
/// subcategories.
#[component]
fn Actions(node: CategoryNode, doing: Signal<Option<Doing>>) -> Element {
    let (_, texts) = use_language();
    let id = node.id;
    rsx! {
        div { class: "actions",
            button { r#type: "button", onclick: move |_| doing.set(Some(Doing::Changing(id))), {texts.change} }
            button { r#type: "button", onclick: move |_| doing.set(Some(Doing::Creating(Some(id)))), {texts.add_subcategory} }
            if !node.has_subcategories {
                button { r#type: "button", onclick: move |_| doing.set(Some(Doing::Merging(id))), {texts.merge} }
                button { r#type: "button", onclick: move |_| doing.set(Some(Doing::Deleting(id))), {texts.delete} }
            }
        }
    }
}

/// The category's own name in `language`.
fn own_name(node: &CategoryNode, language: Language) -> String {
    match language {
        Language::German => node.name_de.clone(),
        Language::Norwegian => node.name_no.clone(),
    }
}

/// The category `id` named `Parent › Name` in `language`.
pub(crate) fn path(tree: &[CategoryNode], id: i64, language: Language) -> String {
    let mut names = Vec::new();
    let mut at = Some(id);
    while let Some(node) = at.and_then(|id| tree.iter().find(|node| node.id == id)) {
        names.push(own_name(node, language));
        if names.len() > tree.len() {
            break;
        }
        at = node.parent_id;
    }
    names.reverse();
    names.join(" › ")
}

/// Whether `id` is `of` or one of its subcategories, at any depth.
fn within(tree: &[CategoryNode], id: i64, of: i64) -> bool {
    let mut at = Some(id);
    let mut steps = 0;
    while let Some(here) = at {
        if here == of {
            return true;
        }
        steps += 1;
        if steps > tree.len() {
            return false;
        }
        at = tree
            .iter()
            .find(|node| node.id == here)
            .and_then(|node| node.parent_id);
    }
    false
}

/// A category's two names and where it is: the category `id`, or a new
/// one with `id` `None`, under `parent_id` to start with. `done` tells
/// whether it was saved.
#[component]
fn CategoryForm(
    id: Option<i64>,
    parent_id: Option<i64>,
    tree: Vec<CategoryNode>,
    done: EventHandler<bool>,
) -> Element {
    let (language, texts) = use_language();
    let node = id.and_then(|id| tree.iter().find(|node| node.id == id).cloned());
    let mut name_de = use_signal(|| node.as_ref().map(|n| n.name_de.clone()).unwrap_or_default());
    let mut name_no = use_signal(|| node.as_ref().map(|n| n.name_no.clone()).unwrap_or_default());
    let mut parent = use_signal(|| parent_id);
    let mut problem = use_signal(|| None::<NotSaved>);
    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        if name_de().trim().is_empty() || name_no().trim().is_empty() {
            problem.set(Some(NotSaved::NoName));
            return;
        }
        let names = CategoryNames {
            parent_id: parent(),
            name_de: name_de(),
            name_no: name_no(),
        };
        let saved = match id {
            Some(id) => api::change_category(id, &names).await,
            None => api::create_category(&names).await,
        };
        match saved {
            Ok(()) => done.call(true),
            Err(not) => problem.set(Some(not)),
        }
    };
    // Anywhere but under itself or its own.
    let places: Vec<(i64, String)> = tree
        .iter()
        .filter(|node| id.is_none_or(|id| !within(&tree, node.id, id)))
        .map(|node| (node.id, path(&tree, node.id, language)))
        .collect();
    rsx! {
        form { class: "filing category-form", onsubmit: submit,
            label {
                {texts.name_de}
                input {
                    r#type: "text",
                    name: "name_de",
                    lang: "de",
                    required: true,
                    value: "{name_de}",
                    oninput: move |event| name_de.set(event.value()),
                }
            }
            label {
                {texts.name_no}
                input {
                    r#type: "text",
                    name: "name_no",
                    lang: "no",
                    required: true,
                    value: "{name_no}",
                    oninput: move |event| name_no.set(event.value()),
                }
            }
            label {
                {texts.under}
                select {
                    name: "parent",
                    onchange: move |event| parent.set(event.value().parse().ok()),
                    option { value: "", selected: parent().is_none(), {texts.at_the_top} }
                    for (place, name) in places {
                        option {
                            key: "{place}",
                            value: "{place}",
                            selected: parent() == Some(place),
                            {name}
                        }
                    }
                }
            }
            match problem() {
                Some(NotSaved::Taken) => rsx! { p { role: "alert", {texts.category_name_taken} } },
                Some(NotSaved::UnderItself) => rsx! { p { role: "alert", {texts.category_under_itself} } },
                Some(NotSaved::NoName) => rsx! { p { role: "alert", {texts.both_names} } },
                Some(NotSaved::Failed) => rsx! { p { role: "alert", {texts.not_saved} } },
                None => rsx! {},
            }
            div { class: "buttons",
                button { r#type: "submit", {texts.save} }
                button { r#type: "button", onclick: move |_| done.call(false), {texts.cancel} }
            }
        }
    }
}

/// Merging the category `id` into another of `tree`; `done` tells whether
/// it was merged.
#[component]
fn MergeForm(id: i64, tree: Vec<CategoryNode>, done: EventHandler<bool>) -> Element {
    let (language, texts) = use_language();
    let mut into = use_signal(|| None::<i64>);
    let mut failed = use_signal(|| false);
    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        let Some(into) = into() else {
            return;
        };
        match api::merge_category(id, into).await {
            Ok(()) => done.call(true),
            Err(_) => failed.set(true),
        }
    };
    let others: Vec<(i64, String)> = tree
        .iter()
        .filter(|node| node.id != id)
        .map(|node| (node.id, path(&tree, node.id, language)))
        .collect();
    rsx! {
        form { class: "filing category-form", onsubmit: submit,
            label {
                {texts.merge_into}
                select {
                    name: "into",
                    required: true,
                    onchange: move |event| into.set(event.value().parse().ok()),
                    option { value: "", selected: into().is_none(), "" }
                    for (other, name) in others {
                        option { key: "{other}", value: "{other}", {name} }
                    }
                }
            }
            if failed() {
                p { role: "alert", {texts.not_saved} }
            }
            div { class: "buttons",
                button { r#type: "submit", {texts.merge} }
                button { r#type: "button", onclick: move |_| done.call(false), {texts.cancel} }
            }
        }
    }
}

/// Deleting the category `id`, warned how many `transactions` are left
/// without a category; `done` tells whether it was deleted.
#[component]
fn DeleteForm(id: i64, transactions: u64, done: EventHandler<bool>) -> Element {
    let (_, texts) = use_language();
    let mut failed = use_signal(|| false);
    let delete = move |_| async move {
        match api::delete_category(id).await {
            Ok(()) => done.call(true),
            Err(_) => failed.set(true),
        }
    };
    rsx! {
        div { class: "filing category-form",
            p { {texts.confirm_delete_category} }
            p { role: if transactions > 0 { "alert" } else { "status" }, {(texts.left_without_category)(transactions)} }
            if failed() {
                p { role: "alert", {texts.not_saved} }
            }
            div { class: "buttons",
                button { r#type: "button", class: "delete", onclick: delete, {texts.delete} }
                button { r#type: "button", onclick: move |_| done.call(false), {texts.cancel} }
            }
        }
    }
}
