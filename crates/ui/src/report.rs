//! The report of income and spending per category (US-50): for a month, a
//! year or chosen days, in the reporting currency (US-53), opening on the
//! current month; and, on the overview (US-70), the spending this month
//! beside the monthly average of the twelve months before.

use dioxus::prelude::*;
use my_money_types::{CategoryTotal, ReportPeriod, SpendingReport, share};

use crate::{ReportingCurrencySwitch, Route, api, use_language, use_reporting_currency};

/// Today on the device, `YYYY-MM-DD`: the owner's day, not the server's.
fn today() -> String {
    let now = js_sys::Date::new_0();
    format!(
        "{:04}-{:02}-{:02}",
        now.get_full_year(),
        now.get_month() + 1,
        now.get_date()
    )
}

/// The current month on the device.
fn this_month() -> ReportPeriod {
    ReportPeriod::month_of(&today()).unwrap_or(ReportPeriod::Year { year: 2025 })
}

/// The report's screen, in the menu: opens on the current month.
#[component]
pub fn SpendingScreen() -> Element {
    let (_, texts) = use_language();
    let currency = use_reporting_currency();
    let period = use_signal(this_month);
    let report = use_resource(move || {
        let period = period();
        let currency = currency();
        async move { api::spending_report(&period, currency).await }
    });
    rsx! {
        h1 { {texts.spending_report} }
        ReportingCurrencySwitch {}
        PeriodChoice { period }
        match &*report.read() {
            None => rsx! { p { {texts.loading} } },
            Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
            Some(Ok(report)) => rsx! { Report { report: report.clone() } },
        }
    }
}

/// Which kind of period, and which one: a month or a year stepped back and
/// forth, or a first and a last day chosen.
#[component]
fn PeriodChoice(period: Signal<ReportPeriod>) -> Element {
    let (_, texts) = use_language();
    let current = period();
    let first = ReportPeriod::month_of(&current.from()).unwrap_or_else(this_month);
    let year = match &first {
        ReportPeriod::Month { year, .. } | ReportPeriod::Year { year } => *year,
        ReportPeriod::Days { .. } => 0,
    };
    let kinds = [
        (
            texts.month,
            matches!(current, ReportPeriod::Month { .. }),
            first.clone(),
        ),
        (
            texts.year,
            matches!(current, ReportPeriod::Year { .. }),
            ReportPeriod::Year { year },
        ),
        (
            texts.days,
            matches!(current, ReportPeriod::Days { .. }),
            ReportPeriod::Days {
                from: current.from(),
                through: current.through(),
            },
        ),
    ];
    let label = match &current {
        ReportPeriod::Month { year, month } => {
            format!(
                "{} {year}",
                texts.months[usize::from(*month).saturating_sub(1) % 12]
            )
        }
        ReportPeriod::Year { year } => year.to_string(),
        ReportPeriod::Days { .. } => String::new(),
    };
    rsx! {
        div { class: "period",
            div { class: "period-kind", role: "group", aria_label: texts.kind_of_period,
                for (name, chosen, to) in kinds {
                    button {
                        r#type: "button",
                        aria_pressed: chosen,
                        onclick: move |_| {
                            if !chosen {
                                period.set(to.clone());
                            }
                        },
                        {name}
                    }
                }
            }
            match current.clone() {
                ReportPeriod::Days { from, through } => rsx! {
                    div { class: "days",
                        label {
                            "{texts.from_day} "
                            input {
                                r#type: "date",
                                value: "{from}",
                                max: "{through}",
                                onchange: {
                                    let through = through.clone();
                                    move |event: FormEvent| {
                                        let from = event.value();
                                        if !from.is_empty() && from <= through {
                                            period.set(ReportPeriod::Days { from, through: through.clone() });
                                        }
                                    }
                                },
                            }
                        }
                        label {
                            "{texts.through_day} "
                            input {
                                r#type: "date",
                                value: "{through}",
                                min: "{from}",
                                onchange: {
                                    let from = from.clone();
                                    move |event: FormEvent| {
                                        let through = event.value();
                                        if !through.is_empty() && from <= through {
                                            period.set(ReportPeriod::Days { from: from.clone(), through });
                                        }
                                    }
                                },
                            }
                        }
                    }
                },
                stepped => rsx! {
                    div { class: "step",
                        button {
                            r#type: "button",
                            aria_label: texts.previous,
                            onclick: {
                                let previous = stepped.previous();
                                move |_| period.set(previous.clone())
                            },
                            "‹"
                        }
                        span { class: "period-name", {label} }
                        button {
                            r#type: "button",
                            aria_label: texts.next,
                            onclick: {
                                let next = stepped.next();
                                move |_| period.set(next.clone())
                            },
                            "›"
                        }
                    }
                },
            }
        }
    }
}

