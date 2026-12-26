//! The report of income and spending per category (US-50): for a month, a
//! year or chosen days, in the reporting currency (US-53), opening on the
//! current month; and, on the overview (US-70), the spending this month
//! beside the monthly average of the twelve months before. Every total
//! opens the transactions behind it (US-51), whose categories are set
//! there; the trends of chosen categories (US-52) open them too.

use dioxus::prelude::*;
use my_money_types::{
    CategoryTotal, Direction, Guess, ReportLine, ReportPeriod, ReportTransactionsQuery,
    SpendingReport, share,
};

use crate::category::CategoryPicker;
use crate::split::SplitForm;
use crate::{ReportingCurrencySwitch, Route, api, use_language, use_reporting_currency};

/// A total of the report opened (US-51): what it is called, which total,
/// and the sign it is shown with, as on its line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Opened {
    name: String,
    query: ReportTransactionsQuery,
    sign: i64,
}

impl Opened {
    /// A category's total, or only its own with `own`.
    pub(crate) fn category(name: String, category: i64, own: bool, sign: i64) -> Opened {
        Opened {
            name,
            query: ReportTransactionsQuery {
                category: Some(category),
                own,
                ..Opened::blank()
            },
            sign,
        }
    }

    /// The money in or out without a category.
    fn without(name: String, direction: Direction, sign: i64) -> Opened {
        Opened {
            name,
            query: ReportTransactionsQuery {
                direction: Some(direction),
                ..Opened::blank()
            },
            sign,
        }
    }

    /// The days and currency are the report's, filled in when asked.
    fn blank() -> ReportTransactionsQuery {
        ReportTransactionsQuery {
            from: String::new(),
            through: String::new(),
            currency: Default::default(),
            category: None,
            own: false,
            direction: None,
        }
    }
}

/// Today on the device, `YYYY-MM-DD`: the owner's day, not the server's.
pub(crate) fn today() -> String {
    let now = js_sys::Date::new_0();
    format!(
        "{:04}-{:02}-{:02}",
        now.get_full_year(),
        now.get_month() + 1,
        now.get_date()
    )
}

/// The current month on the device.
pub(crate) fn this_month() -> ReportPeriod {
    ReportPeriod::month_of(&today()).unwrap_or(ReportPeriod::Year { year: 2025 })
}

