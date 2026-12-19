//! Every text the SPA shows, in German and in Norwegian (US-7). Bank texts,
//! payees and account names are shown as they are, never translated.

use my_money_types::{GroupKind, Language, ThingToDo, Upstream, Version};

pub struct Texts {
    pub overview: &'static str,
    pub settings: &'static str,
    pub menu: &'static str,
    pub net_worth: &'static str,
    pub no_bank: &'static str,
    pub show_closed: &'static str,
    pub hide_closed: &'static str,
    pub closed: &'static str,
    pub loading: &'static str,
    pub failed: &'static str,
    pub search: &'static str,
    pub search_label: &'static str,
    pub jump_to: &'static str,
    pub year: &'static str,
    pub month: &'static str,
    pub newest: &'static str,
    pub whole_year: &'static str,
    pub months: [&'static str; 12],
    pub no_transactions: &'static str,
    pub nothing_found: &'static str,
    pub load_more: &'static str,
    pub parts: &'static str,
    pub statement_text: &'static str,
    pub splits: &'static str,
    pub transfer_with: &'static str,
    pub other_side: &'static str,
    pub balance: &'static str,
    pub things_to_do: &'static str,
    pub nothing_to_do: &'static str,
    pub dismiss: &'static str,
    /// The backup's line when none has been confirmed (US-12), and the
    /// settings' sentence then.
    pub no_backup_yet: &'static str,
    /// The backup's line: how many days ago the last one was confirmed.
    pub backup_days_ago: fn(i64) -> String,
    pub api_key: &'static str,
    pub api_key_explained: &'static str,
    pub no_api_key: &'static str,
    /// Followed by the moment it was made.
    pub api_key_made: &'static str,
    pub make_api_key: &'static str,
    /// Followed by the moment it was confirmed.
    pub backup_confirmed: &'static str,
    pub log_out_everywhere: &'static str,
    /// The line when the server runs another version: tapping it reloads
    /// (US-77).
    pub new_version: &'static str,
    /// The deploy's line: how many commits are not deployed (US-78).
    pub not_deployed: fn(u64) -> String,
    pub version: &'static str,
    /// Followed by the app's version in the browser (US-77).
    pub app_version: &'static str,
    /// Followed by the version the server runs (US-78).
    pub deployed_version: &'static str,
    /// A version, short, before its date.
    pub of: &'static str,
    pub unknown_version: &'static str,
    /// How the deployed version compares to the default branch (US-78).
    pub upstream_same: &'static str,
    pub upstream_newer: &'static str,
    pub upstream_behind: fn(u64) -> String,
    pub upstream_not_on_github: &'static str,
    pub upstream_unknown: &'static str,
}

const GERMAN: Texts = Texts {
    overview: "Übersicht",
    settings: "Einstellungen",
    menu: "Menü",
    net_worth: "Vermögen",
    no_bank: "Ohne Bank",
    show_closed: "Aufgelöste Konten zeigen",
    hide_closed: "Aufgelöste Konten ausblenden",
    closed: "aufgelöst",
    loading: "Wird geladen …",
    failed: "Konnte nicht geladen werden.",
    search: "Empfänger, Buchungstext oder Betrag",
    search_label: "Suchen",
    jump_to: "Springen zu",
    year: "Jahr",
    month: "Monat",
    newest: "Neueste",
    whole_year: "ganzes Jahr",
    months: [
        "Januar",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ],
    no_transactions: "Keine Buchungen.",
    nothing_found: "Nichts gefunden.",
    load_more: "Mehr laden",
    parts: "Teile",
    statement_text: "Buchungstext",
    splits: "Aufteilung",
    transfer_with: "Umbuchung mit",
    other_side: "Gegenseite",
    balance: "Saldo",
    things_to_do: "Zu erledigen",
    nothing_to_do: "Nichts zu erledigen.",
    dismiss: "Ausblenden",
    no_backup_yet: "Noch keine Sicherung bestätigt",
    backup_days_ago: |days| format!("Letzte Sicherung vor {days} Tagen"),
    api_key: "API-Schlüssel",
    api_key_explained: "Mit dem API-Schlüssel holt das Sicherungsprogramm auf dem Notebook die Sicherung ab, ohne Anmeldung. Er öffnet nichts anderes. Ein neuer API-Schlüssel beendet den alten.",
    no_api_key: "Kein API-Schlüssel vorhanden.",
    api_key_made: "API-Schlüssel erstellt am",
    make_api_key: "Neuen API-Schlüssel erstellen",
    backup_confirmed: "Letzte Sicherung bestätigt am",
    log_out_everywhere: "Auf allen Geräten abmelden",
    new_version: "Neue Version da: neu laden",
    not_deployed: |commits| match commits {
        1 => "1 Commit nicht deployt".to_string(),
        n => format!("{n} Commits nicht deployt"),
    },
    version: "Version",
    app_version: "Diese App:",
    deployed_version: "Auf dem Server:",
    of: "vom",
    unknown_version: "unbekannt",
    upstream_same: "Gleich wie der Standard-Branch auf GitHub.",
    upstream_newer: "Neuer als der Standard-Branch auf GitHub.",
    upstream_behind: |commits| match commits {
        1 => "1 Commit hinter dem Standard-Branch auf GitHub.".to_string(),
        n => format!("{n} Commits hinter dem Standard-Branch auf GitHub."),
    },
    upstream_not_on_github: "Der Commit ist nicht auf GitHub.",
    upstream_unknown: "GitHub konnte nicht gefragt werden.",
};

const NORWEGIAN: Texts = Texts {
    overview: "Oversikt",
    settings: "Innstillinger",
    menu: "Meny",
    net_worth: "Formue",
    no_bank: "Uten bank",
    show_closed: "Vis avsluttede kontoer",
    hide_closed: "Skjul avsluttede kontoer",
    closed: "avsluttet",
    loading: "Laster …",
    failed: "Kunne ikke lastes.",
    search: "Mottaker, transaksjonstekst eller beløp",
    search_label: "Søk",
    jump_to: "Gå til",
    year: "År",
    month: "Måned",
    newest: "Nyeste",
    whole_year: "hele året",
    months: [
        "januar",
        "februar",
        "mars",
        "april",
        "mai",
        "juni",
        "juli",
        "august",
        "september",
        "oktober",
        "november",
        "desember",
    ],
    no_transactions: "Ingen transaksjoner.",
    nothing_found: "Ingenting funnet.",
    load_more: "Last flere",
    parts: "deler",
    statement_text: "Transaksjonstekst",
    splits: "Fordeling",
    transfer_with: "Overføring med",
    other_side: "Motpost",
    balance: "Saldo",
    things_to_do: "Å gjøre",
    nothing_to_do: "Ingenting å gjøre.",
    dismiss: "Skjul",
    no_backup_yet: "Ingen sikkerhetskopi bekreftet ennå",
    backup_days_ago: |days| format!("Siste sikkerhetskopi for {days} dager siden"),
    api_key: "API-nøkkel",
    api_key_explained: "Med API-nøkkelen henter sikkerhetskopiprogrammet på den bærbare datamaskinen sikkerhetskopien, uten innlogging. Den åpner ingenting annet. En ny API-nøkkel avslutter den gamle.",
    no_api_key: "Ingen API-nøkkel ennå.",
    api_key_made: "API-nøkkel opprettet",
    make_api_key: "Lag ny API-nøkkel",
    backup_confirmed: "Siste sikkerhetskopi bekreftet",
    log_out_everywhere: "Logg ut på alle enheter",
    new_version: "Ny versjon tilgjengelig: last inn på nytt",
    not_deployed: |commits| match commits {
        1 => "1 commit ikke deployet".to_string(),
        n => format!("{n} commits ikke deployet"),
    },
    version: "Versjon",
    app_version: "Denne appen:",
    deployed_version: "På serveren:",
    of: "fra",
    unknown_version: "ukjent",
    upstream_same: "Samme som standardgrenen på GitHub.",
    upstream_newer: "Nyere enn standardgrenen på GitHub.",
    upstream_behind: |commits| match commits {
        1 => "1 commit bak standardgrenen på GitHub.".to_string(),
        n => format!("{n} commits bak standardgrenen på GitHub."),
    },
    upstream_not_on_github: "Commiten er ikke på GitHub.",
    upstream_unknown: "Kunne ikke spørre GitHub.",
};

pub fn texts(language: Language) -> &'static Texts {
    match language {
        Language::German => &GERMAN,
        Language::Norwegian => &NORWEGIAN,
    }
}

