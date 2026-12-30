//! Recognizing a bank document (US-21): any other document of DNB, N26,
//! DKB, ING Diba (US-84), HypoVereinsbank (US-87), 1822direkt (US-88) or
//! one of the small senders (US-89) or Minveo (US-85) than a statement, by its bank, the
//! account it names if any, its date and its type. What it says is not
//! read, only what files it.

use std::sync::LazyLock;

use my_money_types::DocumentType;
use regex::Regex;

use super::{Bank, minveo};

/// A bank document, as recognized.
#[derive(Debug, Clone, PartialEq)]
pub struct BankDocument {
    pub bank: Bank,
    /// The account it is about, if it names one, and only one.
    pub account: Option<AccountNumber>,
    /// `YYYY-MM-DD`: when it was written, or for a tax summary the last day
    /// of the year it covers.
    pub date: String,
    pub document_type: DocumentType,
}

/// An account's number as a document prints it.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountNumber {
    pub number: String,
    /// Without spaces, where the number is an IBAN.
    pub iban: Option<String>,
    /// Whether it is a depot's, as the document says: a document of a depot
    /// is filed under the depot only, never under an account whose IBAN
    /// holds its number (US-85).
    pub depot: bool,
}

/// The bank document `lines` are, if they are one of the banks the app
/// knows: of one bank only, no statement, of a date the app can read in it
/// or, where it prints none, in the name of its `file` (US-79).
pub fn recognize(lines: &[&str], file: &str) -> Option<BankDocument> {
    let bank = bank(lines)?;
    if looks_like_a_statement(lines) || (bank == Bank::Minveo && minveo::is_form(lines)) {
        return None;
    }
    let document_type = document_type(bank, lines);
    let date = match document_type {
        DocumentType::TaxSummary => year_end(lines).or_else(|| written_on(bank, lines)),
        DocumentType::DepotReport => written_on(bank, lines).or_else(|| depot_date(lines)),
        _ => written_on(bank, lines),
    }
    // A tax summary is of the year it covers, which a file's name does not
    // tell.
    .or_else(|| (document_type != DocumentType::TaxSummary).then(|| file_date(file))?)?;
    Some(BankDocument {
        bank,
        account: account(bank, lines),
        date,
        document_type,
    })
}

/// The bank that wrote the document, if exactly one of those the app knows
/// is named in it as a sender would be.
fn bank(lines: &[&str]) -> Option<Bank> {
    let has = |marks: &[&str]| lines.iter().any(|l| marks.iter().any(|m| l.contains(m)));
    let banks: Vec<Bank> = [
        (
            Bank::Dnb,
            &["DNB Bank ASA", "dnb.no", "DNB Asset Management"][..],
        ),
        // Not "N26 Bank" alone, as letters to other banks name the
        // owner's account there.
        (
            Bank::N26,
            &["N26 Bank AG", "N26 Bank SE", "N26 Bank GmbH"][..],
        ),
        (Bank::Dkb, &["Deutsche Kreditbank", "DKB AG", "dkb.de"][..]),
        // Not "ING-DiBa" alone, as forms for other banks name the owner's
        // account there; its own information names it in running text.
        (
            Bank::IngDiba,
            &["ING-DiBa AG", "ING-DIBA AG", "der ING-DiBa", "Die ING-DiBa"][..],
        ),
        (Bank::Hvb, &["UniCredit Bank AG", "www.hvb.de"][..]),
        (
            Bank::Direkt1822,
            &[
                "Ihre 1822direkt",
                "www.1822direkt.",
                "1822direkt · 60608",
                "Frankfurter Sparkasse mbH",
            ][..],
        ),
        // As senders print themselves, not as a form names its addressee.
        (
            Bank::Bhw,
            &[
                "BHW Bausparkasse AG · 31781 Hameln",
                "BHW Bausparkasse AG, Zentrale",
            ][..],
        ),
        (
            Bank::UnionInvestment,
            &[
                "Union Investment Service Bank AG ·",
                "Union Investment Privatfonds GmbH ·",
            ][..],
        ),
        (
            Bank::BankOfScotland,
            &[
                "Bank of Scotland - Niederlassung Berlin",
                "Bank of Scotland • 10886 Berlin",
            ][..],
        ),
        (Bank::Atb, &["Amsterdam Trade Bank N.V"][..]),
        (Bank::Storebrand, &["Storebrand Livsforsikring AS"][..]),
        (Bank::Postbank, &["Deutsche Postbank AG"][..]),
        (Bank::Wuestenrot, &["Wüstenrot Bausparkasse AG"][..]),
        (Bank::Minveo, minveo::MARKS),
    ]
    .into_iter()
    .filter(|(_, marks)| has(marks))
    .map(|(bank, _)| bank)
    .collect();
    match banks[..] {
        [bank] => Some(bank),
        _ => None,
    }
}

