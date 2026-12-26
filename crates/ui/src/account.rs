//! An account's transactions (US-16): one list, newest first, that loads
//! more as it is scrolled; a month or a year to jump to; a search within the
//! account; each transaction's details on a tap, if they show more than its
//! line (US-73), which on a wider screen shows more (US-74). Its number and
//! IBAN are corrected here (US-22).

use dioxus::prelude::*;
use my_money_types::{
    AccountName, AccountNumber, AccountSummary, Categorized, Closing, Facts, Guess, Language, Line,
    NameProblem, NumberProblem, TransactionQuery, TransactionRow, WithoutStatements,
};

use crate::category::CategoryPicker;
use crate::flagged::AccountFlags;
use crate::split::{Split, SplitForm};
use crate::texts::Texts;
use crate::transfers::LegLine;
use crate::{Route, api, use_language, use_line};

#[component]
pub fn AccountScreen(id: i64, at: String) -> Element {
    // A new account, or a new row to start at, is a new list: a key starts
    // the list afresh, and Dioxus heeds keys only in a list of siblings.
    let list = format!("{id}-{at}");
    rsx! {
        for list in [list] {
            Transactions { key: "{list}", id, at: at.parse::<i64>().ok() }
        }
    }
}

/// Where the list starts.
#[derive(Clone, Debug, PartialEq)]
enum Start {
    Newest,
    /// At this row, which a transfer on another account led to.
    At(i64),
    /// At the end of this day: a chosen month's or year's last.
    Until(String),
}

