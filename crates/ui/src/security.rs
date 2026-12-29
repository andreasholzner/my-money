//! A security's page (US-60): its latest price, of whatever source, and
//! the prices the owner entered by hand, a last resort for a day no
//! document, the history or the online source has a price for. Entered,
//! changed and removed here.

use dioxus::prelude::*;
use my_money_types::{EnteredPrice, PriceProblem, SecurityPage, parse_price};

use crate::securities::Price;
use crate::texts::price_text;
use crate::{api, use_language};

#[component]
pub fn SecurityScreen(id: i64) -> Element {
    let (_, texts) = use_language();
    let mut security = use_resource(move || api::security(id));
    match &*security.read() {
        None => rsx! { p { {texts.loading} } },
        Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
        Some(Ok(page)) => rsx! {
            Security { page: page.clone(), changed: move |_| security.restart() }
        },
    }
}

#[component]
fn Security(page: SecurityPage, changed: EventHandler<()>) -> Element {
    let (language, texts) = use_language();
    let id = page.id;
    // The day and the price in the form; a price's "change" fills them in.
    let mut day = use_signal(String::new);
    let mut typed = use_signal(String::new);
    let mut failed = use_signal(|| None::<&'static str>);
    // The day of the price being changed, which goes if the day changes.
    let mut editing = use_signal(|| None::<String>);
    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        let Some(entry) = parse_price(&typed()) else {
            failed.set(Some(texts.price_invalid));
            return;
        };
        match api::enter_price(id, &day(), &entry).await {
            Ok(()) => {
                if let Some(before) = editing().filter(|before| *before != day())
                    && api::remove_price(id, &before).await.is_err()
                {
                    failed.set(Some(texts.not_saved));
                    changed.call(());
                    return;
                }
                editing.set(None);
                failed.set(None);
                day.set(String::new());
                typed.set(String::new());
                changed.call(());
            }
            Err(Some(PriceProblem::NotPositive)) => failed.set(Some(texts.price_invalid)),
            Err(Some(PriceProblem::NoDay)) => failed.set(Some(texts.day_invalid)),
            Err(None) => failed.set(Some(texts.not_saved)),
        }
    };
    let price_label = format!("{} {}", texts.price_in, page.currency);
    rsx! {
        h1 { {page.name.clone()} }
        if let Some(isin) = &page.isin {
            p { class: "isin", "ISIN {isin}" }
        }
        h2 { {texts.latest_price} }
        p { class: "security-price", Price { price: page.price.clone(), sold: false } }
        h2 { {texts.entered_prices} }
        p { class: "hint", {texts.entered_prices_hint} }
        if page.entered.is_empty() {
            p { {texts.no_entered_prices} }
        } else {
            table { class: "entered-prices",
                thead {
                    tr {
                        th { {texts.day} }
                        th { class: "amount", {texts.price} }
                        th {}
                        th {}
                    }
                }
                tbody {
                    for entered in page.entered.iter().cloned() {
                        EnteredLine {
                            key: "{entered.day}",
                            entered: entered.clone(),
                            currency: page.currency.clone(),
                            onchange: move |entered: EnteredPrice| {
                                editing.set(Some(entered.day.clone()));
                                day.set(entered.day.clone());
                                typed.set(price_text(language, entered.numerator, entered.denominator));
                                failed.set(None);
                            },
                            onremove: move |removed: String| async move {
                                match api::remove_price(id, &removed).await {
                                    Ok(()) => {
                                        if editing().as_ref() == Some(&removed) {
                                            editing.set(None);
                                        }
                                        changed.call(());
                                    }
                                    Err(_) => failed.set(Some(texts.not_saved)),
                                }
                            },
                        }
                    }
                }
            }
        }
        form { class: "filing entered-price-form", onsubmit: submit,
            label {
                {texts.day}
                input {
                    r#type: "date",
                    required: true,
                    max: crate::report::today(),
                    value: "{day}",
                    oninput: move |event| day.set(event.value()),
                }
            }
            label {
                {price_label.clone()}
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    required: true,
                    value: "{typed}",
                    oninput: move |event| typed.set(event.value()),
                }
            }
            if let Some(message) = failed() {
                p { role: "alert", {message} }
            }
            div { class: "buttons",
                button { r#type: "submit", {texts.enter_price} }
            }
        }
    }
}

/// A price entered by hand, whether it counts, and its buttons.
#[component]
fn EnteredLine(
    entered: EnteredPrice,
    currency: String,
    onchange: EventHandler<EnteredPrice>,
    onremove: EventHandler<String>,
) -> Element {
    let (language, texts) = use_language();
    let amount = format!(
        "{}\u{a0}{currency}",
        price_text(language, entered.numerator, entered.denominator)
    );
    let day = entered.day.clone();
    let counts = entered.counts;
    rsx! {
        tr { class: if counts { "entered" } else { "entered superseded" },
            td { {language.format_date(&entered.day)} }
            td { class: "amount", {amount} }
            td { class: "counts", if counts { {texts.counts} } else { {texts.does_not_count} } }
            td { class: "buttons",
                button { r#type: "button", onclick: move |_| onchange.call(entered.clone()), {texts.change} }
                button { r#type: "button", onclick: move |_| onremove.call(day.clone()), {texts.remove} }
            }
        }
    }
}