/// The report's totals and its two sides, or that the period has nothing.
#[component]
fn Report(report: SpendingReport) -> Element {
    let (language, texts) = use_language();
    let code = report.currency.code();
    let money = move |amount: i64| language.format_money(amount, code);
    let (income, spending) = (report.total_income(), report.total_spending());
    let empty = report.income.is_empty()
        && report.spending.is_empty()
        && report.without_category_in == 0
        && report.without_category_out == 0;
    rsx! {
        if !report.missing.is_empty() {
            p { class: "missing-rate", role: "status",
                "{texts.without} {report.missing.join(\", \")}: {texts.rate_missing}."
            }
        }
        if report.proposed_transfers > 0 {
            p { class: "proposed-transfers",
                Link { to: Route::TransfersScreen {},
                    {(texts.proposed_transfers_left_out)(report.proposed_transfers)}
                }
            }
        }
        if empty {
            p { {texts.nothing_in_period} }
        } else {
            dl { class: "report-totals",
                div { dt { {texts.income} } dd { class: "amount", {money(income)} } }
                div { dt { {texts.spending} } dd { class: "amount", {money(spending)} } }
                div { class: "difference",
                    dt { {texts.income_less_spending} }
                    dd { class: "amount", {money(report.difference())} }
                }
            }
            Side {
                title: texts.income,
                class: "income",
                categories: report.income.clone(),
                without: report.without_category_in,
                whole: income,
                sign: 1,
                code: code.to_string(),
            }
            Side {
                title: texts.spending,
                class: "spending",
                categories: report.spending.clone(),
                without: report.without_category_out,
                whole: spending,
                sign: -1,
                code: code.to_string(),
            }
        }
    }
}

/// One side of the report: its categories and what is without one, each
/// shown as `sign` times its total, so spending shows what was spent, with
/// its share of `whole`.
#[component]
fn Side(
    title: &'static str,
    class: &'static str,
    categories: Vec<CategoryTotal>,
    without: i64,
    whole: i64,
    sign: i64,
    code: String,
) -> Element {
    let (_, texts) = use_language();
    rsx! {
        section { class: "report-side {class}",
            h2 { {title} }
            ul { class: "report-categories",
                for category in categories {
                    CategoryLine { key: "{category.id}", category, whole, sign, code: code.clone() }
                }
                if without != 0 {
                    li { class: "without-category",
                        Line {
                            name: texts.without_category.to_string(),
                            shown: sign * without,
                            whole,
                            code: code.clone(),
                        }
                    }
                }
            }
        }
    }
}

/// A category with its total and share; opened, its subcategories.
#[component]
fn CategoryLine(category: CategoryTotal, whole: i64, sign: i64, code: String) -> Element {
    let (language, texts) = use_language();
    // What is in the category itself, not in one of its subcategories.
    let own = category.total
        - category
            .subcategories
            .iter()
            .map(|sub| sub.total)
            .sum::<i64>();
    let line = rsx! {
        Line { name: category.name.clone(), shown: sign * category.total, whole, code: code.clone() }
        if category.proposed != 0 {
            span { class: "proposed",
                "{texts.of_it_proposed}: "
                {language.format_money(sign * category.proposed, &code)}
            }
        }
    };
    rsx! {
        li { class: "category",
            if category.subcategories.is_empty() {
                div { class: "leaf", {line} }
            } else {
                details {
                    summary { {line} }
                    ul {
                        for sub in category.subcategories.clone() {
                            CategoryLine { key: "{sub.id}", category: sub, whole, sign, code: code.clone() }
                        }
                        // So that the lines below add up to the category's.
                        if own != 0 {
                            li { class: "category",
                                div { class: "leaf",
                                    Line {
                                        name: format!("{} {}", category.name, texts.directly),
                                        shown: sign * own,
                                        whole,
                                        code: code.clone(),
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

/// A name, the amount shown and its share of `whole`.
#[component]
fn Line(name: String, shown: i64, whole: i64, code: String) -> Element {
    let (language, _) = use_language();
    rsx! {
        span { class: "line",
            span { class: "name", {name} }
            span { class: "share",
                if let Some(percent) = share(shown, whole) { "{percent} %" }
            }
            span { class: "amount", {language.format_money(shown, &code)} }
        }
    }
}

/// On the overview: what was spent this month so far, beside the monthly
/// average of the twelve full months before; a tap opens the report.
#[component]
pub fn SpendingThisMonth() -> Element {
    let (language, texts) = use_language();
    let currency = use_reporting_currency();
    let figures = use_resource(move || {
        let currency = currency();
        async move {
            let month = this_month();
            let this = api::spending_report(&month, currency).await?;
            let before = api::spending_report(&month.twelve_months_before(), currency).await?;
            Ok::<_, api::Failed>((this, before))
        }
    });
    rsx! {
        section { class: "this-month",
            h2 { {texts.spending_this_month} }
            match &*figures.read() {
                None => rsx! { p { {texts.loading} } },
                Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
                Some(Ok((this, before))) => {
                    let code = this.currency.code();
                    let average = (2 * before.total_spending() + 12) / 24;
                    let mut missing: Vec<String> = this.missing.iter().chain(&before.missing).cloned().collect();
                    missing.sort();
                    missing.dedup();
                    rsx! {
                        Link { class: "spent amount", to: Route::SpendingScreen {},
                            {language.format_money(this.total_spending(), code)}
                        }
                        p { class: "average",
                            "{texts.monthly_average}: "
                            span { class: "amount", {language.format_money(average, code)} }
                        }
                        if !missing.is_empty() {
                            p { class: "missing-rate", role: "status",
                                "{texts.without} {missing.join(\", \")}: {texts.rate_missing}."
                            }
                        }
                    }
                }
            }
        }
    }
}
