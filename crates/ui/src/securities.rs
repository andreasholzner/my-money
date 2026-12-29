//! The table of all securities (US-61): a row per security per depot,
//! grouped under its depot, with a total per depot and one over all
//! depots in the reporting currency (US-53). Sold securities are hidden
//! until a switch shows them, as closed accounts on the overview. On the
//! phone a row shows the security, its value and its total gain; a tap
//! opens the rest. Each security leads to its page (US-60).

use dioxus::prelude::*;
use my_money_types::{
    DepotSecurities, Line, PriceSource, Securities, SecurityPrice, SecurityRow, SecurityTotals,
};

use crate::texts::{price_text, units_text};
use crate::{
    RatesMissing, ReportingCurrencySwitch, Route, api, use_language, use_line,
    use_reporting_currency,
};

#[component]
pub fn SecuritiesScreen() -> Element {
    let (_, texts) = use_language();
    let currency = use_reporting_currency();
    let securities = use_resource(move || api::securities(currency()));
    rsx! {
        h1 { {texts.securities} }
        match &*securities.read() {
            None => rsx! { p { {texts.loading} } },
            Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
            Some(Ok(securities)) => rsx! { Table { securities: securities.clone() } },
        }
    }
}

#[component]
fn Table(securities: Securities) -> Element {
    let (_, texts) = use_language();
    let mut show_sold = use_signal(|| false);
    let any_sold = securities
        .depots
        .iter()
        .any(|depot| depot.securities.iter().any(SecurityRow::sold));
    rsx! {
        section { class: "securities-total",
            h2 { {texts.all_depots} }
            ReportingCurrencySwitch {}
            Totals { totals: securities.total.clone() }
            RatesMissing { missing: securities.missing.clone() }
        }
        if securities.depots.is_empty() {
            p { {texts.no_securities} }
        }
        for depot in securities.depots.iter().filter(|depot| show_sold() || depot.holds()) {
            Depot { key: "{depot.id}", depot: depot.clone(), show_sold: show_sold() }
        }
        if any_sold {
            button {
                class: "show-sold",
                r#type: "button",
                onclick: move |_| show_sold.toggle(),
                if show_sold() { {texts.hide_sold} } else { {texts.show_sold} }
            }
        }
    }
}

/// Figures added up: the value, the gains and the cost.
#[component]
fn Totals(totals: SecurityTotals) -> Element {
    let (language, texts) = use_language();
    let money = |amount: i64| language.format_money(amount, &totals.currency);
    rsx! {
        dl { class: "totals",
            dt { {texts.value} }
            dd { class: "amount value", {money(totals.value)} }
            dt { {texts.total_gain} }
            dd { class: "amount total-gain", {money(totals.total_gain())} }
            dt { {texts.cost_basis} }
            dd { class: "amount", {money(totals.cost)} }
            dt { {texts.unrealized_gain} }
            dd { class: "amount", {money(totals.unrealized)} }
            dt { {texts.realized_gain} }
            dd { class: "amount", {money(totals.realized)} }
            dt { {texts.distributions} }
            dd { class: "amount", {money(totals.distributions)} }
        }
    }
}

#[component]
fn Depot(depot: DepotSecurities, show_sold: bool) -> Element {
    let (language, texts) = use_language();
    let line = use_line();
    let mut open = use_signal(|| None::<i64>);
    let money = |amount: i64| language.format_money(amount, &depot.currency);
    let total = depot.total.clone();
    rsx! {
        section { class: "depot",
            h2 { {depot.name.clone()} }
            table { class: if line == Line::Narrow { "securities narrow" } else { "securities" },
                thead {
                    tr {
                        th { {texts.security} }
                        if line == Line::Wide {
                            th { class: "amount", {texts.units_held} }
                            th { class: "amount", {texts.cost_basis} }
                            th { class: "amount", {texts.price} }
                        }
                        th { class: "amount", {texts.value} }
                        if line == Line::Wide {
                            th { class: "amount", {texts.unrealized_gain} }
                            th { class: "amount", {texts.realized_gain} }
                            th { class: "amount", {texts.distributions} }
                        }
                        th { class: "amount", {texts.total_gain} }
                    }
                }
                tbody {
                    for row in depot.securities.iter().filter(|row| show_sold || !row.sold()) {
                        SecurityLine {
                            key: "{row.id}",
                            row: row.clone(),
                            currency: depot.currency.clone(),
                            open: open() == Some(row.id),
                            ontoggle: move |id: i64| open.set(if open() == Some(id) { None } else { Some(id) }),
                        }
                    }
                }
                tfoot {
                    tr { class: "total",
                        th { {texts.depot_total} }
                        if line == Line::Wide {
                            td {}
                            td { class: "amount", {money(total.cost)} }
                            td {}
                        }
                        td { class: "amount value", {money(total.value)} }
                        if line == Line::Wide {
                            td { class: "amount", {money(total.unrealized)} }
                            td { class: "amount", {money(total.realized)} }
                            td { class: "amount", {money(total.distributions)} }
                        }
                        td { class: "amount total-gain", {money(total.total_gain())} }
                    }
                }
            }
        }
    }
}