/// Whether the document is a statement the app did not read, such as a
/// credit card's (US-79): never filed as a bank document.
fn looks_like_a_statement(lines: &[&str]) -> bool {
    lines.iter().any(|l| {
        l.starts_with("Kontoutskrift for")
            || l.starts_with("Kontoauszug Nr.")
            || l.starts_with("Kontoauszug Nummer")
            || l.starts_with("Saldo letzte Abrechnung")
            || l.starts_with("Ihre Abrechnung vom")
            || (l.starts_with("Kontostand am") && l.contains("Auszug Nr."))
            || *l == "K O N T O A U S Z U G"
            // 1822direkt's, in both its layouts.
            || l.starts_with("1822direkt-MEGA")
            || l.starts_with("1822direkt Monatlicher")
            // The small senders' (US-89).
            || l.starts_with("Umsatzverlauf seit dem")
            || l.starts_with("Auszugsnummer:")
            || *l == "Kontobewegungen"
            || *l == "PBNKDEFF"
            || *l == "Bauspar-IBAN:"
            // Minveo's, headed so on every page (US-85).
            || *l == "Vermögensstatus"
    }) || lines.windows(2).any(|pair| {
        // ING Diba's: "Girokonto Nummer 0123456789", then "Kontoauszug
        // Februar 2021".
        (pair[0].starts_with("Girokonto Nummer") || pair[0].starts_with("Extra-Konto Nummer"))
            && pair[1].starts_with("Kontoauszug")
    })
}

/// ATB's tax summary's heading, "Jahressteuerbescheinigung 2013": other
/// banks' documents mention theirs only in passing.
static ATB_TAX_SUMMARY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Jahressteuerbescheinigung \d{4}$").expect("a valid pattern"));

/// What the document is about, by the first of its marks found: a line
/// that starts with one, for the marks a document's heading has, else
/// anywhere in it. The marks of one sender's documents only count for
/// that sender's.
fn document_type(bank: Bank, lines: &[&str]) -> DocumentType {
    use DocumentType::*;
    if bank == Bank::Minveo {
        return minveo::document_type(lines);
    }
    let headed = |marks: &[&str]| lines.iter().any(|l| marks.iter().any(|m| l.starts_with(m)));
    let anywhere = |marks: &[&str]| lines.iter().any(|l| marks.iter().any(|m| l.contains(m)));
    // Union Investment's yearly papers of the depot begin with the
    // explanation of the tax summary among them.
    if bank == Bank::UnionInvestment && anywhere(&["Jahresabschluss-Unterlagen für Ihr UnionDepot"])
    {
        return DepotReport;
    }
    // Bank of Scotland's terms, by their titles: a line of them may start
    // with "Steuerbescheinigung".
    if bank == Bank::BankOfScotland
        && lines.iter().any(|l| {
            ["Bedingungen Tagesgeldkonto", "Grundlegende Informationen"].contains(l)
                || l.starts_with("Sonderbedingungen für die Teilnahme am Onlinebanking")
        })
    {
        return TermsAndConditions;
    }
    if headed(&[
        "Årsoppgave",
        "ÅRSOPPGAVE",
        "BEHOLDNINGSOPPGAVE",
        "Års- og realisasjonsoppgave",
        "Steuerbescheinigung",
        "Erläuterungen zur Steuerbescheinigung",
        "Erträgnisaufstellung für",
    ]) || bank == Bank::Atb && lines.iter().any(|l| ATB_TAX_SUMMARY.is_match(l))
    {
        TaxSummary
    } else if headed(&[
        "Entgeltaufstellung",
        "Statement of Fees",
        "Oversikt over totale kostnader",
        "Plattformhonorar - returprovisjon",
        "Forklaring av begreper i gebyroppgaven",
        "Kostenaufstellung zu Ihrem Direkt-Depot",
        "Information über die jährlichen Kosten",
    ]) {
        FeeStatement
    } else if (headed(&[
        "Halvårsoppgave",
        "Fondsoversikt pr.",
        "ENDRINGSMELDING NR.",
        "Beholdningsoversikt",
        "Kjære fondskunde",
        "Vedlagt følger halvårsrapport",
        "Jahresdepotauszug",
        "Depotauszug per",
    ]) || bank == Bank::Storebrand && anywhere(&["oversikt over pensjonsbeholdningen"]))
        && !headed(&["Transaksjonskvittering"])
    {
        DepotReport
    } else if headed(&[
        "M E L D I N G",
        "MELDING OM KREDITERING",
        "MELDING OM UTBETALING",
        "KREDITOPPGAVE",
        "Transaksjonskvittering",
        "Bekreftelse på utbetaling av utbytte",
        "Belastning av plattformhonorar",
        "Wertpapierabrechnung",
        "Storno der Ordernummer",
        "Order Streichung",
        "Ertragsgutschrift",
        "Ertragsthesaurierung",
        "*** Storno ***",
        // Storebrand's.
        "Kvittering egen pensjonskonto",
        "Bekreftelse ved fondsbytte",
    ]) || lines.contains(&"Vorabpauschale")
    {
        // ING Diba's settlement of the tax on a fund's gains is headed
        // "Vorabpauschale" alone; its letters about the tax have lines
        // starting with the word.
        TransactionNotice
    } else if anywhere(&[
        "Vi endrer renten",
        "Ny rente på lånet ditt",
        "die Sollzinssätze anpassen",
        // 1822direkt's, as the PDF reader reads their umlauts until 2008:
        // "Zinserh¨ohung" for "Zinserhöhung".
        "Zinsanpassung beim 1822direkt",
        "Zinserh¨ohung bei",
        "Wichtige Zinsinformation",
    ]) {
        InterestChange
    } else if headed(&[
        "Änderungsangebot",
        "Änderungen im DKB-Cash-Vertrag",
        "NY FINANSAVTALELOV",
        // HypoVereinsbank's letters, as the PDF reader reads their
        // umlauts: "¨nderung" for "Änderung", "f}r" for "für".
        "¨nderung unserer Allgemeinen",
        "¨nderung der Sonderbedingungen",
        "1) Anpassung der „Allgemeinen Geschäftsbedingungen“",
        // 1822direkt's.
        "Änderung der Allgemeinen Geschäftsbedingungen",
        "Neue Geschäftsbedingungen zum",
        "Neue Bedingungen für das Online-Banking",
        "Einführung der Echtzeit-Überweisung",
    ]) || anywhere(&[
        "ny og enklere prismodell",
        "Endring – ",
        "Vertragliche ¨nderungen bei",
    ]) {
        ChangeOfTerms
    } else if headed(&[
        "Allgemeine Geschäftsbedingungen",
        "Preisliste",
        "PRISLISTE",
        "Informationsbogen für",
        "Grundlegende vorvertragliche Informationen",
        "Unterrichtung von Verbrauchern",
        "AVTALEVILKÅR",
        "Kundeavtale",
    ]) {
        TermsAndConditions
    } else {
        Letter
    }
}