impl Texts {
    /// What a line of the things to do says.
    pub fn thing_to_do(&self, line: &ThingToDo) -> String {
        match line {
            ThingToDo::Backup { days_ago: None } => self.no_backup_yet.to_string(),
            ThingToDo::Backup {
                days_ago: Some(days),
            } => (self.backup_days_ago)(*days),
            ThingToDo::Reload => self.new_version.to_string(),
            ThingToDo::Deploy { commits } => (self.not_deployed)(*commits),
        }
    }

    /// A version as the settings show it, in `language`: "0123abc vom
    /// 19.12.2026 um 17:19 UTC", or that it is not known.
    pub fn version_of(&self, language: Language, version: Option<&Version>) -> String {
        match version {
            Some(version) => format!(
                "{} {} {}",
                version.short(),
                self.of,
                language.format_moment(&version.date)
            ),
            None => self.unknown_version.to_string(),
        }
    }

    /// How the deployed version compares to the default branch.
    pub fn upstream(&self, upstream: Upstream) -> String {
        match upstream {
            Upstream::Same => self.upstream_same.to_string(),
            Upstream::Newer => self.upstream_newer.to_string(),
            Upstream::Behind { commits } => (self.upstream_behind)(commits),
            Upstream::NotOnGitHub => self.upstream_not_on_github.to_string(),
            Upstream::Unknown => self.upstream_unknown.to_string(),
        }
    }

