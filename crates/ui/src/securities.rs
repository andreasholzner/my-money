//! The table of all securities (US-61): a row per security per depot,
//! grouped under its depot, with a total per depot and one over all
//! depots in the reporting currency (US-53). Sold securities are hidden
//! until a switch shows them, as closed accounts on the overview. On the
//! phone a row shows the security, its value and its total gain; a tap
//! opens the rest. Each security leads to its page (US-60).
//!
//! The table switches to a graph (US-62): the securities' value and their
//! cost basis on each day, all depots together in the reporting currency
//! or narrowed to a depot or a security, over a year, five years or all.

use dioxus::prelude::*;
use my_money_types::{
    DepotSecurities, GraphRange, Line, PriceSource, Securities, SecuritiesGraph,
    SecuritiesGraphQuery, SecurityPrice, SecurityRow, SecurityTotals,
};

use crate::texts::{Texts, price_text, units_text};
use crate::trends::{MARGIN, Swatch, size, tick_step};
use crate::{
    RatesMissing, ReportingCurrencySwitch, Route, api, use_language, use_line,
    use_reporting_currency,
};

#[component]
pub fn SecuritiesScreen() -> Element {
    let (_, texts) = use_language();
    let currency = use_reporting_currency();
    let securities = use_resource(move || api::securities(currency()));
    let mut graph = use_signal(|| false);
    rsx! {
        h1 { {texts.securities} }
        div { class: "period-kind view-kind", role: "group", aria_label: texts.kind_of_view,
            for (name, shows_graph) in [(texts.table_view, false), (texts.graph_view, true)] {
                button {
                    r#type: "button",
                    aria_pressed: graph() == shows_graph,
                    onclick: move |_| graph.set(shows_graph),
                    {name}
                }
            }
        }
        match &*securities.read() {
            None => rsx! { p { {texts.loading} } },
            Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
            Some(Ok(securities)) if graph() => rsx! { Graph { securities: securities.clone() } },
            Some(Ok(securities)) => rsx! { Table { securities: securities.clone() } },
        }
    }
}

/// A depot, or a security of one, the graph is narrowed to, as the choice
/// writes it: nothing for all depots, `depot` or `depot:security`.
fn narrowed(choice: &str) -> (Option<i64>, Option<i64>) {
    let (depot, security) = choice.split_once(':').unwrap_or((choice, ""));
    (depot.parse().ok(), security.parse().ok())
}

/// The graph of the securities: the choice of a depot or security and of
/// the range, the chart, and the day selected on it.
#[component]
fn Graph(securities: Securities) -> Element {
    let (_, texts) = use_language();
    let currency = use_reporting_currency();
    let mut range = use_signal(GraphRange::default);
    let mut choice = use_signal(String::new);
    let selected = use_signal(|| None::<usize>);
    let graph = use_resource(move || {
        let (depot, security) = narrowed(&choice());
        let query = SecuritiesGraphQuery {
            currency: currency(),
            range: range(),
            depot,
            security,
        };
        api::securities_graph(query)
    });
    let ranges = [
        (texts.one_year, GraphRange::Year),
        (texts.five_years, GraphRange::FiveYears),
        (texts.all_years, GraphRange::All),
    ];
    rsx! {
        div { class: "graph-choice",
            ReportingCurrencySwitch {}
            select {
                class: "narrow-to",
                aria_label: texts.narrow_to,
                onchange: move |event: FormEvent| choice.set(event.value()),
                option { value: "", selected: choice().is_empty(), {texts.all_depots} }
                for depot in securities.depots.iter() {
                    option {
                        key: "{depot.id}",
                        value: "{depot.id}",
                        selected: choice() == depot.id.to_string(),
                        {depot.name.clone()}
                    }
                    for row in depot.securities.iter() {
                        option {
                            key: "{depot.id}:{row.id}",
                            value: "{depot.id}:{row.id}",
                            selected: choice() == format!("{}:{}", depot.id, row.id),
                            {format!("\u{a0}\u{a0}\u{a0}{}", row.name)}
                            if row.sold() { " ({texts.sold})" }
                        }
                    }
                }
            }
            div { class: "period-kind graph-range", role: "group", aria_label: texts.graph_range,
                for (name, chosen) in ranges {
                    button {
                        r#type: "button",
                        aria_pressed: range() == chosen,
                        onclick: move |_| range.set(chosen),
                        {name}
                    }
                }
            }
        }
        match &*graph.read() {
            None => rsx! { p { {texts.loading} } },
            Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
            Some(Ok(graph)) if graph.days.is_empty() => rsx! { p { {texts.no_securities} } },
            Some(Ok(graph)) => rsx! {
                RatesMissing { missing: graph.missing.clone() }
                Chart { graph: graph.clone(), selected }
                Readout { graph: graph.clone(), selected }
            },
        }
    }
}

