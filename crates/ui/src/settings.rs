//! The settings (US-8, US-12): when the API key was made, never the key, and
//! when the backup binary last confirmed a backup; the action that makes a new
//! key and the one that ends the sessions on all devices (US-5). Both are the
//! server's forms: the new key is shown once on a page of the server's own.
//! Then the versions: the app's in the browser (US-77), the server's and how
//! it compares to the default branch on GitHub (US-78).

use dioxus::prelude::*;
use my_money_types::{Settings, Version};

use crate::{api, use_language};

#[component]
pub fn SettingsScreen() -> Element {
    let (_, texts) = use_language();
    let settings = use_resource(api::settings);
    rsx! {
        h1 { {texts.settings} }
        match &*settings.read() {
            None => rsx! { p { {texts.loading} } },
            Some(Err(_)) => rsx! { p { role: "alert", {texts.failed} } },
            Some(Ok(settings)) => rsx! { Shown { settings: settings.clone() } },
        }
    }
}

/// The settings, once read.
#[component]
fn Shown(settings: Settings) -> Element {
    let (language, texts) = use_language();
    // "Made on 17.12.2026 at 14:03 UTC.", or the sentence for never.
    let said = |prefix: &str, moment: &Option<String>, none: &str| match moment {
        Some(moment) => format!("{prefix} {}.", language.format_moment(moment)),
        None => none.to_string(),
    };
    let no_backup = format!("{}.", texts.no_backup_yet);
    rsx! {
        section { class: "settings",
            h2 { {texts.api_key} }
            p { {texts.api_key_explained} }
            p { class: "api-key", {said(texts.api_key_made, &settings.api_key_made_at, texts.no_api_key)} }
            p { class: "backup",
                {said(texts.backup_confirmed, &settings.backup_confirmed_at, &no_backup)}
            }
            form { method: "post", action: "/settings/api-key",
                button { r#type: "submit", {texts.make_api_key} }
            }
        }
        section { class: "settings",
            form { method: "post", action: "/log-out-everywhere",
                button { r#type: "submit", {texts.log_out_everywhere} }
            }
        }
        section { class: "settings versions",
            h2 { {texts.version} }
            p { class: "app-version",
                "{texts.app_version} {texts.version_of(language, Version::built().as_ref())}"
            }
            p { class: "deployed-version",
                "{texts.deployed_version} {texts.version_of(language, settings.deployed.as_ref())}"
            }
            // Compared only once the server knows its version.
            if settings.deployed.is_some() {
                p { class: "upstream", {texts.upstream(settings.upstream)} }
            }
        }
    }
}