/// One security's row: on the phone its name, value and total gain, the
/// rest below it once opened.
#[component]
fn SecurityLine(
    row: SecurityRow,
    currency: String,
    open: bool,
    ontoggle: EventHandler<i64>,
) -> Element {
    let (language, texts) = use_language();
    let line = use_line();
    let money = |amount: i64| language.format_money(amount, &currency);
    let value = row.value.map_or(String::new(), money);
    let id = row.id;
    let name = rsx! {
        if line == Line::Wide {
            Link { to: Route::SecurityScreen { id }, {row.name.clone()} }
        } else {
            {row.name.clone()}
        }
        if row.sold() {
            " "
            small { "({texts.sold})" }
        }
    };
    if line == Line::Wide {
        return rsx! {
            tr { class: if row.sold() { "security sold" } else { "security" },
                th { class: "name", {name} }
                td { class: "amount units", {units_text(language, row.units)} }
                td { class: "amount", {money(row.cost)} }
                td { class: "amount price", Price { price: row.price.clone(), sold: row.sold() } }
                td { class: "amount value", {value} }
                td { class: "amount", {row.unrealized.map_or(String::new(), money)} }
                td { class: "amount", {money(row.realized)} }
                td { class: "amount", {money(row.distributions)} }
                td { class: "amount total-gain", {money(row.total_gain())} }
            }
        };
    }
    rsx! {
        tr {
            class: match (row.sold(), open) {
                (true, true) => "security sold open",
                (true, false) => "security sold",
                (false, true) => "security open",
                (false, false) => "security",
            },
            role: "button",
            tabindex: "0",
            "aria-expanded": if open { "true" } else { "false" },
            onclick: move |_| ontoggle.call(id),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Enter {
                    ontoggle.call(id);
                }
            },
            th { class: "name", {name} }
            td { class: "amount value", {value} }
            td { class: "amount total-gain", {money(row.total_gain())} }
        }
        if open {
            tr { class: "security-details",
                td { colspan: "3",
                    dl {
                        dt { {texts.units_held} }
                        dd { class: "units", {units_text(language, row.units)} }
                        dt { {texts.cost_basis} }
                        dd { {money(row.cost)} }
                        dt { {texts.price} }
                        dd { class: "price", Price { price: row.price.clone(), sold: row.sold() } }
                        dt { {texts.unrealized_gain} }
                        dd { {row.unrealized.map_or(String::new(), money)} }
                        dt { {texts.realized_gain} }
                        dd { {money(row.realized)} }
                        dt { {texts.distributions} }
                        dd { {money(row.distributions)} }
                    }
                    Link { to: Route::SecurityScreen { id }, {texts.open_security} }
                }
            }
        }
    }
}

/// The latest price, its day and where it came from; that there is none,
/// for a security held.
#[component]
pub(crate) fn Price(price: Option<SecurityPrice>, sold: bool) -> Element {
    let (language, texts) = use_language();
    let Some(price) = price else {
        return rsx! {
            if !sold {
                span { class: "no-price", {texts.no_price} }
            }
        };
    };
    let amount = format!(
        "{}\u{a0}{}",
        price_text(language, price.numerator, price.denominator),
        price.currency
    );
    rsx! {
        span { class: "price-amount", {amount} }
        " "
        small { class: "price-source",
            {language.format_date(&price.day)}
            ", "
            match price.source {
                PriceSource::History => rsx! { {texts.price_from_history} },
                PriceSource::Document { id } => rsx! {
                    Link { to: Route::DocumentScreen { id }, {texts.price_from_document} }
                },
                PriceSource::Fetched => rsx! { {texts.price_fetched} },
                PriceSource::Entered => rsx! { {texts.price_entered} },
            }
        }
    }
}