/// The colours of the two lines: the value's and the cost basis', the first
/// two slots of the reference palette, as the trends' (US-52).
const VALUE_COLOUR: &str = "#257de0";
const COST_COLOUR: &str = "#f47230";

/// How many parts of the chart a tap or the pointer selects a day in, at
/// most: the last day of each.
const HIT_COLUMNS: usize = 180;

/// The labels of the time axis, far enough apart: the years, or for a year
/// or less, the months, with where each starts.
fn time_labels(texts: &Texts, days: &[String], x: impl Fn(usize) -> f64) -> Vec<(f64, String)> {
    let monthly = days.len() <= 400;
    let starts: Vec<(usize, String)> = days
        .iter()
        .enumerate()
        .filter_map(|(at, day)| {
            let (year, month, of_month) = (day.get(0..4)?, day.get(5..7)?, day.get(8..10)?);
            match (monthly, month, of_month) {
                (true, _, "01") => {
                    let month: usize = month.parse().ok()?;
                    let name: String = texts.months[(month + 11) % 12].chars().take(3).collect();
                    Some((at, format!("{name} {}", &year[2..])))
                }
                (false, "01", "01") => Some((at, year.to_string())),
                _ => None,
            }
        })
        .collect();
    let mut labels: Vec<(f64, String)> = Vec::new();
    for (at, label) in starts {
        let at = x(at);
        if labels.last().is_none_or(|(last, _)| at - last >= 44.0) {
            labels.push((at, label));
        }
    }
    labels
}