/// Each month's Norwegian and German name, in lower case.
const MONTHS: [[&str; 2]; 12] = [
    ["januar", "januar"],
    ["februar", "februar"],
    ["mars", "märz"],
    ["april", "april"],
    ["mai", "mai"],
    ["juni", "juni"],
    ["juli", "juli"],
    ["august", "august"],
    ["september", "september"],
    ["oktober", "oktober"],
    ["november", "november"],
    ["desember", "dezember"],
];

/// A date as bank documents print it, `07.06.2023`, `2025-05-22` or `14. desember
/// 2022` (Norwegian or German), as `YYYY-MM-DD`.
pub(super) const DATE: &str = r"(\d{1,2}\.\d{2}\.\d{4}|\d{4}-\d{2}-\d{2}|\d{1,2}\. ?\p{L}+ \d{4})";

/// The day the document was written, as its heading dates it: "Dato:
/// 31.05.2024", "Datum 22.04.2023", "(Version 1.3, Datum: 25.05.2022)",
/// "(Version 1.4, gültig ab 13.01.2022)"; and DNB's "Oslo, 14. desember
/// 2022", or a line that is a date and nothing else. The first such date, as
/// a document has it at its top. DKB's documents have none: the dates on
/// lines of their own there are when a change takes effect.
/// HypoVereinsbank's letters are dated by the day they were delivered,
/// "Zugestellt am: 02.03.2017 14:34:26", else by the month they are headed
/// with, "Mai 2018", as its first day.
/// 1822direkt's are dated as written in Frankfurt, "Frankfurt, 27. M¨arz
/// 2007", or on a line of their own, "20. Oktober 2017", whichever comes
/// first; else by the month they were written in, "Frankfurt, November
/// 2008", as its first day.
/// Of the small senders (US-89): BHW's by the date under the label "Datum";
/// Union Investment's and Wüstenrot's by the month, "Im Februar 2023", as
/// its first day, else by the first line that is a date written out, "31.
/// Dezember 2022"; Bank of Scotland's by their "Stand: 03.11.2009" or as written in
/// Berlin, "Berlin, 02.01.2014"; Storebrand's by the date under "Vår dato".
fn written_on(bank: Bank, lines: &[&str]) -> Option<String> {
    static LABELLED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        patterns(&[
            &format!(r"(?:^|\(|, )(?:Dato|Datum|Date):? {DATE}(?:\)|\s|$)"),
            &format!(r"\(Version [\d.]+, gültig ab {DATE}\)"),
            // A notice of a payment received: "Mottatt dato : 09.11.2022",
            // and from 2025 on "Oppgj.dato :      20251203".
            &format!(r"^Mottatt dato\s*:\s*{DATE}$"),
            r"^Oppgj\.dato\s*:\s*(\d{8})$",
        ])
    });
    static DNB: LazyLock<Vec<Regex>> =
        LazyLock::new(|| patterns(&[&format!(r"^{DATE}$"), &format!(r"^Oslo, {DATE}(?:\s|$)")]));
    static DELIVERED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"Zugestellt am: (\d{2}\.\d{2}\.\d{4})\b").expect("a valid pattern")
    });
    static FRANKFURT: LazyLock<Vec<Regex>> =
        LazyLock::new(|| patterns(&[&format!(r"\bFrankfurt, {DATE}$"), &format!(r"^{DATE}$")]));
    static FRANKFURT_MONTH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bFrankfurt, (\p{L}+) (\d{4})$").expect("a valid pattern"));
    if bank == Bank::Minveo {
        return minveo::written_on(lines);
    }
    if bank == Bank::Direkt1822 {
        // Until 2008 the PDF reader reads "März" as "M¨arz".
        let lines: Vec<String> = lines.iter().map(|l| l.replace("¨a", "ä")).collect();
        return lines
            .iter()
            .find_map(|line| {
                let captures = FRANKFURT.iter().find_map(|p| p.captures(line))?;
                iso_date(&captures[1])
            })
            .or_else(|| {
                lines.iter().find_map(|line| {
                    let captures = FRANKFURT_MONTH.captures(line)?;
                    let (first, _) = month_days(&captures[1], &captures[2])?;
                    Some(first.to_string())
                })
            });
    }
    if let Some(dated) = small_sender_written_on(bank, lines) {
        return dated;
    }
    if bank == Bank::Hvb {
        return lines
            .iter()
            .find_map(|line| iso_date(&DELIVERED.captures(line)?[1]))
            .or_else(|| lines.iter().find_map(|line| month_heading(line)));
    }
    let dated: &[Regex] = &LABELLED;
    let found = lines.iter().find_map(|line| {
        let mut patterns = dated.iter().chain(match bank {
            Bank::Dnb => DNB.iter(),
            // HypoVereinsbank's, 1822direkt's and some small senders' are
            // dated above.
            Bank::N26
            | Bank::Dkb
            | Bank::IngDiba
            | Bank::Hvb
            | Bank::Direkt1822
            | Bank::Bhw
            | Bank::UnionInvestment
            | Bank::BankOfScotland
            | Bank::Atb
            | Bank::Storebrand
            | Bank::Postbank
            | Bank::Wuestenrot
            | Bank::Minveo => [].iter(),
        });
        patterns
            .find_map(|pattern| pattern.captures(line))
            .and_then(|captures| iso_date(&captures[1]))
    });
    found.or_else(|| vps_date(lines))
}

