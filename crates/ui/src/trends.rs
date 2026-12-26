//! Chosen categories over the years (US-52): up to six, per month or per
//! year from the ledger's first transaction to today, in the reporting
//! currency (US-53), as a chart with a line per category, and per month its
//! moving average over twelve months; below it, a table of the same
//! numbers. Every month or year of a category opens its transactions
//! (US-51). The device remembers the choice.

use dioxus::prelude::*;
use my_money_types::{
    CategoryNode, Language, Line, MAX_TREND_CATEGORIES, ReportPeriod, Trend, TrendChoice,
    TrendStep, Trends, moving_average,
};

use crate::report::{Behind, Opened, this_month, today};
use crate::texts::Texts;
use crate::{ReportingCurrencySwitch, api, use_language, use_line, use_reporting_currency};

/// A colour per category, in the order chosen: the first six slots of the
/// reference palette, which keep adjacent lines apart for colour-blind eyes
/// too. A category's name stands beside its colour everywhere.
const COLOURS: [&str; MAX_TREND_CATEGORIES] = [
    "#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17",
];

/// The colour of the category `id` in `choice`.
fn colour(choice: &TrendChoice, id: i64) -> &'static str {
    let at = choice.categories.iter().position(|c| *c == id).unwrap_or(0);
    COLOURS[at % COLOURS.len()]
}

/// The colour standing for a category.
#[component]
fn Swatch(colour: &'static str) -> Element {
    rsx! { span { class: "swatch", style: "background: {colour}" } }
}

/// The month or year as the screen names it.
fn period_name(texts: &Texts, period: &ReportPeriod) -> String {
    match period {
        ReportPeriod::Month { year, month } => format!(
            "{} {year}",
            texts.months[usize::from(*month).saturating_sub(1) % 12]
        ),
        ReportPeriod::Year { year } => year.to_string(),
        ReportPeriod::Days { from, through } => format!("{from} – {through}"),
    }
}

/// The device's choice, as the screen reads and changes it.
fn use_trend_choice() -> Signal<TrendChoice> {
    use_context::<Signal<TrendChoice>>()
}

/// Changes the device's choice at once, and has it kept once the server
/// has it.
fn change(mut choice: Signal<TrendChoice>, changed: TrendChoice) {
    choice.set(changed.clone());
    spawn(async move {
        let _ = api::choose_trends(&changed).await;
    });
}

/// The screen, in the menu.
#[component]
pub fn TrendsScreen() -> Element {
    let (_, texts) = use_language();
    let currency = use_reporting_currency();
    let choice = use_trend_choice();
    let tree = use_resource(api::category_tree);
    let mut trends = use_resource(move || {
        let (choice, currency) = (choice(), currency());
        async move { api::trends(&choice, today(), currency).await }
    });
    let opened = use_signal(|| None::<Opened>);
    let drilled = use_signal(this_month);
    let selected = use_signal(|| None::<usize>);
    let nodes = tree
        .read()
        .as_ref()
        .and_then(|tree| tree.as_ref().ok())
        .map(|tree| tree.categories.clone())
        .unwrap_or_default();
    rsx! {
        h1 { {texts.trends} }
        ReportingCurrencySwitch {}
        Chooser { nodes }
        Step { selected }
        if opened.read().is_none() {
            match &*trends.read() {
                None => rsx! { p { {texts.loading} } },
                Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
                Some(Ok(found)) if found.trends.is_empty() => rsx! {
                    p { {texts.choose_trend_categories} }
                },
                Some(Ok(found)) if found.periods.is_empty() => rsx! {
                    p { {texts.no_transactions} }
                },
                Some(Ok(found)) => rsx! {
                    if !found.missing.is_empty() {
                        p { class: "missing-rate", role: "status",
                            "{texts.without} {found.missing.join(\", \")}: {texts.rate_missing}."
                        }
                    }
                    Chart { trends: found.clone(), selected }
                    Readout { trends: found.clone(), selected, opened, drilled }
                    Table { trends: found.clone(), opened, drilled }
                },
            }
        }
        if opened.read().is_some() {
            Behind { opened, period: drilled, changed: move |_| trends.restart() }
        }
    }
}