#[component]
fn Transactions(id: i64, at: Option<i64>) -> Element {
    let (language, texts) = use_language();
    let mut start = use_signal(|| at.map_or(Start::Newest, Start::At));
    let mut search = use_signal(String::new);
    // Only the automatic categories (US-40).
    let mut automatic = use_signal(|| false);
    let mut year = use_signal(|| None::<i32>);
    let mut month = use_signal(|| None::<u32>);

    let mut account = use_signal(|| None::<(AccountSummary, Vec<i32>, Vec<AccountName>)>);
    let mut rows = use_signal(Vec::<TransactionRow>::new);
    let mut more = use_signal(|| false);
    let mut loading = use_signal(|| true);
    let mut failed = use_signal(|| false);
    let mut open = use_signal(|| None::<i64>);
    // The row whose category is being chosen (US-41).
    let mut picking = use_signal(|| None::<i64>);
    // The row whose split is being changed (US-42).
    let mut splitting = use_signal(|| None::<i64>);
    let mut editing_number = use_signal(|| false);
    let mut editing_name = use_signal(|| false);
    // Only the answer to the latest request counts: typing a search sends
    // one per letter.
    let mut generation = use_signal(|| 0_u32);

    let mut load = move |load: Load| {
        let query = move |before: Option<i64>| TransactionQuery {
            before,
            at: match &*start.peek() {
                Start::At(row) if before.is_none() => Some(*row),
                _ => None,
            },
            until: match &*start.peek() {
                Start::Until(day) => Some(day.clone()),
                _ => None,
            },
            search: Some(search.peek().trim().to_string()).filter(|s| !s.is_empty()),
            automatic: *automatic.peek(),
        };
        let (mut before, shown) = match load {
            Load::Start => (None, 0),
            Load::More => (rows.peek().last().map(|row| row.id), 0),
            Load::Again => (None, rows.peek().len()),
        };
        let this = *generation.peek() + 1;
        generation.set(this);
        loading.set(true);
        spawn(async move {
            // Page after page, until as many rows as were shown are there
            // again.
            let mut loaded = Vec::new();
            let answer = loop {
                let answer = api::transactions(id, &query(before)).await;
                if *generation.peek() != this {
                    return;
                }
                match answer {
                    Ok(page) if page.more && loaded.len() + page.rows.len() < shown => {
                        before = page.rows.last().map(|row| row.id);
                        loaded.extend(page.rows);
                    }
                    answer => break answer,
                }
            };
            loading.set(false);
            match answer {
                Ok(page) => {
                    failed.set(false);
                    account.set(Some((page.account, page.years, page.depots)));
                    loaded.extend(page.rows);
                    if load == Load::More {
                        rows.write().extend(loaded);
                    } else {
                        rows.set(loaded);
                    }
                    more.set(page.more);
                }
                Err(_) => failed.set(true),
            }
        });
    };
    // From the start whenever where it starts or what it searches changes.
    use_effect(move || {
        start.read();
        search.read();
        automatic.read();
        load(Load::Start);
    });

    let mut jump = move |year: Option<i32>, month: Option<u32>| {
        start.set(match year {
            None => Start::Newest,
            Some(year) => Start::Until(last_day(year, month)),
        });
    };

    let (currency, years) = account
        .read()
        .as_ref()
        .map(|(summary, years, _)| (summary.currency.clone(), years.clone()))
        .unwrap_or_default();
    rsx! {
        if let Some((summary, _, depots)) = &*account.read() {
            h1 { {summary.name.clone()} }
            if editing_name() {
                NameForm {
                    account: summary.clone(),
                    done: move |saved: bool| {
                        editing_name.set(false);
                        if saved {
                            load(Load::Again);
                        }
                    },
                }
            } else {
                p { class: "rename-account",
                    button { r#type: "button", onclick: move |_| editing_name.set(true), {texts.rename} }
                }
            }
            p { class: "account-balance",
                "{texts.balance}: "
                span { class: "amount", {language.format_money(summary.balance, &summary.currency)} }
            }
            // Said when both are missing too: its statements are refused
            // until they come with a conversion (US-18).
            match (&summary.number, &summary.iban) {
                (None, None) => rsx! { p { class: "account-number", {texts.no_account_number} } },
                (number, iban) => rsx! {
                    if let Some(number) = number {
                        p { class: "account-number", "{texts.account_number}: {number}" }
                    }
                    if let Some(iban) = iban {
                        p { class: "account-iban", "IBAN: {my_money_types::iban_in_groups(iban)}" }
                    }
                },
            }
            if editing_number() {
                NumberForm {
                    account: summary.clone(),
                    done: move |saved: bool| {
                        editing_number.set(false);
                        if saved {
                            load(Load::Again);
                        }
                    },
                }
            } else {
                p { class: "change-number",
                    button { r#type: "button", onclick: move |_| editing_number.set(true), {texts.change_number} }
                }
            }
            if !depots.is_empty() {
                DepotChoiceForm {
                    account: summary.clone(),
                    depots: depots.clone(),
                    changed: move |_| load(Load::Again),
                }
            }
            WithoutStatementsForm {
                account: summary.clone(),
                changed: move |_| load(Load::Again),
            }
            p { class: "account-archive",
                Link { to: Route::ArchiveScreen { account: summary.id.to_string() }, {texts.documents_in_archive} }
            }
            // Its statements failing a check (US-34).
            AccountFlags { account: summary.id }
        }
        div { class: "tools",
            label { class: "search",
                span { {texts.search_label} }
                input {
                    r#type: "search",
                    placeholder: texts.search,
                    value: "{search}",
                    oninput: move |event| search.set(event.value()),
                }
            }
            label { class: "only-automatic",
                input {
                    r#type: "checkbox",
                    checked: automatic(),
                    onchange: move |event| automatic.set(event.checked()),
                }
                span { {texts.only_automatic} }
            }
            label { class: "jump",
                span { {texts.jump_to} }
                select {
                    "aria-label": texts.year,
                    onchange: move |event| {
                        let chosen = event.value().parse::<i32>().ok();
                        year.set(chosen);
                        jump(chosen, *month.peek());
                    },
                    option { value: "", selected: year().is_none(), {texts.newest} }
                    for y in years {
                        option { value: "{y}", selected: year() == Some(y), "{y}" }
                    }
                }
                select {
                    "aria-label": texts.month,
                    disabled: year().is_none(),
                    onchange: move |event| {
                        let chosen = event.value().parse::<u32>().ok();
                        month.set(chosen);
                        jump(*year.peek(), chosen);
                    },
                    option { value: "", selected: month().is_none(), {texts.whole_year} }
                    for (number, name) in (1..).zip(texts.months) {
                        option { value: "{number}", selected: month() == Some(number), {name} }
                    }
                }
            }
        }
        if failed() {
            p { role: "alert", {texts.failed} }
        }
        ol { class: "transactions",
            for row in rows.read().iter().cloned() {
                Row {
                    key: "{row.id}",
                    currency: currency.clone(),
                    open: open() == Some(row.id),
                    chosen: at == Some(row.id),
                    ontoggle: move |id: i64| open.set(if open() == Some(id) { None } else { Some(id) }),
                    picking: picking() == Some(row.id),
                    onpick: move |id: Option<i64>| picking.set(id),
                    // What the owner changed may change other rows too
                    // (ADR-0010): those shown are loaded again.
                    oncategory: move |_| {
                        picking.set(None);
                        load(Load::Again);
                    },
                    splitting: splitting() == Some(row.id),
                    onsplitting: move |id: Option<i64>| {
                        picking.set(None);
                        splitting.set(id);
                    },
                    onsplit: move |_| {
                        splitting.set(None);
                        load(Load::Again);
                    },
                    onchanged: move |_| {
                        open.set(None);
                        load(Load::Again);
                    },
                    onpayee: move |_| load(Load::Again),
                    row,
                }
            }
        }
        if loading() {
            p { class: "loading", {texts.loading} }
        } else if rows.read().is_empty() && !failed() {
            p { if search.read().trim().is_empty() && !automatic() { {texts.no_transactions} } else { {texts.nothing_found} } }
        }
        if more() && !loading() {
            // Loads the next page as soon as the list's end comes into view;
            // the button is there for when that does not happen.
            div {
                class: "more",
                onvisible: move |event| {
                    if event.is_intersecting().unwrap_or(false) && more() && !loading() {
                        load(Load::More);
                    }
                },
                button { onclick: move |_| load(Load::More), {texts.load_more} }
            }
        }
    }
}

/// Whether the account's statements are imported (US-80); the day it was
/// closed, which closes it (US-82); for one whose statements are not, once
/// closed, its result, with the category of all results. `changed` once
/// the owner changed any.
#[component]
fn WithoutStatementsForm(account: AccountSummary, changed: EventHandler<()>) -> Element {
    let (language, texts) = use_language();
    let mut failed = use_signal(|| false);
    let id = account.id;
    let tree = use_resource(api::category_tree);
    let mark = move |marked: WithoutStatements| {
        spawn(async move {
            let saved = api::mark_without_statements(id, &marked).await.is_ok();
            failed.set(!saved);
            if saved {
                changed.call(());
            }
        });
    };
    let close = move |closing: Closing| {
        spawn(async move {
            let saved = api::close_account(id, &closing).await.is_ok();
            failed.set(!saved);
            if saved {
                changed.call(());
            }
        });
    };
    let closing_date = account.closing_date.clone();
    rsx! {
        div { class: "without-statements",
            label {
                input {
                    r#type: "checkbox",
                    checked: account.without_statements,
                    onchange: move |event| mark(WithoutStatements { without: event.checked() }),
                }
                span { {texts.without_statements} }
            }
            if account.without_statements {
                p { class: "explained", {texts.without_statements_explained} }
            }
            label { class: "closing-date",
                span { {texts.closing_date} }
                input {
                    r#type: "date",
                    value: closing_date.clone().unwrap_or_default(),
                    onchange: move |event| {
                        let day = event.value();
                        close(Closing {
                            closing_date: Some(day).filter(|day| !day.is_empty()),
                        })
                    },
                }
                if account.without_statements && account.closed {
                    span { class: "explained", {texts.closing_date_explained} }
                }
            }
            if let Some(result) = &account.result {
                p { class: "account-result",
                    "{texts.result}: {language.format_date(&result.date)} "
                    span { class: "amount", {language.format_money(result.amount, &account.currency)} }
                }
                label { class: "result-category",
                    span { {texts.result_category} }
                    select {
                        onchange: move |event| {
                            if let Ok(category) = event.value().parse::<i64>() {
                                spawn(async move {
                                    let saved = api::choose_result_category(category).await.is_ok();
                                    failed.set(!saved);
                                    if saved {
                                        changed.call(());
                                    }
                                });
                            }
                        },
                        option { value: "", selected: result.category.is_none(), {texts.choose_result_category} }
                        if let Some(Ok(tree)) = &*tree.read() {
                            for (_, node) in tree.categories.walk(language) {
                                option {
                                    value: "{node.id}",
                                    selected: result.category.as_ref().is_some_and(|c| c.id == node.id),
                                    {tree.categories.path(node.id, language)}
                                }
                            }
                        }
                    }
                }
            }
            if failed() {
                p { role: "alert", {texts.not_saved} }
            }
        }
    }
}

/// Renaming the account (US-92), filled in with its name; `done` says
/// whether it was saved.
#[component]
fn NameForm(account: AccountSummary, done: EventHandler<bool>) -> Element {
    let (_, texts) = use_language();
    let id = account.id;
    let mut name = use_signal(|| account.name.clone());
    let mut failed = use_signal(|| None::<&'static str>);
    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        match api::rename_account(id, &name()).await {
            Ok(()) => done.call(true),
            Err(Some(NameProblem::Taken)) => failed.set(Some(texts.name_taken)),
            Err(Some(NameProblem::Empty)) => failed.set(Some(texts.name_empty)),
            Err(None) => failed.set(Some(texts.not_saved)),
        }
    };
    rsx! {
        form { class: "filing account-name-form", onsubmit: submit,
            label {
                {texts.account_name}
                input {
                    aria_label: texts.account_name,
                    r#type: "text",
                    required: true,
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
            if let Some(message) = failed() {
                p { role: "alert", {message} }
            }
            div { class: "buttons",
                button { r#type: "submit", {texts.save} }
                button { r#type: "button", onclick: move |_| done.call(false), {texts.cancel} }
            }
        }
    }
}

/// The depot whose cash account the account is (US-92, ADR-0013), chosen
/// among the ledger's depots, or none: saved as soon as it is chosen.
#[component]
fn DepotChoiceForm(
    account: AccountSummary,
    depots: Vec<AccountName>,
    changed: EventHandler<()>,
) -> Element {
    let (_, texts) = use_language();
    let id = account.id;
    let mut failed = use_signal(|| false);
    let choose = move |event: FormEvent| async move {
        let depot = event.value().parse::<i64>().ok();
        match api::choose_depot(id, depot).await {
            Ok(()) => {
                failed.set(false);
                changed.call(());
            }
            Err(_) => failed.set(true),
        }
    };
    rsx! {
        p { class: "account-depot",
            label {
                "{texts.depot_of_account}: "
                select { aria_label: texts.depot_of_account, onchange: choose,
                    option { value: "", selected: account.depot.is_none(), {texts.no_depot} }
                    for depot in depots.iter() {
                        option {
                            value: "{depot.id}",
                            selected: account.depot == Some(depot.id),
                            {depot.name.clone()}
                        }
                    }
                }
            }
        }
        if failed() {
            p { role: "alert", {texts.not_saved} }
        }
    }
}

/// Correcting the account's number and IBAN, filled in with them; `done`
/// says whether they were saved.
#[component]
fn NumberForm(account: AccountSummary, done: EventHandler<bool>) -> Element {
    let (_, texts) = use_language();
    let id = account.id;
    let mut number = use_signal(|| account.number.clone().unwrap_or_default());
    let mut iban = use_signal(|| account.iban.clone().unwrap_or_default());
    let mut failed = use_signal(|| None::<String>);
    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        let corrected = AccountNumber {
            number: Some(number()),
            iban: Some(iban()),
        };
        match api::correct_number(id, &corrected).await {
            Ok(()) => done.call(true),
            Err(Some(NumberProblem::Taken { account })) => {
                failed.set(Some((texts.number_taken)(&account)));
            }
            Err(None) => failed.set(Some(texts.not_saved.to_string())),
        }
    };
    rsx! {
        form { class: "filing account-number-form", onsubmit: submit,
            p { {texts.number_explained} }
            label {
                {texts.account_number}
                input {
                    aria_label: texts.account_number,
                    r#type: "text",
                    value: "{number}",
                    oninput: move |event| number.set(event.value()),
                }
            }
            label {
                "IBAN"
                input {
                    aria_label: "IBAN",
                    r#type: "text",
                    value: "{iban}",
                    oninput: move |event| iban.set(event.value()),
                }
            }
            if let Some(message) = failed() {
                p { role: "alert", {message} }
            }
            div { class: "buttons",
                button { r#type: "submit", {texts.save} }
                button { r#type: "button", onclick: move |_| done.call(false), {texts.cancel} }
            }
        }
    }
}

/// The last day of `month` in `year`, or of the whole year: `YYYY-MM-DD`.
fn last_day(year: i32, month: Option<u32>) -> String {
    let Some(month) = month else {
        return format!("{year:04}-12-31");
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let day = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    format!("{year:04}-{month:02}-{day:02}")
}

#[component]
fn Row(
    row: TransactionRow,
    /// The account's: a transfer in another one shows the other amount.
    currency: String,
    open: bool,
    chosen: bool,
    ontoggle: EventHandler<i64>,
    /// The row's payee set by hand, with the row's id.
    onpayee: EventHandler<(i64, String)>,
    /// Whether its category is being chosen (US-41).
    picking: bool,
    /// The row whose category to choose, `None` to stop choosing.
    onpick: EventHandler<Option<i64>>,
    /// The row's category set by the owner, its id and name, with the
    /// row's id.
    oncategory: EventHandler<(i64, (i64, String))>,
    /// Whether its split is being changed (US-42).
    splitting: bool,
    /// The row whose split to change, `None` to stop.
    onsplitting: EventHandler<Option<i64>>,
    /// The row's split as changed, with the row's id.
    onsplit: EventHandler<(i64, Split)>,
    /// A transfer made or undone (US-47): other rows change too.
    onchanged: EventHandler<()>,
) -> Element {
    let (language, texts) = use_language();
    let line = use_line();
    let id = row.id;
    // Only a transaction with more to show opens, and carries a sign (in
    // the style sheet) that it does.
    let opens = !row.details(&currency, line).is_empty();
    let open = open && opens;
    let mut class = String::from("row");
    if open {
        class.push_str(" open");
    }
    if chosen {
        class.push_str(" chosen");
    }
    rsx! {
        li { class,
            div {
                class: if opens { "line opens" } else { "line" },
                role: if opens { "button" },
                tabindex: if opens { "0" },
                "aria-expanded": if opens { if open { "true" } else { "false" } },
                onclick: move |_| {
                    if opens {
                        ontoggle.call(id);
                    }
                },
                onkeydown: move |event| {
                    if opens && event.key() == Key::Enter {
                        ontoggle.call(id);
                    }
                },
                span { class: "date", {language.format_date(&row.date)} }
                // Without a payee (US-35), the phone's line names the
                // transaction by its statement text; the wider line has a
                // column of its own for that.
                span { class: "payee",
                    match (&row.payee, line) {
                        (Some(payee), _) => payee.clone(),
                        (None, Line::Narrow) => one_line(row.statement_text.as_deref()),
                        (None, Line::Wide) => String::new(),
                    }
                    // Who is behind it the text does not say (US-36).
                    if row.payee_intermediary {
                        span { class: "intermediary", title: texts.intermediary_explained, " · {texts.intermediary}" }
                    }
                    // The security a buy, a sale or a distribution is of
                    // (US-82).
                    if let Some(trade) = &row.trade {
                        span { class: "trade", " · {texts.trade(language, trade)}" }
                    }
                }
                if line == Line::Wide {
                    span { class: "text", {one_line(row.statement_text_of_its_own())} }
                }
                span { class: "amount", {language.format_decimal(row.amount, 2)} }
                // The category is what sets it (US-41), on any transaction
                // that may have one, as the server says.
                if row.may.category {
                    button {
                        r#type: "button",
                        class: "category",
                        title: texts.change_category,
                        "aria-expanded": if picking { "true" } else { "false" },
                        onclick: move |event| {
                            event.stop_propagation();
                            onpick.call(if picking { None } else { Some(id) });
                        },
                        onkeydown: move |event| event.stop_propagation(),
                        if row.category == Categorized::None && row.transfer_to.is_none() {
                            span { class: "choose", {texts.choose_category} }
                        } else {
                            {category(&row, line, texts)}
                        }
                    }
                } else {
                    span { class: "category", {category(&row, line, texts)} }
                }
                span { class: "balance", {language.format_decimal(row.balance, 2)} }
                // Derived from another account's statement (US-80).
                if row.derived {
                    span { class: "derived", title: texts.derived_explained, "{texts.derived}" }
                }
                // Its statement does not add up (US-34).
                if row.possibly_changing {
                    span { class: "possibly-changing", title: texts.possibly_changing_explained, "⚠ {texts.possibly_changing}" }
                }
            }
            if picking {
                CategoryPicker {
                    row_id: id,
                    done: move |set: Option<(i64, String)>| match set {
                        Some(set) => oncategory.call((id, set)),
                        None => onpick.call(None),
                    },
                    onsplit: move |_| onsplitting.call(Some(id)),
                }
            }
            if splitting {
                SplitForm {
                    row_id: id,
                    amount: row.amount,
                    currency: currency.clone(),
                    splits: row.splits.clone(),
                    done: move |split: Option<Split>| match split {
                        Some(split) => onsplit.call((id, split)),
                        None => onsplitting.call(None),
                    },
                }
            }
            if open {
                Details { row: row.clone(), currency, line, language, onpayee, onsplitting, onchanged }
            }
        }
    }
}

/// A statement text of several lines on one line.
fn one_line(text: Option<&str>) -> String {
    text.unwrap_or_default()
        .lines()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The row's category; for a split the number of its parts, on a wide line
/// their categories; for a transfer the other account, leading to the same
/// transfer there. A category taken over from KMyMoney, set automatically
/// (US-38) or proposed (US-39), is marked as such, and so is a transfer the
/// app matched (US-44).
fn category(row: &TransactionRow, line: Line, texts: &Texts) -> Element {
    let named = named_category(row, line, texts);
    if row.category_from_kmymoney {
        rsx! {
            {named}
            span { class: "origin", " · {texts.from_kmymoney}" }
        }
    } else if let Some(guess) = row.category_guess {
        let (mark, explained) = guessed(guess, texts);
        rsx! {
            {named}
            span { class: "origin {guess_class(guess)}", title: explained, " · {mark}" }
        }
    } else {
        named
    }
}

/// A category the app came to, in the details: its mark, and why.
fn guessed_category(category: &str, guess: Guess, texts: &Texts) -> Element {
    let (mark, explained) = guessed(guess, texts);
    rsx! {
        dt { {texts.category} }
        dd { class: "guessed-category {guess_class(guess)}",
            "{category} · {mark}"
            br {}
            span { class: "explained", {explained} }
        }
    }
}

/// The mark of a category the app came to, and why it did.
fn guessed(guess: Guess, texts: &Texts) -> (&'static str, &'static str) {
    match guess {
        Guess::Automatic => (texts.automatic, texts.automatic_explained),
        Guess::Proposed => (texts.proposed, texts.proposed_explained),
    }
}

fn guess_class(guess: Guess) -> &'static str {
    match guess {
        Guess::Automatic => "automatic",
        Guess::Proposed => "proposed",
    }
}

fn named_category(row: &TransactionRow, line: Line, texts: &Texts) -> Element {
    match (&row.category, &row.transfer) {
        (Categorized::One { name }, _) => rsx! { {name.clone()} },
        (Categorized::Split { .. }, _) if line == Line::Wide => {
            let names: Vec<&str> = row
                .splits
                .iter()
                .map(|split| split.category.as_str())
                .collect();
            rsx! { {names.join(", ")} }
        }
        (Categorized::Split { parts }, _) => rsx! { "{parts} {texts.parts}" },
        (Categorized::None, Some(other)) => rsx! {
            Link {
                class: "transfer",
                to: Route::AccountScreen { id: other.account_id, at: other.row_id.to_string() },
                "⇄ {other.account_name}"
            }
            // Matched by the app (US-44).
            if other.automatic {
                span {
                    class: "origin automatic",
                    title: texts.automatic_transfer_explained,
                    " · {texts.automatic}"
                }
            }
        },
        // Its other leg not matched yet (US-47).
        (Categorized::None, None) => match &row.transfer_to {
            Some(to) => rsx! {
                span { class: "transfer", "⇄ {to.name}" }
                span { class: "origin", " · {texts.other_leg_missing}" }
            },
            None => rsx! {},
        },
    }
}

/// What a statement prints of a transaction besides (US-23), each with its
/// label, where present.
fn facts_shown(
    facts: &Facts,
    currency: &str,
    language: Language,
    texts: &Texts,
) -> Vec<(&'static str, String)> {
    let mut shown = Vec::new();
    let date = |date: &Option<String>| date.as_deref().map(|date| language.format_date(date));
    if let Some(date) = date(&facts.date_of_use) {
        shown.push((texts.date_of_use, date));
    }
    if let Some(date) = date(&facts.value_date) {
        shown.push((texts.value_date, date));
    }
    if let Some(original) = &facts.original {
        shown.push((
            texts.original_amount,
            language.format_money(original.amount, &original.currency),
        ));
    }
    if let Some(rate) = facts.exchange_rate.as_deref() {
        shown.push((texts.exchange_rate, decimal(rate, language)));
    }
    if let Some(fee) = facts.card_fee {
        shown.push((texts.card_fee, language.format_money(fee, currency)));
    }
    for (label, value) in [
        (texts.other_party, &facts.other_party),
        (texts.transaction_kind, &facts.kind),
        (texts.bank_category, &facts.bank_category),
        ("IBAN", &facts.iban),
        ("BIC", &facts.bic),
        (texts.reference, &facts.reference),
        (texts.archive_reference, &facts.archive_reference),
    ] {
        if let Some(value) = value {
            shown.push((label, value.clone()));
        }
    }
    shown
}

/// A decimal number with a point, "12.1454", as the language writes it.
fn decimal(number: &str, language: Language) -> String {
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    match format!("{whole}{fraction}").parse::<i64>() {
        Ok(units) => language.format_decimal(units, fraction.len() as u32),
        Err(_) => number.to_string(),
    }
}

#[component]
fn Details(
    row: TransactionRow,
    currency: String,
    line: Line,
    language: Language,
    onpayee: EventHandler<(i64, String)>,
    /// Starts changing the row's split (US-42), with its id.
    onsplitting: EventHandler<Option<i64>>,
    /// A transfer made or undone (US-47).
    onchanged: EventHandler<()>,
) -> Element {
    let texts = crate::texts::texts(language);
    let details = row.details(&currency, line);
    let mut choosing = use_signal(|| false);
    let mut joining = use_signal(|| false);
    let mut failed = use_signal(|| false);
    let id = row.id;
    rsx! {
        dl { class: "details",
            if details.possibly_changing {
                dt { class: "possibly-changing", "⚠ {texts.possibly_changing}" }
                dd { class: "possibly-changing", {texts.possibly_changing_explained} }
            }
            if let Some(text) = details.statement_text {
                dt { {texts.statement_text} }
                dd { class: "statement-text", {text} }
            }
            if let Some((category, guess)) = details.guessed_category {
                {guessed_category(category, guess, texts)}
            }
            // Split as the server says it may be (US-42).
            if !details.splits.is_empty() || row.may.split {
                dt { {texts.splits} }
                dd {
                    if !details.splits.is_empty() {
                        ul { class: "splits",
                            for split in details.splits.iter() {
                                li {
                                    span { class: "part-category",
                                        {split.category.clone()}
                                        if let Some(note) = &split.note {
                                            span { class: "note", " · {note}" }
                                        }
                                    }
                                    " "
                                    span { class: "amount", {language.format_money(split.amount, &split.currency)} }
                                }
                            }
                        }
                    }
                    if row.may.split {
                        button {
                            r#type: "button",
                            class: "split",
                            onclick: move |_| onsplitting.call(Some(id)),
                            if details.splits.is_empty() { {texts.split} } else { {texts.change_split} }
                        }
                    }
                }
            }
            if let Some(other) = details.other_side {
                dt { "{texts.transfer_with} {other.account_name}" }
                dd { class: "other-side",
                    "{texts.other_side}: "
                    span { class: "amount", {language.format_money(other.amount, &other.currency)} }
                }
            }
            // A transfer undone, or one made by hand (US-47).
            if row.may.undo || row.may.join {
                dt { {texts.transfer} }
                dd { class: "transfer-choice",
                    if row.may.undo {
                        button {
                            r#type: "button",
                            class: "undo-transfer",
                            onclick: move |_| async move {
                                match api::undo_transfer(id).await {
                                    Ok(()) => onchanged.call(()),
                                    Err(_) => failed.set(true),
                                }
                            },
                            {texts.undo_transfer}
                        }
                    } else if joining() {
                        JoinForm { row_id: id, done: move |joined: bool| {
                            joining.set(false);
                            if joined {
                                onchanged.call(());
                            }
                        } }
                    } else {
                        button {
                            r#type: "button",
                            class: "join-transfer",
                            onclick: move |_| joining.set(true),
                            {texts.join_transfer}
                        }
                    }
                    if failed() {
                        p { role: "alert", {texts.not_saved} }
                    }
                }
            }
            if let Some(facts) = details.facts {
                for (label, value) in facts_shown(facts, &currency, language, texts) {
                    dt { {label} }
                    dd { {value} }
                }
            }
            // A transfer has none (US-35).
            if row.may.payee {
                dt { {texts.payee} }
                dd { class: "payee-choice",
                    if choosing() {
                        PayeeForm {
                            row_id: id,
                            payee: row.payee.clone().unwrap_or_default(),
                            done: move |chosen: Option<String>| {
                                choosing.set(false);
                                if let Some(payee) = chosen {
                                    onpayee.call((id, payee));
                                }
                            },
                        }
                    } else {
                        if let Some(payee) = &row.payee {
                            span { {payee.clone()} }
                            " "
                        }
                        button { r#type: "button", onclick: move |_| choosing.set(true), {texts.change_payee} }
                    }
                }
            }
        }
    }
}

/// Setting the payee of the transaction of the row `row_id` by hand
/// (US-36): one of the payees there are, offered as it is typed, or a new
/// one. `done` gives the payee's name as set, if it was.
#[component]
fn PayeeForm(row_id: i64, payee: String, done: EventHandler<Option<String>>) -> Element {
    let (_, texts) = use_language();
    let mut name = use_signal(|| payee);
    let mut failed = use_signal(|| false);
    let payees = use_resource(api::payees);
    let list = format!("payees-{row_id}");
    let submit = move |event: FormEvent| async move {
        event.prevent_default();
        match api::choose_payee(row_id, &name()).await {
            Ok(chosen) => done.call(Some(chosen)),
            Err(_) => failed.set(true),
        }
    };
    rsx! {
        form { class: "filing payee-form", onsubmit: submit,
            label {
                {texts.payee}
                input {
                    aria_label: texts.payee,
                    r#type: "text",
                    list: "{list}",
                    required: true,
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
            }
            datalist { id: "{list}",
                if let Some(Ok(payees)) = &*payees.read() {
                    for payee in payees.names.iter() {
                        option { value: "{payee}" }
                    }
                }
            }
            if failed() {
                p { role: "alert", {texts.not_saved} }
            }
            div { class: "buttons",
                button { r#type: "submit", {texts.save} }
                button { r#type: "button", onclick: move |_| done.call(None), {texts.cancel} }
            }
        }
    }
}

/// Joining the transaction of the row `row_id` with another into a
/// transfer by hand (US-47): the transactions on other accounts that may
/// be its other side, each joined with one tap. `done` says whether it was.
#[component]
fn JoinForm(row_id: i64, done: EventHandler<bool>) -> Element {
    let (_, texts) = use_language();
    let candidates = use_resource(move || api::transfer_candidates(row_id));
    let mut failed = use_signal(|| false);
    rsx! {
        section { class: "join-form", "aria-label": texts.join_transfer,
            match &*candidates.read() {
                None => rsx! { p { {texts.loading} } },
                Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
                Some(Ok(candidates)) if candidates.rows.is_empty() => rsx! {
                    p { {texts.no_candidates} }
                },
                Some(Ok(candidates)) => rsx! {
                    ul { class: "candidates",
                        for candidate in candidates.rows.iter() {
                            li { key: "{candidate.id}",
                                LegLine { leg: candidate.clone() }
                                button {
                                    r#type: "button",
                                    class: "confirm-transfer",
                                    onclick: {
                                        let other = candidate.id;
                                        move |_| async move {
                                            match api::join_transfer(row_id, other).await {
                                                Ok(()) => done.call(true),
                                                Err(_) => failed.set(true),
                                            }
                                        }
                                    },
                                    {texts.confirm_transfer}
                                }
                            }
                        }
                    }
                },
            }
            if failed() {
                p { role: "alert", {texts.not_saved} }
            }
            div { class: "buttons",
                button { r#type: "button", onclick: move |_| done.call(false), {texts.cancel} }
            }
        }
    }
}

/// Which rows to load: from the start, the next page, or those shown again.
#[derive(Clone, Copy, PartialEq)]
enum Load {
    Start,
    More,
    Again,
}