/// The day a small sender's document was written, for those dated
/// otherwise than by [`written_on`]'s labels: `None` for the others,
/// `Some(None)` for one that prints no such date.
fn small_sender_written_on(bank: Bank, lines: &[&str]) -> Option<Option<String>> {
    // Written out: a line of digits alone may be a birth date.
    static WRITTEN_OUT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{1,2}\. \p{L}+ \d{4})$").expect("a valid pattern"));
    static IN_MONTH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^Im (\p{L}+) (\d{4})$").expect("a valid pattern"));
    static BANK_OF_SCOTLAND: LazyLock<Vec<Regex>> =
        LazyLock::new(|| patterns(&[&format!(r"^Stand: {DATE}$"), &format!(r"\bBerlin, {DATE}$")]));
    // The first date to start a line among the few after `label`, as the
    // values of a block of labels follow them.
    let under = |label: &str| {
        let at = lines.iter().position(|l| l.starts_with(label))?;
        lines
            .iter()
            .skip(at + 1)
            .take(6)
            .find_map(|line| iso_date(line.split_whitespace().next()?))
    };
    Some(match bank {
        Bank::Bhw => under("Datum"),
        Bank::Storebrand => under("Vår dato"),
        Bank::UnionInvestment | Bank::Wuestenrot => lines
            .iter()
            .find_map(|line| {
                let captures = IN_MONTH.captures(line)?;
                let (first, _) = month_days(&captures[1], &captures[2])?;
                Some(first.to_string())
            })
            .or_else(|| {
                lines
                    .iter()
                    .find_map(|line| iso_date(&WRITTEN_OUT.captures(line)?[1]))
            }),
        Bank::BankOfScotland => lines.iter().find_map(|line| {
            let captures = BANK_OF_SCOTLAND.iter().find_map(|p| p.captures(line))?;
            iso_date(&captures[1])
        }),
        _ => return None,
    })
}