/// The chosen categories, each removable, and the choice of another while
/// fewer than six are chosen.
#[component]
fn Chooser(nodes: Vec<CategoryNode>) -> Element {
    let (language, texts) = use_language();
    let choice = use_trend_choice();
    let name = |node: &CategoryNode| match language {
        Language::German => node.name_de.clone(),
        Language::Norwegian => node.name_no.clone(),
    };
    // `Parent › Name`, as the report's transactions name a category.
    let path = |id: i64| {
        let mut names = Vec::new();
        let mut at = nodes.iter().find(|node| node.id == id);
        while let Some(node) = at {
            names.push(name(node));
            // At most as deep as there are categories.
            if names.len() > nodes.len() {
                break;
            }
            at = node
                .parent_id
                .and_then(|up| nodes.iter().find(|node| node.id == up));
        }
        names.reverse();
        names.join(" › ")
    };
    let current = choice();
    // A category deleted since it was chosen is gone from the choice.
    let chosen: Vec<i64> = current
        .categories
        .iter()
        .copied()
        .filter(|id| nodes.is_empty() || nodes.iter().any(|node| node.id == *id))
        .collect();
    let full = chosen.len() >= MAX_TREND_CATEGORIES;
    rsx! {
        ul { class: "trend-choice",
            for id in chosen.clone() {
                li { key: "{id}",
                    Swatch { colour: colour(&current, id) }
                    span { class: "name", {path(id)} }
                    button {
                        r#type: "button",
                        class: "remove",
                        aria_label: (texts.remove_named)(&path(id)),
                        title: (texts.remove_named)(&path(id)),
                        onclick: {
                            let chosen = chosen.clone();
                            move |_| {
                                let categories = chosen.iter().copied().filter(|other| *other != id).collect();
                                change(choice, TrendChoice { categories, ..choice() });
                            }
                        },
                        "×"
                    }
                }
            }
        }
        if full {
            p { class: "at-most", {texts.at_most_six} }
        } else if !nodes.is_empty() {
            select {
                class: "add-category",
                aria_label: texts.add_category,
                onchange: move |event: FormEvent| {
                    let Ok(id) = event.value().parse::<i64>() else {
                        return;
                    };
                    if !chosen.contains(&id) {
                        let mut categories = chosen.clone();
                        categories.push(id);
                        change(choice, TrendChoice { categories, ..choice() });
                    }
                },
                option { value: "", selected: true, {texts.add_category} }
                for node in nodes.iter() {
                    option {
                        key: "{node.id}",
                        value: "{node.id}",
                        disabled: current.categories.contains(&node.id),
                        {format!("{}{}", "\u{a0}\u{a0}\u{a0}".repeat(node.depth), name(node))}
                    }
                }
            }
        }
    }
}

/// Per month or per year.
#[component]
fn Step(selected: Signal<Option<usize>>) -> Element {
    let (_, texts) = use_language();
    let choice = use_trend_choice();
    let by = choice().by;
    rsx! {
        div { class: "period-kind", role: "group", aria_label: texts.kind_of_period,
            for (name, step) in [(texts.month, TrendStep::Month), (texts.year, TrendStep::Year)] {
                button {
                    r#type: "button",
                    aria_pressed: by == step,
                    onclick: move |_| {
                        if by != step {
                            selected.set(None);
                            change(choice, TrendChoice { by: step, ..choice() });
                        }
                    },
                    {name}
                }
            }
        }
    }
}

/// The chart's size in its own units, as wide as the screen has room for,
/// so its text stays the size of the screen's.
fn size(line: Line) -> (f64, f64) {
    match line {
        Line::Wide => (720.0, 320.0),
        Line::Narrow => (360.0, 260.0),
    }
}

/// Room for the axes' labels: left, right, top, bottom.
const MARGIN: (f64, f64, f64, f64) = (64.0, 12.0, 24.0, 28.0);

/// A round step between the axis' lines, about a quarter of `range`.
fn tick_step(range: f64) -> f64 {
    let rough = (range / 4.0).max(1.0);
    let power = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * power)
        .find(|step| *step >= rough)
        .unwrap_or(10.0 * power);
    step.max(100.0)
}

