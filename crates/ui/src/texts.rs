//! Every text the SPA shows, in German and in Norwegian (US-7). Bank texts,
//! payees and account names are shown as they are, never translated.

use my_money_types::{GroupKind, Language, ThingToDo};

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
}
