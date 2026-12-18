//! MyMoney's single-page app (ADR-0006): the screens over the JSON API,
//! served by the server at the paths of [`Route`]. The login, the second
//! factor's setup and the settings are still the server's own pages.

use dioxus::prelude::*;
use my_money_types::Language;

mod account;
mod api;
mod overview;
mod texts;

use account::AccountScreen;
use overview::OverviewScreen;
use texts::{Texts, texts};

const APP_CSS: Asset = asset!("/assets/app.css");

/// The screens. The server serves the app at each of these paths, so a
/// reload or a link from the home screen opens the same screen.
#[derive(Routable, Clone, Debug, PartialEq)]
#[rustfmt::skip]
enum Route {
    #[layout(Frame)]
        /// The start screen (US-70).
        #[route("/")]
        OverviewScreen {},
        /// An account's transactions (US-16); from the row `at` on, if
        /// given, where a transfer leads from the other account.
        #[route("/accounts/:id?:at")]
        AccountScreen { id: i64, at: String },
}

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    // The device's language, kept by the server: nothing is shown before it
    // is known, so no screen flickers from one language to the other.
    let device = use_resource(api::device);
    let language = device
        .read()
        .as_ref()
        .map(|device| device.as_ref().map(|d| d.language).unwrap_or_default());
    rsx! {
        document::Stylesheet { href: APP_CSS }
        if let Some(language) = language {
            LanguageProvider { language }
        }
    }
}

#[component]
fn LanguageProvider(language: Language) -> Element {
    use_context_provider(|| language);
    rsx! { Router::<Route> {} }
}

/// The device's language, as every screen reads it.
fn use_language() -> (Language, &'static Texts) {
    let language = use_context::<Language>();
    (language, texts(language))
}

/// The frame every screen shares: the header with the app's name and the
/// menu (US-72), which holds the way to the settings and the switch to the
/// other language.
#[component]
fn Frame() -> Element {
    let (language, texts) = use_language();
    let other = language.other();
    // Back to the same screen, in the other language.
    let here = use_route::<Route>().to_string();
    let mut menu_open = use_signal(|| false);
    // Another screen finds the menu closed.
    use_effect(use_reactive((&here,), move |_| menu_open.set(false)));
    rsx! {
        header {
            button {
                class: "menu-button",
                r#type: "button",
                aria_label: texts.menu,
                aria_expanded: menu_open(),
                aria_controls: "menu",
                onclick: move |_| menu_open.toggle(),
                "☰"
            }
            Link { class: "home", to: Route::OverviewScreen {}, "MyMoney" }
            if menu_open() {
                // Closed as an entry is chosen: Safari may bring the page
                // back from its cache when going back from the settings. The
                // language switch loads the screen anew, closed; a handler
                // on the form would keep Dioxus from sending it.
                nav { id: "menu",
                    a { href: "/settings", onclick: move |_| menu_open.set(false), {texts.settings} }
                    form { method: "post", action: "/language", class: "language",
                        input { r#type: "hidden", name: "language", value: other.code() }
                        input { r#type: "hidden", name: "back", value: here }
                        button { r#type: "submit", lang: other.code(), {other.name()} }
                    }
                }
            }
        }
        main { Outlet::<Route> {} }
    }
}