/// The report's screen, in the menu: opens on the current month.
#[component]
pub fn SpendingScreen() -> Element {
    let (_, texts) = use_language();
    let currency = use_reporting_currency();
    let period = use_signal(this_month);
    let opened = use_signal(|| None::<Opened>);
    let mut report = use_resource(move || {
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
            Some(Ok(report)) => rsx! { Report { report: report.clone(), opened } },
        }
        // Outside the report, so that it stays open while the report is
        // read again.
        if opened.read().is_some() {
            Behind { opened, period, changed: move |_| report.restart() }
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

/// The report's totals and its two sides, or that the period has nothing;
/// while a total is `opened`, its transactions stand in for the sides.
#[component]
fn Report(report: SpendingReport, opened: Signal<Option<Opened>>) -> Element {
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
        if empty && opened.read().is_none() {
            p { {texts.nothing_in_period} }
        } else if !empty {
            dl { class: "report-totals",
                div { dt { {texts.income} } dd { class: "amount", {money(income)} } }
                div { dt { {texts.spending} } dd { class: "amount", {money(spending)} } }
                div { class: "difference",
                    dt { {texts.income_less_spending} }
                    dd { class: "amount", {money(report.difference())} }
                }
            }
        }
        if !empty && opened.read().is_none() {
            Side {
                title: texts.income,
                class: "income",
                categories: report.income.clone(),
                without: report.without_category_in,
                whole: income,
                sign: 1,
                code: code.to_string(),
                opened,
            }
            Side {
                title: texts.spending,
                class: "spending",
                categories: report.spending.clone(),
                without: report.without_category_out,
                whole: spending,
                sign: -1,
                code: code.to_string(),
                opened,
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
    opened: Signal<Option<Opened>>,
) -> Element {
    let (_, texts) = use_language();
    let direction = if sign > 0 {
        Direction::In
    } else {
        Direction::Out
    };
    rsx! {
        section { class: "report-side {class}",
            h2 { {title} }
            ul { class: "report-categories",
                for category in categories {
                    CategoryLine { key: "{category.id}", category, whole, sign, code: code.clone(), opened }
                }
                if without != 0 {
                    li { class: "without-category",
                        Line {
                            name: texts.without_category.to_string(),
                            shown: sign * without,
                            whole,
                            code: code.clone(),
                            opens: Opened::without(texts.without_category.to_string(), direction, sign),
                            opened,
                        }
                    }
                }
            }
        }
    }
}

/// A category with its total and share; opened, its subcategories.
#[component]
fn CategoryLine(
    category: CategoryTotal,
    whole: i64,
    sign: i64,
    code: String,
    opened: Signal<Option<Opened>>,
) -> Element {
    let (language, texts) = use_language();
    // What is in the category itself, not in one of its subcategories.
    let own = category.total
        - category
            .subcategories
            .iter()
            .map(|sub| sub.total)
            .sum::<i64>();
    let line = rsx! {
        Line {
            name: category.name.clone(),
            shown: sign * category.total,
            whole,
            code: code.clone(),
            opens: Opened::category(category.name.clone(), category.id, false, sign),
            opened,
        }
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
                            CategoryLine { key: "{sub.id}", category: sub, whole, sign, code: code.clone(), opened }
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
                                        opens: Opened::category(
                                            format!("{} {}", category.name, texts.directly),
                                            category.id,
                                            true,
                                            sign,
                                        ),
                                        opened,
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

/// A name, the amount shown and its share of `whole`; the amount `opens`
/// the transactions behind it.
#[component]
fn Line(
    name: String,
    shown: i64,
    whole: i64,
    code: String,
    opens: Opened,
    opened: Signal<Option<Opened>>,
) -> Element {
    let (language, texts) = use_language();
    let label = (texts.transactions_of)(&name);
    rsx! {
        span { class: "line",
            span { class: "name", {name} }
            span { class: "share",
                if let Some(percent) = share(shown, whole) { "{percent} %" }
            }
            button {
                r#type: "button",
                class: "amount",
                title: "{label}",
                aria_label: "{label}",
                // Not the subcategories' opening or closing, in a summary.
                onclick: move |event| {
                    event.prevent_default();
                    event.stop_propagation();
                    opened.set(Some(opens.clone()));
                },
                {language.format_money(shown, &code)}
            }
        }
    }
}

/// The transactions behind the total `opened`, over the days of `period`,
/// in the reporting currency; their categories set right there, after
/// which `changed` is called, so the report follows.
#[component]
pub(crate) fn Behind(
    opened: Signal<Option<Opened>>,
    period: Signal<ReportPeriod>,
    changed: EventHandler,
) -> Element {
    let (language, texts) = use_language();
    let currency = use_reporting_currency();
    let mut list = use_resource(move || {
        let (opened, period, currency) = (opened(), period(), currency());
        async move {
            match opened {
                Some(opened) => api::report_transactions(&period, currency, opened.query)
                    .await
                    .map(Some),
                None => Ok(None),
            }
        }
    });
    // The line whose category, or split, is being changed.
    let mut picking = use_signal(|| None::<usize>);
    let mut splitting = use_signal(|| None::<usize>);
    let Some(shown) = opened() else {
        return rsx! {};
    };
    let done = move |set: bool| {
        picking.set(None);
        splitting.set(None);
        if set {
            list.restart();
            changed.call(());
        }
    };
    rsx! {
        section { class: "report-transactions",
            div { class: "heading",
                h2 { {(texts.transactions_of)(&shown.name)} }
                button { r#type: "button", class: "back", onclick: move |_| opened.set(None), {texts.back_to_report} }
            }
            match &*list.read() {
                None => rsx! { p { {texts.loading} } },
                Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
                Some(Ok(None)) => rsx! {},
                Some(Ok(Some(behind))) => {
                    let code = behind.currency.code();
                    rsx! {
                        p { class: "behind-total",
                            "{texts.total}: "
                            span { class: "amount", {language.format_money(shown.sign * behind.total, code)} }
                        }
                        if !behind.missing.is_empty() {
                            p { class: "missing-rate", role: "status",
                                "{texts.without} {behind.missing.join(\", \")}: {texts.rate_missing}."
                            }
                        }
                        if behind.lines.is_empty() {
                            p { {texts.no_transactions} }
                        }
                        ol { class: "report-lines",
                            for (at, line) in behind.lines.iter().cloned().enumerate() {
                                TransactionLine {
                                    key: "{at}-{line.row_id}",
                                    line,
                                    code: code.to_string(),
                                    sign: shown.sign,
                                    picking: picking() == Some(at),
                                    splitting: splitting() == Some(at),
                                    onpick: move |pick: bool| {
                                        splitting.set(None);
                                        picking.set(pick.then_some(at));
                                    },
                                    onsplitting: move |split: bool| {
                                        picking.set(None);
                                        splitting.set(split.then_some(at));
                                    },
                                    done,
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A transaction behind a total, or a part of it, leading to its row on
/// its account, its amounts shown as `sign` times them, as its total is;
/// its category, or its split, is the control that changes it (US-41,
/// US-42). `done` says whether it was changed.
#[component]
fn TransactionLine(
    line: ReportLine,
    /// The reporting currency's.
    code: String,
    /// So that spending shows what was spent, as on the report.
    sign: i64,
    picking: bool,
    splitting: bool,
    onpick: EventHandler<bool>,
    onsplitting: EventHandler<bool>,
    done: EventHandler<bool>,
) -> Element {
    let (language, texts) = use_language();
    let row_id = line.row_id;
    let split = line.splits.len() > 1;
    let named = rsx! {
        match &line.category {
            Some(name) => rsx! { {name.clone()} },
            None => rsx! { span { class: "choose", {texts.choose_category} } },
        }
        if let Some(guess) = line.category_guess {
            span { class: "origin",
                match guess {
                    Guess::Automatic => " · {texts.automatic}",
                    Guess::Proposed => " · {texts.proposed}",
                }
            }
        }
        if split {
            span { class: "origin", " · {line.splits.len()} {texts.parts}" }
        }
    };
    let payee = line.payee.clone().unwrap_or_else(|| {
        line.statement_text
            .as_deref()
            .unwrap_or_default()
            .lines()
            .collect::<Vec<_>>()
            .join(" · ")
    });
    rsx! {
        li {
            Link { class: "to-row", to: Route::AccountScreen { id: line.account_id, at: row_id.to_string() },
                span { class: "date", {language.format_date(&line.date)} }
                span { class: "account", {line.account_name.clone()} }
                span { class: "payee", {payee} }
                span { class: "amount", {language.format_money(sign * line.amount, &line.currency)} }
                span { class: if line.currency == code { "converted amount same" } else { "converted amount" },
                    match line.converted {
                        Some(converted) => language.format_money(sign * converted, &code),
                        None => "–".to_string(),
                    }
                }
            }
            if line.may.category {
                button {
                    r#type: "button",
                    class: "category",
                    title: texts.change_category,
                    "aria-expanded": if picking { "true" } else { "false" },
                    onclick: move |_| onpick.call(!picking),
                    {named}
                }
            } else if line.may.split && split {
                button {
                    r#type: "button",
                    class: "category",
                    title: texts.change_split,
                    "aria-expanded": if splitting { "true" } else { "false" },
                    onclick: move |_| onsplitting.call(!splitting),
                    {named}
                }
            } else {
                span { class: "category", {named} }
            }
            if picking {
                CategoryPicker {
                    row_id,
                    done: move |set: Option<(i64, String)>| done.call(set.is_some()),
                    onsplit: line.may.split.then_some(EventHandler::new(move |_| onsplitting.call(true))),
                }
            }
            if splitting {
                SplitForm {
                    row_id,
                    amount: line.transaction_amount,
                    currency: line.currency.clone(),
                    splits: line.splits.clone(),
                    done: move |changed: Option<crate::split::Split>| done.call(changed.is_some()),
                }
            }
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
