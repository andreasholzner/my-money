//! Every text the SPA shows, in German and in Norwegian (US-7). Bank texts,
//! payees and account names are shown as they are, never translated.

use my_money_types::{GroupKind, Language};

pub struct Texts {
    pub overview: &'static str,
    pub settings: &'static str,
    pub net_worth: &'static str,
    pub no_bank: &'static str,
    pub loans: &'static str,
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
}

const GERMAN: Texts = Texts {
    overview: "Übersicht",
    settings: "Einstellungen",
    net_worth: "Vermögen",
    no_bank: "Ohne Bank",
    loans: "Kredite",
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
};

const NORWEGIAN: Texts = Texts {
    overview: "Oversikt",
    settings: "Innstillinger",
    net_worth: "Formue",
    no_bank: "Uten bank",
    loans: "Lån",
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
};

pub fn texts(language: Language) -> &'static Texts {
    match language {
        Language::German => &GERMAN,
        Language::Norwegian => &NORWEGIAN,
    }
}

impl Texts {
    /// A group's heading on the overview.
    pub fn group(&self, kind: &GroupKind) -> String {
        match kind {
            GroupKind::Bank(bank) => bank.clone(),
            GroupKind::NoBank => self.no_bank.to_string(),
            GroupKind::Loans => self.loans.to_string(),
        }
    }
}
