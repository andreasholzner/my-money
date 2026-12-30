//! MyMoney's single-page app (ADR-0006): the screens over the JSON API,
//! served by the server at the paths of [`Route`]. The login, the second
//! factor's setup and the pages that show a new key or the recovery codes
//! once are the server's own.

use dioxus::prelude::*;
use my_money_types::{Language, Line, ReportingCurrency, TaskKind, TrendChoice};
use wasm_bindgen::{JsCast, closure::Closure};

mod account;
mod api;
mod archive;
mod categories;
mod category;
mod flagged;
mod missing;
mod not_imported;
mod overview;
mod payees;
mod read_again;
mod report;
mod review;
mod securities;
mod security;
mod settings;
mod split;
mod texts;
mod to_file;
mod transfers;
mod trends;
mod upload;

use account::AccountScreen;
use archive::{ArchiveScreen, DocumentScreen};
use categories::CategoriesScreen;
use flagged::FlaggedScreen;
use missing::MissingScreen;
use not_imported::NotImportedScreen;
use overview::OverviewScreen;
use payees::PayeesScreen;
use read_again::ReadAgainScreen;
use report::SpendingScreen;
use review::ReviewScreen;
use securities::SecuritiesScreen;
use security::SecurityScreen;
use settings::SettingsScreen;
use texts::{Texts, texts};
use to_file::ToFileScreen;
use transfers::{OpenTransfersScreen, TransfersScreen};
use trends::TrendsScreen;
use upload::UploadScreen;

const APP_CSS: Asset = asset!("/assets/app.css");

/// The screens. The server serves the app at each of these paths, so a
/// reload or a link from the home screen opens the same screen.
#[derive(Routable, Clone, Debug, PartialEq)]
#[rustfmt::skip]
// Each variant is named for the screen's component, as the router wants.
#[allow(clippy::enum_variant_names)]
enum Route {
    #[layout(Frame)]
        /// The start screen (US-70).
        #[route("/")]
        OverviewScreen {},
        /// An account's transactions (US-16); from the row `at` on, if
        /// given, where a transfer leads from the other account.
        #[route("/accounts/:id?:at")]
        AccountScreen { id: i64, at: String },
        /// Every security of every depot (US-61).
        #[route("/securities")]
        SecuritiesScreen {},
        /// A security's page, to enter its prices by hand (US-60).
        #[route("/securities/:id")]
        SecurityScreen { id: i64 },
        /// The settings (US-8, US-12, US-77, US-78).
        #[route("/settings")]
        SettingsScreen {},
        /// Uploading statements (US-17).
        #[route("/upload")]
        UploadScreen {},
        /// The documents to file (US-19).
        #[route("/to-file")]
        ToFileScreen {},
        /// The statements filed but not imported (US-23).
        #[route("/not-imported")]
        NotImportedScreen {},
        /// The statements to read again (US-28).
        #[route("/read-again")]
        ReadAgainScreen {},
        /// The statements most likely missing (US-30).
        #[route("/missing")]
        MissingScreen {},
        /// The statements flagged (US-34).
        #[route("/flagged")]
        FlaggedScreen {},
        /// The transactions to review (US-40).
        #[route("/review")]
        ReviewScreen {},
        /// The proposed transfers (US-47).
        #[route("/transfers")]
        TransfersScreen {},
        /// The open transfers (US-48).
        #[route("/transfers/open")]
        OpenTransfersScreen {},
        /// The payees, to rename and merge (US-37).
        #[route("/payees")]
        PayeesScreen {},
        /// Income and spending per category (US-50).
        #[route("/reports/spending")]
        SpendingScreen {},
        /// Chosen categories over the years (US-52).
        #[route("/reports/trends")]
        TrendsScreen {},
        /// The categories, to create, change, merge and delete (US-43).
        #[route("/categories")]
        CategoriesScreen {},
        /// The statement archive (US-20); at an account's documents, if
        /// given, where its page leads.
        #[route("/archive?:account")]
        ArchiveScreen { account: String },
        /// A document of the archive (US-20).
        #[route("/archive/:id")]
        DocumentScreen { id: i64 },
}

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    // The device's language, kept by the server: nothing is shown before it
    // is known, so no screen flickers from one language to the other.
    let device = use_resource(api::device);
    let device = device.read().as_ref().map(|device| {
        device
            .as_ref()
            .map(|d| (d.language, d.reporting_currency, d.trend_choice.clone()))
            .unwrap_or_default()
    });
    rsx! {
        document::Stylesheet { href: APP_CSS }
        if let Some((language, reporting_currency, trend_choice)) = device {
            DeviceProvider { language, reporting_currency, trend_choice }
        }
    }
}