/// The chart: the value and the cost basis, each a line over the days.
/// A tap or the pointer selects a day, which [`Readout`] shows.
#[component]
fn Chart(graph: SecuritiesGraph, selected: Signal<Option<usize>>) -> Element {
    let (language, texts) = use_language();
    let (width, height) = size(use_line());
    let (left, right, top, bottom) = MARGIN;
    let (plot_w, plot_h) = (width - left - right, height - top - bottom);
    let n = graph.days.len();
    let high = graph
        .days
        .iter()
        .map(|day| day.value.max(day.cost))
        .max()
        .unwrap_or(0);
    let step = tick_step(high as f64);
    let high = ((high as f64 / step).ceil() * step).max(step);
    let x = move |at: usize| {
        if n == 1 {
            left + plot_w / 2.0
        } else {
            left + at as f64 * plot_w / (n - 1) as f64
        }
    };
    let y = move |amount: f64| top + (high - amount) / high * plot_h;
    let ticks: Vec<f64> = (0..)
        .map(|k| k as f64 * step)
        .take_while(|tick| *tick <= high + 0.5)
        .collect();
    let line = |amount: fn(&my_money_types::GraphDay) -> i64| {
        graph
            .days
            .iter()
            .enumerate()
            .map(|(at, day)| format!("{:.1},{:.1}", x(at), y(amount(day) as f64)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let values = line(|day| day.value);
    let costs = line(|day| day.cost);
    let days: Vec<String> = graph.days.iter().map(|day| day.day.clone()).collect();
    let labels = time_labels(texts, &days, x);
    let columns = n.min(HIT_COLUMNS);
    let column = plot_w / columns as f64;
    // The last day of each column.
    let hits: Vec<usize> = (0..columns)
        .map(|c| ((c + 1) * n).div_ceil(columns) - 1)
        .collect();
    let chosen = selected().filter(|at| *at < n);
    let code = graph.reporting_currency.code();
    rsx! {
        figure { class: "trend-chart securities-chart",
            svg {
                view_box: "0 0 {width} {height}",
                role: "img",
                "aria-label": texts.securities_chart,
                text { class: "axis", x: "{left - 6.0}", y: "{top - 10.0}", text_anchor: "end", "{code}" }
                for tick in ticks.iter().copied() {
                    line {
                        class: if tick == 0.0 { "grid zero" } else { "grid" },
                        x1: "{left}",
                        x2: "{width - right}",
                        y1: "{y(tick)}",
                        y2: "{y(tick)}",
                    }
                    text {
                        class: "axis",
                        x: "{left - 6.0}",
                        y: "{y(tick) + 4.0}",
                        text_anchor: "end",
                        {language.format_decimal((tick / 100.0).round() as i64, 0)}
                    }
                }
                for (at, label) in labels.iter().cloned() {
                    line { class: "grid", x1: "{at}", x2: "{at}", y1: "{top + plot_h}", y2: "{top + plot_h + 4.0}" }
                    text { class: "axis", x: "{at}", y: "{height - 8.0}", text_anchor: "start", "{label}" }
                }
                polyline { class: "line cost", stroke: COST_COLOUR, points: "{costs}" }
                polyline { class: "line value", stroke: VALUE_COLOUR, points: "{values}" }
                if let Some(at) = chosen {
                    line { class: "crosshair", x1: "{x(at)}", x2: "{x(at)}", y1: "{top}", y2: "{top + plot_h}" }
                    circle { class: "marker", cx: "{x(at)}", cy: "{y(graph.days[at].cost as f64)}", r: "4", fill: COST_COLOUR }
                    circle { class: "marker", cx: "{x(at)}", cy: "{y(graph.days[at].value as f64)}", r: "4", fill: VALUE_COLOUR }
                }
                for (c, at) in hits.iter().copied().enumerate() {
                    rect {
                        class: "hit",
                        x: "{left + c as f64 * column}",
                        y: "{top}",
                        width: "{column}",
                        height: "{plot_h}",
                        onmouseenter: move |_| selected.set(Some(at)),
                        onclick: move |_| selected.set(Some(at)),
                    }
                }
            }
            figcaption { class: "trend-legend",
                span { class: "entry",
                    Swatch { colour: VALUE_COLOUR }
                    {texts.value}
                }
                span { class: "entry",
                    Swatch { colour: COST_COLOUR }
                    {texts.cost_basis}
                }
            }
        }
    }
}

/// The day selected on the chart: its value, cost basis and their
/// difference; the last day until one is selected.
#[component]
fn Readout(graph: SecuritiesGraph, selected: Signal<Option<usize>>) -> Element {
    let (language, texts) = use_language();
    let n = graph.days.len();
    let at = selected().filter(|at| *at < n).unwrap_or(n - 1);
    let day = &graph.days[at];
    let code = graph.reporting_currency.code();
    let money = |amount: i64| language.format_money(amount, code);
    rsx! {
        section { class: "graph-readout", aria_live: "polite",
            h2 { {language.format_date(&day.day)} }
            dl {
                dt { {texts.value} }
                dd { class: "value", {money(day.value)} }
                dt { {texts.cost_basis} }
                dd { class: "cost", {money(day.cost)} }
                dt { {texts.unrealized_gain} }
                dd { class: "gain", {money(day.value - day.cost)} }
            }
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