/// The day the name of a document's file gives: at its end, as ING Diba
/// names its downloads, "Information_20161215.pdf" or
/// "Persoenliche_Nachricht_20221028_2.pdf", or as HypoVereinsbank named one,
/// right after a word: "AGB_Verbraucherrechte20140715.pdf"; or at its
/// start, as the owner names files, "2022-11-06 Selbstauskunft.pdf"; or
/// after "per", as DKB named its credit card statements,
/// "…_per_2010_04_22.pdf", "…_per_22_12_2008.pdf" or "…_per_21.08.2009.pdf"
/// (US-90). Of a file in a zip, by its own name, not its folders' (US-91).
pub fn file_date(file: &str) -> Option<String> {
    let file = file.rsplit('/').next().unwrap_or(file);
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(\d{4}-\d{2}-\d{2})[ _]|(?:_|\p{L})(\d{8})(?:_\d+)?\.pdf$")
            .expect("a valid pattern")
    });
    static PER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)_per_(?:(\d{4})_(\d{2})_(\d{2})|(\d{2})[_.](\d{2})[_.](\d{4}))\.pdf$")
            .expect("a valid pattern")
    });
    if let Some(c) = PER.captures(file) {
        let part = |i: usize| c.get(i).map_or("", |m| m.as_str());
        return match c.get(1) {
            Some(year) => iso_date(&format!("{}-{}-{}", year.as_str(), part(2), part(3))),
            None => iso_date(&format!("{}.{}.{}", part(4), part(5), part(6))),
        };
    }
    let captures = NAMED.captures(file)?;
    iso_date(captures.iter().skip(1).flatten().next()?.as_str())
}

/// The day a depot report shows the holdings of, if it gives none it was
/// written on: "per 30. juni 2023", or the last of the month for
/// "Beholdningsoversikt april 2024."
fn depot_date(lines: &[&str]) -> Option<String> {
    static PER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"\bper {DATE}")).expect("a valid pattern"));
    static MONTH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^Beholdningsoversikt (\p{L}+) (\d{4})\.?$").expect("a valid pattern")
    });
    lines.iter().find_map(|line| {
        if let Some(captures) = PER.captures(line) {
            return iso_date(&captures[1]);
        }
        let captures = MONTH.captures(line)?;
        let (_, last) = month_days(&captures[1], &captures[2])?;
        Some(last.to_string())
    })
}

/// The first day of the month a line names and nothing else: "Mai 2018".
fn month_heading(line: &str) -> Option<String> {
    static MONTH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\p{L}+) (\d{4})$").expect("a valid pattern"));
    let captures = MONTH.captures(line)?;
    let (first, _) = month_days(&captures[1], &captures[2])?;
    Some(first.to_string())
}

/// The first and the last day of the month named `name`, in Norwegian or
/// German, of `year`.
pub(super) fn month_days(name: &str, year: &str) -> Option<(time::Date, time::Date)> {
    super::month_days(year.parse().ok()?, month_number(name)?)
}

/// `patterns`, compiled.
fn patterns(patterns: &[&str]) -> Vec<Regex> {
    patterns
        .iter()
        .map(|pattern| Regex::new(pattern).expect("a valid pattern"))
        .collect()
}

/// The date of a notice of the securities register, VPS, that DNB sends:
/// its labels first ("ENDRINGSMELDING NR.", "Verdipapirkonto:", "Dato:"),
/// then their values in turn: "1-2022", "01260 3958757", "07.11.2022".
fn vps_date(lines: &[&str]) -> Option<String> {
    static NUMBERED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d+-\d{4}$").expect("a valid pattern"));
    let at = lines.iter().position(|l| NUMBERED.is_match(l))?;
    iso_date(lines.get(at + 2)?)
}