    /// A group's heading on the overview.
    pub fn group(&self, kind: &GroupKind) -> String {
        match kind {
            GroupKind::Bank(bank) => bank.clone(),
            GroupKind::NoBank => self.no_bank.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backups_line_says_how_long_ago_the_last_one_was_or_that_there_was_none() {
        let old = ThingToDo::Backup {
            days_ago: Some(120),
        };
        let none = ThingToDo::Backup { days_ago: None };
        let german = texts(Language::German);
        assert_eq!(german.thing_to_do(&old), "Letzte Sicherung vor 120 Tagen");
        assert_eq!(german.thing_to_do(&none), "Noch keine Sicherung bestätigt");
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.thing_to_do(&old),
            "Siste sikkerhetskopi for 120 dager siden"
        );
        assert_eq!(
            norwegian.thing_to_do(&none),
            "Ingen sikkerhetskopi bekreftet ennå"
        );
    }

    #[test]
    fn the_version_lines_say_to_reload_and_how_many_commits_are_not_deployed() {
        let german = texts(Language::German);
        assert_eq!(
            german.thing_to_do(&ThingToDo::Reload),
            "Neue Version da: neu laden"
        );
        assert_eq!(
            german.thing_to_do(&ThingToDo::Deploy { commits: 1 }),
            "1 Commit nicht deployt"
        );
        assert_eq!(
            german.thing_to_do(&ThingToDo::Deploy { commits: 12 }),
            "12 Commits nicht deployt"
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::Reload),
            "Ny versjon tilgjengelig: last inn på nytt"
        );
        assert_eq!(
            norwegian.thing_to_do(&ThingToDo::Deploy { commits: 3 }),
            "3 commits ikke deployet"
        );
    }

    #[test]
    fn a_version_is_its_short_commit_and_the_commits_date() {
        let version = Version {
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            date: "2026-12-19T17:19:59Z".into(),
        };
        let german = texts(Language::German);
        assert_eq!(
            german.version_of(Language::German, Some(&version)),
            "0123456 vom 19.12.2026 um 17:19 UTC"
        );
        assert_eq!(german.version_of(Language::German, None), "unbekannt");
        assert_eq!(
            texts(Language::Norwegian).version_of(Language::Norwegian, Some(&version)),
            "0123456 fra 19.12.2026 kl. 17:19 UTC"
        );
    }

    #[test]
    fn the_comparison_with_github_says_same_newer_behind_by_how_many_or_unknown() {
        let german = texts(Language::German);
        assert_eq!(
            german.upstream(Upstream::Same),
            "Gleich wie der Standard-Branch auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::Newer),
            "Neuer als der Standard-Branch auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::Behind { commits: 1 }),
            "1 Commit hinter dem Standard-Branch auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::Behind { commits: 4 }),
            "4 Commits hinter dem Standard-Branch auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::NotOnGitHub),
            "Der Commit ist nicht auf GitHub."
        );
        assert_eq!(
            german.upstream(Upstream::Unknown),
            "GitHub konnte nicht gefragt werden."
        );
        let norwegian = texts(Language::Norwegian);
        assert_eq!(
            norwegian.upstream(Upstream::Behind { commits: 2 }),
            "2 commits bak standardgrenen på GitHub."
        );
        assert_eq!(
            norwegian.upstream(Upstream::Unknown),
            "Kunne ikke spørre GitHub."
        );
    }
}