/// A category's line through `points`, the last of which is not over:
/// the segment into it dashed.
fn line_through(points: &[(f64, f64)]) -> (String, Option<String>) {
    let to_text = |points: &[(f64, f64)]| {
        points
            .iter()
            .map(|(x, y)| format!("{x:.1},{y:.1}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match points.len() {
        0 | 1 => (to_text(points), None),
        n => (to_text(&points[..n - 1]), Some(to_text(&points[n - 2..]))),
    }
}

/// A category's lines as drawn: its colour, its amounts up to the period
/// not over, the segment into that one, and its moving average.
#[derive(Clone)]
struct Drawn {
    colour: &'static str,
    complete: String,
    last: Option<String>,
    average: Option<String>,
}

/// The chart: a line per category, thin per month with its moving average
/// strong, or strong per year; the month or year not over yet set apart.
/// A tap or the pointer on a month or year selects it, which
/// [`Readout`] shows; it stays selected once the pointer leaves, so that
/// its amounts below can be clicked.
#[component]
fn Chart(trends: Trends, selected: Signal<Option<usize>>) -> Element {
    let (language, texts) = use_language();
    let choice = use_trend_choice();
    let (width, height) = size(use_line());
    let (left, right, top, bottom) = MARGIN;
    let (plot_w, plot_h) = (width - left - right, height - top - bottom);
    let n = trends.periods.len();
    let monthly = trends.by == TrendStep::Month;
    let averages: Vec<Vec<Option<i64>>> = trends
        .trends
        .iter()
        .map(|trend| {
            if monthly {
                moving_average(&trend.amounts)
            } else {
                Vec::new()
            }
        })
        .collect();
    let values = trends
        .trends
        .iter()
        .flat_map(|trend| trend.amounts.iter().copied())
        .chain(averages.iter().flatten().flatten().copied());
    let (low, high) = values.fold((0i64, 0i64), |(low, high), v| (low.min(v), high.max(v)));
    let step = tick_step((high - low) as f64);
    let (low, high) = (
        (low as f64 / step).floor() * step,
        ((high as f64 / step).ceil() * step).max(step),
    );
    let x = move |at: usize| left + (at as f64 + 0.5) * plot_w / n as f64;
    let y = move |amount: f64| top + (high - amount) / (high - low) * plot_h;
    let column = plot_w / n as f64;
    let ticks: Vec<f64> = (0..)
        .map(|k| low + k as f64 * step)
        .take_while(|tick| *tick <= high + 0.5)
        .collect();
    // The years labelled, far enough apart.
    let per_year = if monthly { 12.0 * column } else { column };
    let every = (44.0 / per_year).ceil().max(1.0) as i32;
    let labels: Vec<(usize, i32)> = trends
        .periods
        .iter()
        .enumerate()
        .filter_map(|(at, period)| match period {
            ReportPeriod::Month { year, month: 1 } | ReportPeriod::Year { year } => {
                Some((at, *year))
            }
            _ => None,
        })
        .filter(|(_, year)| year % every == 0)
        // Not one cut off at the right.
        .filter(|(at, _)| x(*at) - column / 2.0 + 34.0 <= width)
        .collect();
    let lines: Vec<Drawn> = trends
        .trends
        .iter()
        .zip(&averages)
        .map(|(trend, average)| {
            let points: Vec<(f64, f64)> = trend
                .amounts
                .iter()
                .enumerate()
                .map(|(at, amount)| (x(at), y(*amount as f64)))
                .collect();
            let average: Vec<String> = average
                .iter()
                .enumerate()
                .filter_map(|(at, v)| v.map(|v| format!("{:.1},{:.1}", x(at), y(v as f64))))
                .collect();
            let (complete, last) = line_through(&points);
            Drawn {
                colour: colour(&choice(), trend.id),
                complete,
                last,
                average: (!average.is_empty()).then(|| average.join(" ")),
            }
        })
        .collect();
    let chosen = selected().filter(|at| *at < n);
    let code = trends.currency.code();
    rsx! {
        figure { class: "trend-chart",
            svg {
                view_box: "0 0 {width} {height}",
                role: "img",
                "aria-label": texts.trend_chart,
                // The month or year not over yet.
                rect {
                    class: "not-complete",
                    x: "{x(n - 1) - column / 2.0}",
                    y: "{top}",
                    width: "{column}",
                    height: "{plot_h}",
                }
                // The axis' currency, above its numbers.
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
                for (at, year) in labels.iter().copied() {
                    text {
                        class: "axis",
                        x: "{x(at) - column / 2.0}",
                        y: "{height - 8.0}",
                        text_anchor: "start",
                        "{year}"
                    }
                }
                for Drawn { colour, complete, last, average } in lines.iter().cloned() {
                    g { class: if monthly { "trend monthly" } else { "trend" }, stroke: colour,
                        polyline { class: "amounts", points: "{complete}" }
                        if let Some(last) = last {
                            polyline { class: "amounts not-over", points: "{last}" }
                        }
                        if let Some(average) = average {
                            polyline { class: "average", points: "{average}" }
                        }
                    }
                }
                if let Some(at) = chosen {
                    line {
                        class: "crosshair",
                        x1: "{x(at)}",
                        x2: "{x(at)}",
                        y1: "{top}",
                        y2: "{top + plot_h}",
                    }
                    for trend in trends.trends.iter() {
                        circle {
                            class: "marker",
                            cx: "{x(at)}",
                            cy: "{y(trend.amounts[at] as f64)}",
                            r: "4",
                            fill: colour(&choice(), trend.id),
                        }
                    }
                }
                // Larger than the marks: a whole month or year each.
                for at in 0..n {
                    rect {
                        class: "hit",
                        x: "{x(at) - column / 2.0}",
                        y: "{top}",
                        width: "{column}",
                        height: "{plot_h}",
                        onmouseenter: move |_| selected.set(Some(at)),
                        onclick: move |_| selected.set(Some(at)),
                        title {
                            {period_name(texts, &trends.periods[at])}
                            if at + 1 == n { " ({texts.not_complete})" }
                        }
                    }
                }
            }
            figcaption { class: "trend-legend",
                for trend in trends.trends.iter() {
                    span { class: "entry",
                        Swatch { colour: colour(&choice(), trend.id) }
                        {trend.name.clone()}
                    }
                }
                if monthly {
                    span { class: "entry key",
                        span { class: "sample thin" }
                        {texts.per_month_line}
                    }
                    span { class: "entry key",
                        span { class: "sample strong" }
                        {texts.moving_average}
                    }
                }
            }
        }
    }
}

/// What a category's amount opens: its transactions in `period`.
fn opens(texts: &Texts, trend: &Trend, period: &ReportPeriod) -> Opened {
    Opened::category(
        format!("{} · {}", trend.name, period_name(texts, period)),
        trend.id,
        false,
        trend.sign(),
    )
}

/// The month or year selected on the chart: each category's amount, which
/// opens its transactions, and its moving average.
#[component]
fn Readout(
    trends: Trends,
    selected: Signal<Option<usize>>,
    opened: Signal<Option<Opened>>,
    drilled: Signal<ReportPeriod>,
) -> Element {
    let (language, texts) = use_language();
    let choice = use_trend_choice();
    let Some(at) = selected().filter(|at| *at < trends.periods.len()) else {
        return rsx! {};
    };
    let period = trends.periods[at].clone();
    let last = at + 1 == trends.periods.len();
    let code = trends.currency.code();
    let monthly = trends.by == TrendStep::Month;
    rsx! {
        section { class: "trend-readout", aria_live: "polite",
            h2 {
                {period_name(texts, &period)}
                if last {
                    span { class: "not-complete", " ({texts.not_complete})" }
                }
            }
            ul {
                for trend in trends.trends.iter().cloned() {
                    li { key: "{trend.id}",
                        Swatch { colour: colour(&choice(), trend.id) }
                        span { class: "name", {trend.name.clone()} }
                        button {
                            r#type: "button",
                            class: "amount",
                            onclick: {
                                let (opens, period) = (opens(texts, &trend, &period), period.clone());
                                move |_| {
                                    drilled.set(period.clone());
                                    opened.set(Some(opens.clone()));
                                }
                            },
                            {language.format_money(trend.amounts[at], code)}
                        }
                        if monthly {
                            if let Some(average) = moving_average(&trend.amounts)[at] {
                                span { class: "average",
                                    title: texts.moving_average,
                                    "Ø {language.format_money(average, code)}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The same numbers as the chart: a row per month or year, the newest
/// first, a column per category; each amount opens its transactions.
#[component]
fn Table(trends: Trends, opened: Signal<Option<Opened>>, drilled: Signal<ReportPeriod>) -> Element {
    let (language, texts) = use_language();
    let choice = use_trend_choice();
    let code = trends.currency.code();
    let monthly = trends.by == TrendStep::Month;
    let averages: Vec<Vec<Option<i64>>> = trends
        .trends
        .iter()
        .map(|trend| moving_average(&trend.amounts))
        .collect();
    let n = trends.periods.len();
    rsx! {
        div { class: "trend-table",
            table {
                thead {
                    tr {
                        th { scope: "col", if monthly { {texts.month} } else { {texts.year} } }
                        for trend in trends.trends.iter() {
                            th { scope: "col", key: "{trend.id}",
                                Swatch { colour: colour(&choice(), trend.id) }
                                {trend.name.clone()}
                            }
                        }
                    }
                }
                tbody {
                    for at in (0..n).rev() {
                        tr { key: "{at}", class: if at + 1 == n { "not-complete" } else { "" },
                            th { scope: "row",
                                {period_name(texts, &trends.periods[at])}
                                if at + 1 == n {
                                    span { class: "not-complete", " ({texts.not_complete})" }
                                }
                            }
                            for (trend, average) in trends.trends.iter().cloned().zip(averages.iter().cloned()) {
                                td { key: "{trend.id}",
                                    button {
                                        r#type: "button",
                                        class: "amount",
                                        aria_label: (texts.transactions_of)(&format!("{} · {}", trend.name, period_name(texts, &trends.periods[at]))),
                                        onclick: {
                                            let period = trends.periods[at].clone();
                                            let opens = opens(texts, &trend, &period);
                                            move |_| {
                                                drilled.set(period.clone());
                                                opened.set(Some(opens.clone()));
                                            }
                                        },
                                        {language.format_money(trend.amounts[at], code)}
                                    }
                                    if monthly {
                                        if let Some(average) = average[at] {
                                            span { class: "average", title: texts.moving_average,
                                                "Ø {language.format_money(average, code)}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