/// The last day of the year a tax summary covers: "Årsoppgave for 2022",
/// "ÅRSOPPGAVE 2023", "Års- og realisasjonsoppgave pr. 31.12.2024",
/// "für das Kalenderjahr 2016", "Erträgnisaufstellung für das Jahr 2021",
/// "Jahressteuerbescheinigung 2013", and "für den Zeitraum 01.01.2022 -
/// 11.11.2022" or "für den Zeitraum vom 01.01.2022 bis 31.12.2022".
fn year_end(lines: &[&str]) -> Option<String> {
    static YEAR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(?:Årsoppgave(?: for| verdipapirer)?|ÅRSOPPGAVE|BEHOLDNINGSOPPGAVE) (\d{4})\b|^Års- og realisasjonsoppgave pr\. \d{2}\.\d{2}\.(\d{4})|Kalenderjahr (\d{4})\b|Erträgnisaufstellung für das Jahr (\d{4})\b|für den Zeitraum (?:vom )?\d{2}\.\d{2}\.(\d{4}) (?:-|bis) |^(?:Jahres)?[Ss]teuerbescheinigung (\d{4})$",
        )
        .expect("a valid pattern")
    });
    lines.iter().find_map(|line| {
        let captures = YEAR.captures(line)?;
        let year = captures.iter().skip(1).flatten().next()?.as_str();
        Some(format!("{year}-12-31"))
    })
}

/// `text` as `YYYY-MM-DD`, if it is a date in one of the ways bank documents
/// print it.
pub(super) fn iso_date(text: &str) -> Option<String> {
    static NUMBERS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(?:(\d{1,2})\.(\d{2})\.(\d{4})|(\d{4})-(\d{2})-(\d{2})|(\d{4})(\d{2})(\d{2}))$",
        )
        .expect("a valid pattern")
    });
    static NAMED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{1,2})\. ?(\p{L}+) (\d{4})$").expect("a valid pattern"));
    let text = text.trim();
    let (year, month, day): (i32, u8, u8) = if let Some(c) = NUMBERS.captures(text) {
        let part = |i: usize| c.get(i).map(|m| m.as_str());
        let (day, month, year) = match (part(1), part(4), part(7)) {
            (Some(day), _, _) => (day, part(2)?, part(3)?),
            (_, Some(year), _) => (part(6)?, part(5)?, year),
            (_, _, year) => (part(9)?, part(8)?, year?),
        };
        (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)
    } else {
        let c = NAMED.captures(text)?;
        (c[3].parse().ok()?, month_number(&c[2])?, c[1].parse().ok()?)
    };
    let date =
        time::Date::from_calendar_date(year, time::Month::try_from(month).ok()?, day).ok()?;
    Some(date.to_string())
}

/// A month's number by its Norwegian or German name, in any case.
fn month_number(name: &str) -> Option<u8> {
    let name = name.trim().to_lowercase();
    MONTHS
        .iter()
        .position(|names| names.contains(&name.as_str()))
        .map(|index| index as u8 + 1)
}

/// The account the document is about: the only one it names, as its bank
/// prints account numbers. None if it names none, or several, as a tax
/// summary of all accounts does.
fn account(bank: Bank, lines: &[&str]) -> Option<AccountNumber> {
    static DNB: LazyLock<Regex> = LazyLock::new(|| {
        // "1227.08.00643", or "konto : 12265604461" in a notice of a payment
        // received, whose payer's "Fra konto" is not the owner's.
        Regex::new(r"\b(\d{4}\.\d{2}\.\d{5})\b|^(?:Til )?konto\s*:\s*(\d{11})\b")
            .expect("a valid pattern")
    });
    static IBAN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(DE\d{20})\b").expect("a valid pattern"));
    // A notice of a payment names the owner's account first of all as
    // theirs: "har vi overført til deres konto: 1227.08.00643".
    static OWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)deres konto\s*:\s*(\d{4}\.\d{2}\.\d{5})\b").expect("a valid pattern")
    });
    match bank {
        Bank::IngDiba => return ing_diba_account(lines),
        Bank::UnionInvestment => return union_depot(lines),
        Bank::Atb => return atb_account(lines),
        Bank::Minveo => return minveo::account(lines),
        // The accounts their letters name are not those KMyMoney has, or
        // not the owner's: BHW's name its contract and the account it debits.
        Bank::Bhw | Bank::BankOfScotland | Bank::Storebrand | Bank::Postbank | Bank::Wuestenrot => {
            return None;
        }
        Bank::Dnb | Bank::N26 | Bank::Dkb | Bank::Hvb | Bank::Direkt1822 => {}
    }
    if bank == Bank::Dnb
        && let Some(own) = lines.iter().find_map(|line| OWN.captures(line))
    {
        return Some(AccountNumber {
            number: own[1].to_string(),
            iban: None,
            depot: false,
        });
    }
    let mut numbers: Vec<AccountNumber> = Vec::new();
    let zero = |n: &AccountNumber| n.number.bytes().all(|b| b == b'0' || b == b'.');
    for line in lines {
        let found: Vec<AccountNumber> = match bank {
            Bank::Dnb => DNB
                .captures_iter(line)
                .filter_map(|c| c.iter().skip(1).flatten().next())
                .map(|m| AccountNumber {
                    number: m.as_str().to_string(),
                    iban: None,
                    depot: false,
                })
                .collect(),
            // ING Diba's and the small senders' are read before.
            _ => IBAN
                .captures_iter(line)
                .map(|c| AccountNumber {
                    number: c[1].to_string(),
                    iban: Some(c[1].to_string()),
                    depot: false,
                })
                .collect(),
        };
        for number in found.into_iter().filter(|n| !zero(n)) {
            let digits = |n: &AccountNumber| n.number.replace('.', "");
            if !numbers.iter().any(|known| digits(known) == digits(&number)) {
                numbers.push(number);
            }
        }
    }
    match <[_; 1]>::try_from(numbers) {
        Ok([only]) => Some(only),
        Err(_) => None,
    }
}

