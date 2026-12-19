//! The start screen (US-70): every open account with its balance, grouped by
//! bank, a loan under its bank (US-75), and the net worth in each currency
//! an open account is in, or with the closed ones shown, any (US-76).

use dioxus::prelude::*;
use my_money_types::Overview;

use crate::{Route, api, use_language};

#[component]
pub fn OverviewScreen() -> Element {
    let (_, texts) = use_language();
    let overview = use_resource(api::overview);
    rsx! {
        h1 { {texts.overview} }
        match &*overview.read() {
            None => rsx! { p { {texts.loading} } },
            Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
            Some(Ok(overview)) => rsx! { Accounts { overview: overview.clone() } },
        }
    }
}

#[component]
fn Accounts(overview: Overview) -> Element {
    let (language, texts) = use_language();
    let mut show_closed = use_signal(|| false);
    let any_closed = overview.accounts().any(|account| account.closed);
    rsx! {
        section { class: "net-worth",
            h2 { {texts.net_worth} }
            ul {
                for total in overview.net_worth_shown(show_closed()) {
                    li { class: "amount", {language.format_money(total.amount, &total.currency)} }
                }
            }
        }
        for group in overview.groups.iter() {
            if show_closed() || group.accounts.iter().any(|account| !account.closed) {
                section { class: "group",
                    h2 { {texts.group(&group.kind)} }
                    ul { class: "accounts",
                        for account in group.accounts.iter().filter(|a| show_closed() || !a.closed) {
                            li { key: "{account.id}", class: if account.closed { "closed" },
                                Link { to: Route::AccountScreen { id: account.id, at: String::new() },
                                    span { class: "name",
                                        {account.name.clone()}
                                        if account.closed {
                                            " "
                                            small { "({texts.closed})" }
                                        }
                                    }
                                    span { class: "amount",
                                        {language.format_money(account.balance, &account.currency)}
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if any_closed {
            button {
                class: "show-closed",
                onclick: move |_| show_closed.toggle(),
                if show_closed() { {texts.hide_closed} } else { {texts.show_closed} }
            }
        }
    }
}