#[component]
fn DeviceProvider(
    language: Language,
    reporting_currency: ReportingCurrency,
    trend_choice: TrendChoice,
) -> Element {
    use_context_provider(|| language);
    use_context_provider(|| Signal::new(reporting_currency));
    // The categories whose trends the device shows (US-52).
    use_context_provider(|| Signal::new(trend_choice));
    use_context_provider(screen_line);
    rsx! { Router::<Route> {} }
}

/// The phone's width, as the style sheet has it.
const PHONE: &str = "(max-width: 40rem)";

/// Which line a transaction has room for (US-74), kept up to date as the
/// window is resized or the phone turned.
fn screen_line() -> Signal<Line> {
    let line_of = |phone: bool| if phone { Line::Narrow } else { Line::Wide };
    let Some(query) = web_sys::window().and_then(|window| window.match_media(PHONE).ok().flatten())
    else {
        return Signal::new(Line::Narrow);
    };
    let mut line = Signal::new(line_of(query.matches()));
    let watch = query.clone();
    let changed = Closure::<dyn FnMut()>::new(move || line.set(line_of(watch.matches())));
    // The app's own for as long as it runs: there is one.
    let _ = query.add_event_listener_with_callback("change", changed.as_ref().unchecked_ref());
    changed.forget();
    line
}

/// The line the screen has room for.
fn use_line() -> Line {
    use_context::<Signal<Line>>()()
}

/// The device's reporting currency (US-53), as the overview and every
/// report read it and [`ReportingCurrencySwitch`] sets it.
fn use_reporting_currency() -> Signal<ReportingCurrency> {
    use_context::<Signal<ReportingCurrency>>()
}

/// That a total leaves out the currencies `missing`, as their rate is
/// missing (US-53); nothing for a total that is complete.
#[component]
fn RatesMissing(missing: Vec<String>) -> Element {
    let (_, texts) = use_language();
    rsx! {
        if let Some(said) = texts.rates_missing(&missing) {
            p { class: "missing-rate", role: "status", {said} }
        }
    }
}

/// The switch between the reporting currencies (US-53), on the overview and
/// on every report: it takes effect at once, and the device remembers it.
#[component]
fn ReportingCurrencySwitch() -> Element {
    let (_, texts) = use_language();
    let mut chosen = use_reporting_currency();
    rsx! {
        div { class: "reporting-currency", role: "group", aria_label: texts.reporting_currency,
            for currency in ReportingCurrency::ALL {
                button {
                    r#type: "button",
                    aria_pressed: chosen() == currency,
                    onclick: move |_| {
                        chosen.set(currency);
                        // Shown at once; kept for the next visit once the
                        // server has it.
                        spawn(async move {
                            let _ = api::switch_reporting_currency(currency).await;
                        });
                    },
                    {currency.code()}
                }
            }
        }
    }
}

/// The device's language, as every screen reads it.
fn use_language() -> (Language, &'static Texts) {
    let language = use_context::<Language>();
    (language, texts(language))
}