/// The depot a Union Investment document is about: "UnionDepot: 12345678",
/// not the Riester contract within it, "1234567801".
fn union_depot(lines: &[&str]) -> Option<AccountNumber> {
    static DEPOT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bUnionDepot:? (\d{8})\b").expect("a valid pattern"));
    let depot = lines.iter().find_map(|line| DEPOT.captures(line))?;
    Some(AccountNumber {
        number: depot[1].to_string(),
        iban: None,
        depot: false,
    })
}

/// The account an ATB document is about: the only one it names,
/// "9001-123456-100", as KMyMoney has it, without its dashes.
fn atb_account(lines: &[&str]) -> Option<AccountNumber> {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(\d{4})-(\d{6})-(\d{3})\b").expect("a valid pattern"));
    let mut numbers: Vec<String> = lines
        .iter()
        .flat_map(|line| NUMBER.captures_iter(line))
        .map(|c| format!("{}{}{}", &c[1], &c[2], &c[3]))
        .collect();
    numbers.sort();
    numbers.dedup();
    match <[_; 1]>::try_from(numbers) {
        Ok([only]) => Some(AccountNumber {
            number: only,
            iban: None,
            depot: false,
        }),
        Err(_) => None,
    }
}

/// The account an ING Diba document is about: the depot, for any document
/// that names it ("Direkt-Depot Nr.: 1234567890"), though its settlements
/// name the account the money went to as well; else the only IBAN it names,
/// printed in groups ("DE12 5001 0517 0123 4567 89") or not.
fn ing_diba_account(lines: &[&str]) -> Option<AccountNumber> {
    static DEPOT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"Direkt-Depot (?:Nr\.:?|Nummer) (\d{10})\b").expect("a valid pattern")
    });
    static IBAN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(DE\d{2}(?: ?\d{4}){4} ?\d{2})\b").expect("a valid pattern")
    });
    if let Some(depot) = lines.iter().find_map(|line| DEPOT.captures(line)) {
        return Some(AccountNumber {
            number: depot[1].to_string(),
            iban: None,
            depot: false,
        });
    }
    let mut ibans: Vec<String> = lines
        .iter()
        .flat_map(|line| IBAN.captures_iter(line))
        .map(|c| c[1].replace(' ', ""))
        .collect();
    ibans.sort();
    ibans.dedup();
    match <[_; 1]>::try_from(ibans) {
        Ok([only]) => Some(AccountNumber {
            number: only.clone(),
            iban: Some(only),
            depot: false,
        }),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_a_file_is_named_after_is_read_as_its_banks_name_their_files() {
        // As the owner names files, and as ING Diba names its downloads.
        assert_eq!(
            file_date("2022-11-06 Selbstauskunft.pdf").as_deref(),
            Some("2022-11-06")
        );
        assert_eq!(
            file_date("Information_20161215.pdf").as_deref(),
            Some("2016-12-15")
        );
        // As DKB named its credit card statements, in three layouts (US-90).
        assert_eq!(
            file_date("Kreditkartenabrechnung_4907xxxxxxxx4498_per_2010_04_22.pdf").as_deref(),
            Some("2010-04-22")
        );
        assert_eq!(
            file_date("Kreditkartenabrechnung_4907________4498_per_22_12_2008.pdf").as_deref(),
            Some("2008-12-22")
        );
        assert_eq!(
            file_date("Kreditkartenabrechnung_4907xxxxxxxx4498_per_21.08.2009.pdf").as_deref(),
            Some("2009-08-21")
        );
        assert_eq!(file_date("statements/x_per_2009_02_30.pdf"), None);
        assert_eq!(file_date("Kontoauszug.pdf"), None);
    }

    #[test]
    fn dates_are_read_as_bank_documents_print_them() {
        assert_eq!(iso_date("14. desember 2022").as_deref(), Some("2022-12-14"));
        assert_eq!(iso_date("1. März 2025").as_deref(), Some("2025-03-01"));
        assert_eq!(iso_date("24.februar 2025").as_deref(), Some("2025-02-24"));
        assert_eq!(iso_date("07.06.2023").as_deref(), Some("2023-06-07"));
        assert_eq!(iso_date("2025-05-22").as_deref(), Some("2025-05-22"));
        assert_eq!(iso_date("20251203").as_deref(), Some("2025-12-03"));
        assert_eq!(iso_date("31.02.2025"), None);
        assert_eq!(iso_date("12. Brumaire 2025"), None);
    }

    /// What `lines` of ING Diba, filed as `file`, are read as.
    fn read_as_ing_diba(lines: &[&str], file: &str) -> Option<(String, DocumentType)> {
        let mut all = lines.to_vec();
        all.push("ING-DiBa AG · Theodor-Heuss-Allee 2 · 60486 Frankfurt am Main");
        recognize(&all, file).map(|read| (read.date, read.document_type))
    }

    #[test]
    fn a_settlement_headed_vorabpauschale_is_a_transaction_notice_a_letter_about_it_is_not() {
        assert_eq!(
            read_as_ing_diba(&["Vorabpauschale", "Datum: 28.01.2022"], "x.pdf"),
            Some(("2022-01-28".into(), DocumentType::TransactionNotice))
        );
        assert_eq!(
            read_as_ing_diba(
                &["Vorabpauschale:", "Ab 2018 wird sie jährlich ermittelt."],
                "Information_20181113.pdf"
            ),
            Some(("2018-11-13".into(), DocumentType::Letter))
        );
    }

    #[test]
    fn a_tax_summary_of_part_of_a_year_is_dated_at_that_years_end() {
        assert_eq!(
            read_as_ing_diba(
                &[
                    "Steuerbescheinigung",
                    "werden für den Zeitraum 01.01.2022 - 11.11.2022 folgende",
                ],
                "Jahressteuerbescheinigung_20230306.pdf"
            ),
            Some(("2022-12-31".into(), DocumentType::TaxSummary))
        );
    }

    #[test]
    fn a_letter_naming_the_owners_n26_account_is_no_document_of_n26() {
        let lines = [
            "BHW Bausparkasse AG",
            "31781 Hameln",
            "Zudem bitte ich sie meine Bankverbindung bei der N26 Bank zu ändern.",
        ];
        assert_eq!(recognize(&lines, "2022-11-11 Umzug.pdf"), None);
    }

    #[test]
    fn a_letter_naming_the_owners_account_at_another_bank_is_left_to_file() {
        let lines = [
            "BHW Bausparkasse AG · 31781 Hameln",
            "Datum",
            "27.12.2019",
            "IBAN: DE34 5001 0517 0123 4567 89",
            "ING-DiBa AG, Frankfurt",
        ];
        assert_eq!(recognize(&lines, "x.pdf"), None);
    }

    #[test]
    fn a_form_for_a_bank_the_app_does_not_know_naming_ing_diba_is_no_document_of_it() {
        let lines = [
            "Änderung des Referenzkontos",
            "IBAN",
            "INGDDEFFXXX",
            "ING-DiBa",
            "N26 Bank",
        ];
        assert_eq!(
            recognize(&lines, "2022-09-14 Änderung Referenzkonto.pdf"),
            None
        );
    }

    #[test]
    fn union_investments_papers_are_dated_by_their_month_not_by_a_birth_date() {
        let lines = [
            "Union Investment Privatfonds GmbH · 60621 Frankfurt am Main",
            "Im Februar 2024",
            "Geburtsdatum",
            "08.12.1970",
        ];
        assert_eq!(
            recognize(&lines, "x.pdf").map(|read| read.date),
            Some("2024-02-01".into())
        );
    }

    #[test]
    fn a_document_naming_several_accounts_is_about_none_of_them() {
        let lines = [
            "1226.56.04461 Pluss brukskonto 1.000,00",
            "1227.08.00643 Sparekonto 2.000,00",
        ];
        assert_eq!(account(Bank::Dnb, &lines), None);
        assert_eq!(
            account(Bank::Dnb, &lines[..1]),
            Some(AccountNumber {
                number: "1226.56.04461".into(),
                iban: None,
                depot: false,
            })
        );
    }

    #[test]
    fn a_payers_account_is_not_the_owners() {
        let lines = [
            "Til konto  :      12265604461",
            "Fra konto  :      46125910467",
        ];
        assert_eq!(
            account(Bank::Dnb, &lines).map(|a| a.number),
            Some("12265604461".into())
        );
    }
}