/// The frame every screen shares: the header with the app's name, the menu
/// (US-72), which holds the way to the settings and the switch to the other
/// language, and the notifications with the things to do (US-11).
#[component]
fn Frame() -> Element {
    let (language, texts) = use_language();
    let other = language.other();
    // Back to the same screen, in the other language.
    let here = use_route::<Route>().to_string();
    let mut menu_open = use_signal(|| false);
    let mut panel_open = use_signal(|| false);
    // Asked for anew on every screen, so they are never older than it.
    let mut things_to_do = use_resource(use_reactive((&here,), |_| async {
        api::things_to_do().await
    }));
    // Another screen finds the menu and the panel closed.
    use_effect(use_reactive((&here,), move |_| {
        menu_open.set(false);
        panel_open.set(false);
    }));
    let lines = things_to_do
        .read()
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .map(|things| things.lines.clone());
    let due = lines.as_ref().map_or(0, Vec::len);
    rsx! {
        header {
            button {
                class: "menu-button",
                r#type: "button",
                aria_label: texts.menu,
                aria_expanded: menu_open(),
                aria_controls: "menu",
                onclick: move |_| {
                    menu_open.toggle();
                    panel_open.set(false);
                },
                "☰"
            }
            Link { class: "home", to: Route::OverviewScreen {}, "MyMoney" }
            button {
                // Greyed out with nothing due, so it does not draw the eye.
                class: if due > 0 { "notifications" } else { "notifications idle" },
                r#type: "button",
                aria_label: texts.things_to_do,
                aria_expanded: panel_open(),
                aria_controls: "things-to-do",
                onclick: move |_| {
                    panel_open.toggle();
                    menu_open.set(false);
                },
                "🔔"
                if due > 0 {
                    span { class: "count", "{due}" }
                }
            }
            if menu_open() {
                // Closed as an entry is chosen: Safari may bring the page
                // back from its cache when going back from the settings. The
                // language switch loads the screen anew, closed; a handler
                // on the form would keep Dioxus from sending it.
                nav { id: "menu",
                    Link { to: Route::UploadScreen {}, onclick: move |_| menu_open.set(false), {texts.upload} }
                    Link { to: Route::ArchiveScreen { account: String::new() }, onclick: move |_| menu_open.set(false), {texts.archive} }
                    Link { to: Route::SecuritiesScreen {}, onclick: move |_| menu_open.set(false), {texts.securities} }
                    Link { to: Route::SpendingScreen {}, onclick: move |_| menu_open.set(false), {texts.spending_report} }
                    Link { to: Route::TrendsScreen {}, onclick: move |_| menu_open.set(false), {texts.trends} }
                    Link { to: Route::ReviewScreen {}, onclick: move |_| menu_open.set(false), {texts.review_title} }
                    Link { to: Route::PayeesScreen {}, onclick: move |_| menu_open.set(false), {texts.payees} }
                    Link { to: Route::CategoriesScreen {}, onclick: move |_| menu_open.set(false), {texts.categories} }
                    Link { to: Route::SettingsScreen {}, onclick: move |_| menu_open.set(false), {texts.settings} }
                    form { method: "post", action: "/language", class: "language",
                        input { r#type: "hidden", name: "language", value: other.code() }
                        input { r#type: "hidden", name: "back", value: here.clone() }
                        button { r#type: "submit", lang: other.code(), {other.name()} }
                    }
                }
            }
            if panel_open() {
                section { id: "things-to-do",
                    match &lines {
                        None => rsx! { p { {texts.loading} } },
                        Some(lines) if lines.is_empty() => rsx! { p { {texts.nothing_to_do} } },
                        Some(lines) => rsx! {
                            ul {
                                for line in lines.iter() {
                                    li { key: "{line.kind().code()}",
                                        match where_done(line.kind()) {
                                            Some(route) => rsx! { Link { to: route, {texts.thing_to_do(line)} } },
                                            // A new version: the app is fetched from the server
                                            // anew, nothing caches it (US-77).
                                            None if line.kind() == TaskKind::Reload => rsx! {
                                                a {
                                                    href: "{here}",
                                                    onclick: |event: MouseEvent| {
                                                        event.prevent_default();
                                                        if let Some(window) = web_sys::window() {
                                                            let _ = window.location().reload();
                                                        }
                                                    },
                                                    {texts.thing_to_do(line)}
                                                }
                                            },
                                            // Missing exchange rates: they come with the
                                            // next change, nothing to go to (US-46).
                                            None => rsx! { span { {texts.thing_to_do(line)} } },
                                        }
                                        // Not a reload: every old app needs that line (US-77).
                                        if line.kind().dismissable() {
                                            button {
                                                class: "dismiss",
                                                r#type: "button",
                                                aria_label: texts.dismiss,
                                                onclick: {
                                                    let kind = line.kind();
                                                    let last = lines.len() == 1;
                                                    move |_| async move {
                                                        // The last line gone, the panel has
                                                        // nothing more to show: it closes.
                                                        if api::dismiss(kind).await.is_ok() && last {
                                                            panel_open.set(false);
                                                        }
                                                        things_to_do.restart();
                                                    }
                                                },
                                                "×"
                                            }
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
            }
        }
        // Behind the open menu or panel, over the rest of the screen: a
        // click or tap anywhere else closes it.
        if menu_open() || panel_open() {
            div {
                class: "menu-backdrop",
                onclick: move |_| {
                    menu_open.set(false);
                    panel_open.set(false);
                },
            }
        }
        main { Outlet::<Route> {} }
    }
}

/// The screen where a kind of task gets done; none for a reload, which is
/// done where the line is, nor for missing exchange rates and prices, which
/// come by themselves.
fn where_done(kind: TaskKind) -> Option<Route> {
    match kind {
        TaskKind::Reload | TaskKind::NoExchangeRate | TaskKind::NoPrices => None,
        TaskKind::ToFile => Some(Route::ToFileScreen {}),
        TaskKind::NotImported => Some(Route::NotImportedScreen {}),
        TaskKind::ReadAgain => Some(Route::ReadAgainScreen {}),
        TaskKind::Missing => Some(Route::MissingScreen {}),
        TaskKind::Flagged | TaskKind::DepotMismatches => Some(Route::FlaggedScreen {}),
        TaskKind::ProposedTransfers => Some(Route::TransfersScreen {}),
        TaskKind::OpenTransfers => Some(Route::OpenTransfersScreen {}),
        TaskKind::ToReview => Some(Route::ReviewScreen {}),
        TaskKind::Backup | TaskKind::Deploy => Some(Route::SettingsScreen {}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::router::routable::SegmentType;
    use my_money_types::SCREENS;
    use std::str::FromStr;

    /// The screen's path with `1` for each id and `2` for its query's value.
    fn example(path: &str, query: Option<&str>) -> String {
        let path = path
            .split('/')
            .map(|segment| {
                if segment.starts_with('{') {
                    "1"
                } else {
                    segment
                }
            })
            .collect::<Vec<_>>()
            .join("/");
        match query {
            Some(key) => format!("{path}?{key}=2"),
            None => path,
        }
    }

    #[test]
    fn the_app_opens_each_screen_the_server_serves() {
        for screen in SCREENS {
            let path = example(screen.path, screen.query);
            let route = Route::from_str(&path).unwrap_or_else(|_| panic!("{path}"));
            assert_eq!(route.to_string(), path);
        }
    }

    /// `path` with each id written `{}`, as the router's site map gives it.
    fn ids_unnamed(path: &str) -> String {
        path.split('/')
            .map(|segment| {
                if segment.starts_with('{') {
                    "{}"
                } else {
                    segment
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    }

    #[test]
    fn the_server_serves_each_screen_the_app_has() {
        for segments in Route::flatten_site_map() {
            let path = segments
                .iter()
                .map(|segment| match segment {
                    SegmentType::Static(name) => *name,
                    SegmentType::Dynamic(_) => "{}",
                    other => panic!("{other:?}"),
                })
                .fold(String::new(), |path, segment| path + "/" + segment);
            let path = if path.is_empty() {
                "/".to_string()
            } else {
                path
            };
            let screens = SCREENS
                .iter()
                .filter(|screen| ids_unnamed(screen.path) == path);
            assert_eq!(screens.count(), 1, "{path}");
        }
    }
}
