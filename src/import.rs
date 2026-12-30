//! Importing a recognized statement (US-23): its transactions, read from the
//! PDF with the dates, amounts, statement texts and other facts it prints, and
//! its number and balances. One importer per kind of statement; a kind
//! without one is only filed.

mod again;
mod continuity;
mod depot;
pub(crate) mod depot_booking;
mod depot_documents;
mod depot_import;
mod depot_mismatch;
mod direkt1822;
mod dkb;
mod dnb;
mod dnb_ask;
mod dnb_funds;
mod dnb_vps;
mod flags;
mod hvb;
mod ing;
mod ing_depot;
mod ing_notices;
mod layout;
mod minveo;
mod n26;
mod printed_price;
mod securities;
mod small_senders;
mod standing;
mod store;
mod union_depot;
mod union_statements;
mod units;
mod whole_history;

pub use again::{Interpreted, pending as read_again_pending, read_again, to_read_again};
pub(crate) use dnb_funds::{Fact as DnbFact, Shares};
pub use flags::{accept, take_back};
pub(crate) use n26::other_party as n26_other_party;
pub(crate) use standing::{Candidate, set_aside};
pub(crate) use store::catch_up;
pub use store::{
    Import, flagged, import_filed, import_of, list_flagged, not_imported, not_imported_count,
};
pub(crate) use union_statements::{Booking as UnionBooking, Fact as UnionFact};

use std::sync::LazyLock;

use my_money_types::{Facts, ImportProblem, Money};

use crate::history::LAST_DAY;

/// What the PDF `pdf` says, if it is one of VPS's documents of the ASK's
/// shares (US-55): `None` if it is not, or cannot be read; `Some(None)` if
/// it is one that cannot be read in full.
pub(crate) fn vps_facts(pdf: &[u8]) -> Option<Option<Vec<DnbFact>>> {
    let texts: Vec<String> = layout::rows(pdf)?.iter().map(|row| row.text()).collect();
    let rows: Vec<&str> = texts.iter().map(String::as_str).collect();
    dnb_vps::read(&rows)
}

/// What the PDF `pdf` says, if it is one of Union Investment's yearly
/// statements of a UnionDepot (US-56): `None` if it is not, or cannot be
/// read; `Some(None)` if it is one that cannot be read in full.
pub(crate) fn union_facts(pdf: &[u8]) -> Option<Option<Vec<UnionFact>>> {
    let lines = crate::recognition::lines_of(pdf)?;
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    union_statement_facts(&lines)
}

/// [`union_facts`] of a statement's `lines`.
pub(crate) fn union_statement_facts(lines: &[&str]) -> Option<Option<Vec<UnionFact>>> {
    let of_union = lines
        .iter()
        .any(|line| line.starts_with("Union Investment Service Bank AG"))
        && lines.iter().any(|line| line.starts_with("UnionDepot"));
    if !of_union {
        return None;
    }
    match union_statements::read(lines) {
        Some(facts) if facts.is_empty() => None,
        read => Some(read),
    }
}

use crate::recognition::Bank;
#[cfg(test)]
pub(crate) use dnb_vps::read as dnb_vps_read;

/// What an importer read of a statement, or why it could not read all of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The importer and its version, as recorded with the statement (US-28).
    pub importer: &'static str,
    pub result: Result<StatementRead, ImportProblem>,
}

/// A statement read in full.
#[derive(Debug, Clone, PartialEq)]
pub struct StatementRead {
    /// The statement's number, as printed.
    pub number: Option<i64>,
    pub opening: Money,
    pub closing: Money,
    /// In the order printed.
    pub transactions: Vec<PrintedTransaction>,
    /// What the depot beside the account holds at the statement's end, as
    /// a statement of a depot's cash account prints it (US-82); none for
    /// any other.
    pub holdings: Vec<Holding>,
}

/// A security in a depot at a statement's end, as printed (US-82).
#[derive(Debug, Clone, PartialEq)]
pub struct Holding {
    pub isin: String,
    pub wkn: String,
    pub name: String,
    /// Millionths of a unit.
    pub units: i64,
    /// The currency its price is in, its own.
    pub currency: String,
    /// One unit's price that day, as an exact fraction: numerator and
    /// denominator.
    pub price: (i64, i64),
}

impl StatementRead {
    /// By how much its closing balance differs from its opening balance plus
    /// all its transactions, those before the cutover too, which are not
    /// imported: 0 if it is complete (US-31).
    pub fn difference(&self) -> i64 {
        let transactions: i64 = self.transactions.iter().map(|t| t.amount).sum();
        self.closing.amount - self.opening.amount - transactions
    }

    /// Why it most likely does not add up (US-34), from the difference
    /// alone; `None` if it does. A transaction read with the wrong sign is
    /// off by twice its amount, one read twice by its amount once; the
    /// first transaction to fit is named.
    pub fn likely_misread(&self) -> Option<LikelyMisread<'_>> {
        let difference = self.difference();
        if difference == 0 {
            return None;
        }
        let fits = |times: i64| {
            self.transactions
                .iter()
                .find(|transaction| -times * transaction.amount == difference)
        };
        Some(
            fits(2)
                .map(LikelyMisread::WrongSign)
                .or_else(|| fits(1).map(LikelyMisread::ReadTwice))
                .unwrap_or(LikelyMisread::NotRead),
        )
    }

    /// Its balance on the last day of the history: its opening balance plus
    /// its transactions booked up to then, for one starting before the
    /// cutover (US-33).
    pub fn at_cutover(&self) -> i64 {
        let before: i64 = self
            .transactions
            .iter()
            .filter(|t| t.booking_date.as_str() <= LAST_DAY)
            .map(|t| t.amount)
            .sum();
        self.opening.amount + before
    }
}

/// Why a statement most likely does not add up (US-34).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LikelyMisread<'a> {
    /// This transaction was read with the wrong sign.
    WrongSign(&'a PrintedTransaction),
    /// This transaction was read twice.
    ReadTwice(&'a PrintedTransaction),
    /// A transaction was not read.
    NotRead,
}

/// One transaction as the statement prints it: its facts.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PrintedTransaction {
    /// `YYYY-MM-DD`.
    pub booking_date: String,
    /// In the account's currency, negative for money out.
    pub amount: i64,
    /// Every line of its description, in order.
    pub statement_text: String,
    /// The other dates it prints, and what the importer picks out of its
    /// text where it can do so reliably.
    pub facts: Facts,
}

/// Every importer there is, as recorded with a statement none of them reads:
/// it is read again once there are others.
static IMPORTERS: LazyLock<String> = LazyLock::new(|| OWN_IMPORTERS.join(" "));

/// The importers that import what they read (US-23): DNB's, N26's, DKB's,
/// BHW's (US-81) and Minveo's (US-82).
const OWN_IMPORTERS: [&str; 5] = [
    dnb::IMPORTER,
    n26::IMPORTER,
    dkb::IMPORTER,
    small_senders::BHW,
    minveo::IMPORTER,
];

/// What the importer of `pdf`'s kind of statement reads of it; `None` if
/// there is no importer for it.
pub fn read(pdf: &[u8]) -> Option<Reading> {
    let rows = layout::rows(pdf)?;
    dnb::read(&rows)
        .or_else(|| n26::read(&rows))
        .or_else(|| dkb::read(&rows))
        .or_else(|| small_senders::read_bhw(&rows))
        .or_else(|| minveo::read(&rows))
}

/// Whether `importer` is one of the app's own, which import what they read
/// (US-23); the others only read statements for the check against KMyMoney.
pub fn imports(importer: &str) -> bool {
    OWN_IMPORTERS.contains(&importer)
}

/// What `pdf`, a statement of `bank` as the recognizer found, reads as for
/// the check against KMyMoney (US-29, US-63): by the app's importer of the
/// bank, or by the reader of the statements the app only files, of the
/// banks the owner no longer uses; `None` if there is none for it.
pub fn read_any(pdf: &[u8], bank: Bank) -> Option<Reading> {
    let rows = layout::rows(pdf)?;
    match bank {
        Bank::Dnb => dnb::read(&rows),
        Bank::N26 => n26::read(&rows),
        Bank::Dkb => dkb::read(&rows),
        Bank::IngDiba => ing::read(&rows),
        Bank::Hvb => hvb::read(&rows),
        Bank::Direkt1822 => direkt1822::read(&rows),
        Bank::Bhw | Bank::BankOfScotland | Bank::Atb | Bank::Postbank | Bank::Wuestenrot => {
            small_senders::read(&rows)
        }
        Bank::Minveo => minveo::read(&rows),
        Bank::UnionInvestment | Bank::Storebrand => None,
    }
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping, clippy::mistyped_literal_suffixes)]
mod tests {
    use super::*;
    use crate::test_app::{changed, sample};

    fn nok(amount: i64) -> Money {
        Money {
            currency: "NOK".into(),
            amount,
        }
    }

    fn read_in_full(pdf: &[u8]) -> StatementRead {
        let reading = read(pdf).expect("an importer for it");
        assert_eq!(reading.importer, "dnb-2");
        reading.result.expect("read in full")
    }

    /// A line as the sample prints it, with all three dates and the archive
    /// reference.
    fn line(
        use_: &str,
        booking: &str,
        amount: i64,
        text: &str,
        archive: &str,
    ) -> PrintedTransaction {
        PrintedTransaction {
            booking_date: booking.into(),
            amount,
            statement_text: text.into(),
            facts: Facts {
                date_of_use: Some(use_.into()),
                value_date: Some(booking.into()),
                archive_reference: Some(archive.into()),
                ..Facts::default()
            },
        }
    }

    #[test]
    fn a_dnb_current_account_statement_is_read_with_its_number_and_balances() {
        let read = read_in_full(&sample("dnb-current"));

        assert_eq!(read.number, Some(1));
        assert_eq!(read.opening, nok(12_345_67));
        assert_eq!(read.closing, nok(33_952_25));
        assert_eq!(read.transactions.len(), 18);
    }

    #[test]
    fn money_out_and_money_in_are_told_apart_by_their_column() {
        let read = read_in_full(&sample("dnb-current"));
        let amounts: Vec<i64> = read.transactions.iter().map(|t| t.amount).collect();

        assert_eq!(
            amounts,
            [
                -43_00, -295_00, -100_00, -400_00, -898_00, -50_00, -70_12, -10_000_00, 898_00,
                -245_58, 42_683_21, 529_00, -15_000_00, 11_500_00, -6_144_32, -209_70, -75_00,
                -472_91,
            ]
        );
        // Opening balance and transactions give the closing balance.
        assert_eq!(12_345_67 + amounts.iter().sum::<i64>(), 33_952_25);
    }

    #[test]
    fn every_kind_of_line_keeps_its_dates_its_whole_text_and_its_archive_reference() {
        let read = read_in_full(&sample("dnb-current"));
        let t = &read.transactions;

        // A card payment, paid through Vipps.
        assert_eq!(
            t[0],
            line(
                "2025-01-01",
                "2025-01-03",
                -43_00,
                "Visa\nVipps:troms Billett",
                "785113770"
            )
        );
        // The card's fee.
        assert_eq!(
            t[1].statement_text,
            "Visa-kostnad\nÅrspris Kort Med Visa - 2025"
        );
        // A payment by Vipps, a transfer to another person.
        assert_eq!(
            t[5].statement_text,
            "Overføring\nOla Hansen\nTpp: Vipps Mobilepay AS"
        );
        // A transfer between own accounts.
        assert_eq!(
            t[7],
            line(
                "2025-01-17",
                "2025-01-17",
                -10_000_00,
                "Kontoregulering nr. 325\nOverføring Mellom Egne Konti",
                "785113777"
            )
        );
        // Salary.
        assert_eq!(
            t[10],
            line(
                "2025-01-24",
                "2025-01-24",
                42_683_21,
                "Lønn\nEksempel Arbeid AS",
                "785113780"
            )
        );
        // A loan's instalment, over five lines.
        assert_eq!(
            t[14].statement_text,
            "Lån\nLån 1234.09.08731\nAvdrag Kr 2.355,95\nRenter Kr 3.723,37\nOmk. Kr 65,00"
        );
        // A KID on a line of its own, further in.
        assert_eq!(
            t[17].statement_text,
            "Giro nr. 329\nIshavskraft AS\nAvtalegiro\n323006101296777"
        );
    }

    #[test]
    fn a_description_goes_on_over_a_page_break() {
        let read = read_in_full(&sample("dnb-current"));
        let transfer = &read.transactions[13];

        assert_eq!(
            transfer.statement_text,
            "Overførsel utland nr.7099647\nKari Nordmann\nEur 1.000,00"
        );
        assert_eq!(
            transfer.facts.original,
            Some(Money {
                currency: "EUR".into(),
                amount: 1_000_00
            })
        );
    }

    #[test]
    fn a_card_payment_in_another_currency_keeps_its_amount_there_and_the_rate() {
        let read = read_in_full(&sample("dnb-current"));
        let payment = &read.transactions[9];

        assert_eq!(
            payment.statement_text,
            "Visa\nEur 20,22 Ticketingpayments\nValutakurs: 12,1454"
        );
        assert_eq!(
            payment.facts.original,
            Some(Money {
                currency: "EUR".into(),
                amount: 20_22
            })
        );
        assert_eq!(payment.facts.exchange_rate.as_deref(), Some("12.1454"));
        // In the account's own currency there is no other amount.
        assert_eq!(read.transactions[0].facts.original, None);
    }

    #[test]
    fn only_a_card_payment_or_a_transfer_abroad_has_an_amount_in_another_currency() {
        // A transfer's payee that looks like an amount in some currency.
        let pdf = changed("dnb-current", "Ola Hansen", "Ola 123,00");

        let read = read_in_full(&pdf);

        assert_eq!(
            read.transactions[5].statement_text.lines().nth(1),
            Some("Ola 123,00")
        );
        assert_eq!(read.transactions[5].facts.original, None);
    }

    #[test]
    fn a_reference_is_picked_out() {
        let read = read_in_full(&sample("dnb-current"));

        assert_eq!(
            read.transactions[8].facts.reference.as_deref(),
            Some("22553607")
        );
        assert_eq!(read.transactions[0].facts.reference, None);
    }

    #[test]
    fn a_line_the_importer_does_not_understand_leaves_the_statement_unread() {
        // The first card payment's booking date misprinted.
        let pdf = changed("dnb-current", "03.01.25", "O3.01.25");

        let reading = read(&pdf).unwrap();

        match reading.result {
            Err(ImportProblem::Line(line)) => assert!(line.starts_with("01.01.25 O3.01.25 Visa")),
            other => panic!("read as {other:?}"),
        }
    }

    #[test]
    fn a_layout_the_importer_does_not_know_leaves_the_statement_unread() {
        let pdf = changed("dnb-current", "Ut av konto", "Ut av kunto");

        assert_eq!(read(&pdf).unwrap().result, Err(ImportProblem::Layout));
    }

    #[test]
    fn a_statement_without_transactions_is_read_with_none() {
        let read = read_in_full(&sample("dnb-brukskonto-empty"));

        assert_eq!(
            (read.number, read.opening, read.closing, read.transactions),
            (Some(9), nok(0), nok(0), vec![])
        );
    }

    /// A transaction's booking date, amount and statement text.
    type Booked<'a> = (&'a str, i64, &'a str);

    /// What `read` gives of a statement: its number, balances, and each
    /// transaction's booking date, amount and statement text.
    fn summary(read: &StatementRead) -> (Option<i64>, i64, i64, Vec<Booked<'_>>) {
        (
            read.number,
            read.opening.amount,
            read.closing.amount,
            read.transactions
                .iter()
                .map(|t| (t.booking_date.as_str(), t.amount, t.statement_text.as_str()))
                .collect(),
        )
    }

    #[test]
    fn a_dnb_sparekonto_pluss_statement_over_a_year_is_read() {
        let read = read_in_full(&sample("dnb-savings"));

        assert_eq!(
            summary(&read),
            (
                Some(1),
                100_000_00,
                152_250_00,
                vec![
                    (
                        "2025-04-01",
                        50_000_00,
                        "Kontoregulering nr. 301\nMobil Overføring"
                    ),
                    ("2025-09-11", 1_200_000_00, "Lån"),
                    (
                        "2025-09-11",
                        -1_250_000_00,
                        "Giro\nEksempel Eiendomsmegling AS"
                    ),
                    ("2025-12-31", 52_250_00, "Renter"),
                ]
            )
        );
    }

    #[test]
    fn a_dnb_sparekonto_statement_is_read() {
        let read = read_in_full(&sample("dnb-sparekonto"));

        assert_eq!(
            summary(&read),
            (
                Some(1),
                100_000_00,
                152_250_00,
                vec![
                    (
                        "2025-06-30",
                        -3_120_45,
                        "Kontoregulering nr. 302\nOverføring Mellom Egne Konti"
                    ),
                    (
                        "2025-07-22",
                        170_000_00,
                        "Kontoregulering nr.1234567\nDNB Bank Asa\n7654321"
                    ),
                    (
                        "2025-10-02",
                        -120_000_00,
                        "Overføring innland nr. 303\nKari Nordmann"
                    ),
                    ("2025-12-31", 5_370_45, "Renter"),
                ]
            )
        );
    }

    #[test]
    fn a_dnb_fastrenteinnskudd_statement_of_a_new_account_is_read() {
        let read = read_in_full(&sample("dnb-fastrente"));

        assert_eq!(
            summary(&read),
            (
                Some(1),
                0,
                76_538_63,
                vec![
                    (
                        "2025-06-07",
                        75_000_00,
                        "Overføring innland\nKari Nordmann\nFastrenteinnskudd"
                    ),
                    ("2025-12-01", 1_538_63, "Renter"),
                ]
            )
        );
    }

    #[test]
    fn credited_interest_keeps_its_value_date_in_the_next_year() {
        let read = read_in_full(&sample("dnb-savings"));

        let mut interest = line("2025-12-31", "2025-12-31", 52_250_00, "Renter", "122897000");
        interest.facts.value_date = Some("2026-01-01".into());
        assert_eq!(read.transactions[3], interest);
    }

    fn eur(amount: i64) -> Money {
        Money {
            currency: "EUR".into(),
            amount,
        }
    }

    fn n26_read_in_full(pdf: &[u8]) -> StatementRead {
        let reading = read(pdf).expect("an importer for it");
        assert_eq!(reading.importer, "n26-1");
        reading.result.expect("read in full")
    }

    #[test]
    fn an_n26_statement_is_read_with_its_number_balances_and_amounts() {
        let read = n26_read_in_full(&sample("n26"));

        assert_eq!(read.number, Some(1));
        assert_eq!(read.opening, eur(1_000_00));
        assert_eq!(read.closing, eur(1_114_01));
        let amounts: Vec<i64> = read.transactions.iter().map(|t| t.amount).collect();
        assert_eq!(
            amounts,
            [
                -98_00, -23_45, -29_64, 1_500_00, -250_00, -34_90, -500_00, -450_00
            ]
        );
    }

    #[test]
    fn every_kind_of_n26_line_keeps_its_whole_text_and_its_value_date() {
        let read = n26_read_in_full(&sample("n26"));
        let lines: Vec<(&str, Option<&str>, &str)> = read
            .transactions
            .iter()
            .map(|t| {
                (
                    t.booking_date.as_str(),
                    t.facts.value_date.as_deref(),
                    t.statement_text.as_str(),
                )
            })
            .collect();

        assert_eq!(
            lines,
            [
                // A direct debit, the other party's name over two lines.
                (
                    "2025-01-02",
                    Some("2025-01-02"),
                    "Sektion Musterstadt des Deutschen Alpenvereins\n(DAV) e. V.\nLastschriften\n\
                     IBAN: DE22100100100000012345 • BIC: PBNKDEFFXXX\n123456 - Beitrag 2025"
                ),
                // A card payment.
                (
                    "2025-01-04",
                    Some("2025-01-04"),
                    "REWE Markt GmbH\nMastercard • Lebensmittel"
                ),
                // A card payment in another currency.
                (
                    "2025-01-08",
                    Some("2025-01-08"),
                    "REMA 1000 TROMSO\nMastercard • Lebensmittel\n\
                     Ursprungsbetrag 348.15 NOK | Wechselkurs 0.08514"
                ),
                // An incoming transfer.
                (
                    "2025-01-13",
                    Some("2025-01-13"),
                    "Max Mustermann\nGutschriften\n\
                     IBAN: DE33100110012600000099 • BIC: NTSBDEB1XXX\nUmbuchung"
                ),
                // An outgoing transfer.
                (
                    "2025-01-15",
                    Some("2025-01-15"),
                    "Erika Musterfrau\nBelastungen\n\
                     IBAN: DE44700905000001234567 • BIC: GENODEF1S04\nAuto Versicherung"
                ),
                // A direct debit, its reference over two lines.
                (
                    "2025-01-21",
                    Some("2025-01-21"),
                    "PayPal Europe S.a.r.l. et Cie S.C.A\nLastschriften\n\
                     IBAN: LU00999000123456789X • BIC: PPLXLUL2\n\
                     1000000000001/PP.1234.PP/. Beispiel Laden, Ihr Einkauf bei\nBeispiel Laden"
                ),
                // A transfer with no kind and no IBAN.
                (
                    "2025-01-24",
                    Some("2025-01-24"),
                    "\"TransferWise Europe SA\"\nquote-12345678 P87654321"
                ),
                // On the next page.
                (
                    "2025-01-31",
                    Some("2025-01-31"),
                    "Bausparkasse Beispiel AG\nLastschriften\n\
                     IBAN: DE55254102001234567890 • BIC: BHWBDE2HXXX\nBSP1234567890KAIJ-25"
                ),
            ]
        );
    }

    /// The facts of the N26 sample's `index`th transaction.
    fn n26_facts(index: usize) -> Facts {
        n26_read_in_full(&sample("n26")).transactions[index]
            .facts
            .clone()
    }

    #[test]
    fn an_n26_direct_debit_keeps_the_other_party_the_kind_iban_bic_and_reference() {
        let facts = n26_facts(0);

        assert_eq!(
            facts,
            Facts {
                value_date: Some("2025-01-02".into()),
                // Its name over two lines, as one.
                other_party: Some(
                    "Sektion Musterstadt des Deutschen Alpenvereins (DAV) e. V.".into()
                ),
                kind: Some("Lastschriften".into()),
                iban: Some("DE22100100100000012345".into()),
                bic: Some("PBNKDEFFXXX".into()),
                reference: Some("123456 - Beitrag 2025".into()),
                ..Facts::default()
            }
        );
    }

    #[test]
    fn an_n26_transfer_keeps_its_kind() {
        assert_eq!(n26_facts(3).kind.as_deref(), Some("Gutschriften"));
        assert_eq!(n26_facts(4).kind.as_deref(), Some("Belastungen"));
    }

    #[test]
    fn an_n26_reference_over_two_lines_is_kept_as_one() {
        assert_eq!(
            n26_facts(5).reference.as_deref(),
            Some("1000000000001/PP.1234.PP/. Beispiel Laden, Ihr Einkauf bei Beispiel Laden")
        );
    }

    #[test]
    fn an_n26_card_payment_keeps_the_banks_category_but_has_no_iban_or_reference() {
        let facts = n26_facts(1);

        assert_eq!(
            facts,
            Facts {
                value_date: Some("2025-01-04".into()),
                other_party: Some("REWE Markt GmbH".into()),
                kind: Some("Mastercard".into()),
                bank_category: Some("Lebensmittel".into()),
                ..Facts::default()
            }
        );
    }

    #[test]
    fn an_n26_card_payment_in_another_currency_keeps_its_amount_there_and_the_rate() {
        let facts = n26_facts(2);

        assert_eq!(
            facts.original,
            Some(Money {
                currency: "NOK".into(),
                amount: 348_15
            })
        );
        assert_eq!(facts.exchange_rate.as_deref(), Some("0.08514"));
        assert_eq!(facts.reference, None);
    }

    #[test]
    fn an_n26_transfer_without_a_kind_or_an_iban_keeps_only_its_other_party() {
        let facts = n26_facts(6);

        assert_eq!(
            facts,
            Facts {
                value_date: Some("2025-01-24".into()),
                other_party: Some("\"TransferWise Europe SA\"".into()),
                ..Facts::default()
            }
        );
    }

    #[test]
    fn an_n26_balance_of_nothing_is_read_without_its_sign() {
        let read = n26_read_in_full(&changed("n26", "+1.000,00", "     0,00"));

        assert_eq!(read.opening, eur(0));
    }

    #[test]
    fn an_n26_line_the_importer_does_not_understand_leaves_the_statement_unread() {
        for (from, to, line) in [
            // A misprinted booking date.
            ("02.01.2025", "O2.01.2025", "Sektion Musterstadt"),
            // An amount without its sign.
            ("-23,45", " 23,45", "REWE Markt GmbH"),
            // A transaction without its value date: the next one starts
            // while it is still going on.
            (
                "Wertstellung 21.01.2025",
                "Wertstelling 21.01.2025",
                "\"TransferWise Europe SA\"",
            ),
        ] {
            let reading = read(&changed("n26", from, to)).unwrap();

            match reading.result {
                Err(ImportProblem::Line(text)) => assert!(text.starts_with(line), "{text}"),
                other => panic!("{from}: read as {other:?}"),
            }
        }
    }

    #[test]
    fn an_n26_layout_the_importer_does_not_know_leaves_the_statement_unread() {
        for (from, to) in [
            // The table's head.
            ("Verbuchungsdatum", "Verbuchungsdatun"),
            // The balances.
            ("Dein neuer Kontostand", "Dein neuer Kontosaldo"),
        ] {
            let reading = read(&changed("n26", from, to)).unwrap();

            assert_eq!(reading.result, Err(ImportProblem::Layout), "{from}");
        }
    }

    #[test]
    fn what_is_not_a_pdf_is_not_read() {
        assert_eq!(read(b"not a PDF"), None);
    }

    fn dkb_read_in_full(pdf: &[u8]) -> StatementRead {
        let reading = read(pdf).expect("an importer for it");
        assert_eq!(reading.importer, "dkb-2");
        reading.result.expect("read in full")
    }

    /// Each transaction's booking date, amount and statement text.
    fn booked(read: &StatementRead) -> Vec<Booked<'_>> {
        summary(read).3
    }

    #[test]
    fn a_dkb_statement_in_the_layout_from_october_2023_is_read() {
        let read = dkb_read_in_full(&sample("dkb-new"));

        assert_eq!(
            (read.number, &read.opening, &read.closing),
            (Some(6), &eur(1_000_00), &eur(970_00))
        );
        assert_eq!(
            booked(&read),
            [
                // An incoming transfer, in the column "Betrag Haben".
                (
                    "2023-07-14",
                    250_00,
                    "Zahlungseingang\nMax Mustermann Umbuchung\n1f2ebea5045e4b61b965c990f12c8f9b"
                ),
                // An outgoing transfer, in the column "Betrag Soll".
                (
                    "2023-08-01",
                    -200_00,
                    "Überweisung\nErika Musterfrau Unterkunft Lofoten DATUM 30.07.2023,\n22.03 UHR"
                ),
                // A card payment.
                (
                    "2023-08-21",
                    -12_80,
                    "Kartenzahlung\nROVERETO SUD/MARCO DI ROVE//IT 2023-08-19T16:42\n\
                     Debitk.35 2099-12 Zahl.System VISA Debit"
                ),
                // Card payments in another currency.
                (
                    "2023-10-02",
                    -30_72,
                    "Kartenzahlung FW\nBEISPIEL.COM/HTTPSBEISPIEL./CA/US\n\
                     2023-09-30T00:23 Debitk.35 2099-12 Original 31,73 USD\n\
                     1 Euro=1,05555560 USD Einsatzentgelt 0,66 EUR\nZahl.System VISA Debit"
                ),
                (
                    "2023-10-02",
                    -36_48,
                    "Kartenzahlung onl FW\nBEISPIEL.SHOP...PRAHA/PRAHA/../CZ 2023-09-29T00:28\n\
                     Debitk.35 2099-12 Original 37,99 USD 1 Euro=1,06226840\n\
                     USD Einsatzentgelt 0,72 EUR Zahl.System VISA Debit"
                ),
                // The quarter's settlement of nothing moves no money: left
                // out.
            ]
        );
    }

    #[test]
    fn a_dkb_card_payment_keeps_its_kind_and_when_the_card_was_used() {
        let read = dkb_read_in_full(&sample("dkb-new"));

        assert_eq!(
            read.transactions[2].facts,
            Facts {
                date_of_use: Some("2023-08-19".into()),
                kind: Some("Kartenzahlung".into()),
                ..Facts::default()
            }
        );
        assert_eq!(
            read.transactions[0].facts.kind.as_deref(),
            Some("Zahlungseingang")
        );
        assert_eq!(read.transactions[0].facts.date_of_use, None);
    }

    #[test]
    fn a_dkb_card_payment_in_another_currency_keeps_its_amount_there_the_rate_and_the_fee() {
        // The rate in euros for one of the other currency, as the other
        // banks' are, though DKB prints it the other way round.
        let read = dkb_read_in_full(&sample("dkb-new"));

        for (at, kind, used, original, rate, fee) in [
            (
                3,
                "Kartenzahlung FW",
                "2023-09-30",
                31_73,
                "0.9473683812",
                66,
            ),
            // The rate and the fee over two lines.
            (
                4,
                "Kartenzahlung onl FW",
                "2023-09-29",
                37_99,
                "0.9413816696",
                72,
            ),
        ] {
            assert_eq!(
                read.transactions[at].facts,
                Facts {
                    date_of_use: Some(used.into()),
                    kind: Some(kind.into()),
                    original: Some(Money {
                        currency: "USD".into(),
                        amount: original
                    }),
                    exchange_rate: Some(rate.into()),
                    card_fee: Some(fee),
                    ..Facts::default()
                },
                "{kind}"
            );
        }
    }

    #[test]
    fn a_dkb_settlement_of_interest_keeps_its_value_date() {
        // The quarter's settlement charging interest instead of nothing.
        let read = dkb_read_in_full(&changed("dkb-new", "  0,00", "  1,28"));
        let settlement = read.transactions.last().unwrap();

        assert_eq!(
            (
                settlement.amount,
                settlement.statement_text.as_str(),
                settlement.facts.value_date.as_deref(),
                settlement.facts.kind.as_deref()
            ),
            (
                1_28,
                "Abrechnung 29.09.2023 / Wert: 01.10.2023\nsiehe Anlage Nr. 1",
                Some("2023-10-01"),
                Some("Abrechnung")
            )
        );
    }

    #[test]
    fn a_dkb_statement_from_2024_into_2025_is_read_with_all_its_transactions() {
        let read = dkb_read_in_full(&sample("dkb-turn"));

        assert_eq!(
            summary(&read),
            (
                Some(9),
                1_870_90,
                1_347_45,
                vec![
                    (
                        "2024-12-18",
                        -500_00,
                        "Überweisung\nMax Mustermann Umschichtung DATUM 17.12.2024, 19.19\nUHR"
                    ),
                    (
                        "2025-01-02",
                        -23_45,
                        "Kartenzahlung\nEDEKA BEISPIEL/MUENCHEN//DE 2024-12-30T11:21\n\
                         Debitk.35 2099-12 Zahl.System VISA Debit"
                    ),
                ]
            )
        );
    }

    #[test]
    fn a_dkb_statement_in_the_layout_until_2023_is_read() {
        let read = dkb_read_in_full(&sample("dkb-old"));

        assert_eq!(
            (read.number, &read.opening, &read.closing),
            (Some(1), &eur(1_000_00), &eur(980_00))
        );
        let dates: Vec<(&str, Option<&str>, i64)> = read
            .transactions
            .iter()
            .map(|t| {
                (
                    t.booking_date.as_str(),
                    t.facts.value_date.as_deref(),
                    t.amount,
                )
            })
            .collect();
        assert_eq!(
            dates,
            [
                // Booked in the year the period starts in, its value date
                // the day before.
                ("2022-12-31", Some("2022-12-30"), -34_71),
                // "Gutschrift": money in.
                ("2023-01-05", Some("2023-01-05"), 8_000_00),
                ("2023-01-09", Some("2023-01-09"), -15_47),
                ("2023-01-10", Some("2023-01-09"), 10_00),
                ("2023-01-16", Some("2023-01-16"), -812_79),
                ("2023-01-20", Some("2023-01-20"), -7_147_03),
                ("2023-01-24", Some("2023-01-24"), -20_00),
            ]
        );
    }

    #[test]
    fn a_dkb_description_in_the_layout_until_2023_goes_on_over_a_page_break() {
        let read = dkb_read_in_full(&sample("dkb-old"));
        let payment = &read.transactions[4];

        assert_eq!(
            payment.statement_text,
            "Kartenzahlung FW\nP-HOTELS BEISPIEL AS\n\
             SVWZ+2023-01-13Debitk.35 Original7797,00 NOK 1\n\
             Euro=9,80392160 NOK Einsatzentgelt 17,50EUR VISA\n\
             DebitABWA+P-HOTELS BEISPIEL\nAS/TRONDHEIM//NO"
        );
        assert_eq!(
            payment.facts,
            Facts {
                date_of_use: Some("2023-01-13".into()),
                value_date: Some("2023-01-16".into()),
                kind: Some("Kartenzahlung FW".into()),
                original: Some(Money {
                    currency: "NOK".into(),
                    amount: 7_797_00
                }),
                exchange_rate: Some("0.1019999997".into()),
                card_fee: Some(17_50),
                ..Facts::default()
            }
        );
        // A direct debit's whole text.
        assert_eq!(
            read.transactions[6].statement_text,
            "Basislastschrift\nBeispiel Mobilfunk GmbH\n\
             EREF+1234567890MREF+MA00000000CRED+DE00ZZZ0\n\
             0000000000SVWZ+Kundennummer 1234567890"
        );
    }

    #[test]
    fn a_dkb_card_payment_in_the_layout_until_2023_keeps_when_the_card_was_used() {
        let read = dkb_read_in_full(&sample("dkb-old"));

        assert_eq!(
            read.transactions[0].facts.date_of_use.as_deref(),
            Some("2022-12-29")
        );
        assert_eq!(read.transactions[2].facts.card_fee, Some(33));
    }

    #[test]
    fn a_dkb_line_the_importer_does_not_understand_leaves_the_statement_unread() {
        for (name, from, to, line) in [
            // A misprinted booking date.
            (
                "dkb-new",
                "21.08.2023",
                "21.O8.2023",
                "21.O8.2023 Kartenzahlung",
            ),
            (
                "dkb-old",
                " 05.01.  ",
                " O5.01.  ",
                "O5.01. 05.01. Zahlungseingang",
            ),
            // An amount without its sign, in the column of money out.
            ("dkb-new", "-200,00", " 200,00", "01.08.2023 Überweisung"),
        ] {
            let reading = read(&changed(name, from, to)).unwrap();

            match reading.result {
                Err(ImportProblem::Line(text)) => assert!(text.starts_with(line), "{text}"),
                other => panic!("{from}: read as {other:?}"),
            }
        }
    }

    #[test]
    fn a_dkb_layout_the_importer_does_not_know_leaves_the_statement_unread() {
        for (name, from, to) in [
            // The table's head.
            ("dkb-new", "Betrag Soll", "Betrag Sole"),
            // The closing balance.
            ("dkb-new", "um 18:05 Uhr", "zu 18:05 Uhr"),
        ] {
            let reading = read(&changed(name, from, to)).unwrap();

            assert_eq!(reading.result, Err(ImportProblem::Layout), "{from}");
        }
    }

    #[test]
    fn a_bhw_yearly_statement_is_read_by_its_importer() {
        let reading = read(&sample("bhw-2025")).expect("an importer for it");
        assert_eq!(reading.importer, small_senders::BHW);
        assert!(imports(reading.importer));
        let read = reading.result.expect("read in full");

        let eur = |amount| Money {
            currency: "EUR".into(),
            amount,
        };
        assert_eq!(
            (&read.opening, &read.closing),
            (&eur(2_000_00), &eur(3_371_37))
        );
        assert_eq!(
            summary(&read).3,
            [
                ("2025-01-31", 450_00, "Einzahlung durch Lastschrifteinzug"),
                ("2025-02-28", 450_00, "Einzahlung durch Lastschrifteinzug"),
                ("2025-12-30", 450_00, "Einzahlung durch Lastschrifteinzug"),
                ("2025-12-30", 21_37, "Guthabenzinsen"),
            ]
        );
    }

    #[test]
    fn the_statements_of_the_other_small_senders_are_not_imported() {
        assert_eq!(read(&sample("bos-2013")), None);
        assert_eq!(read(&sample("wuestenrot")), None);
    }

    /// A statement opening with 100,00, its transactions `amounts`, closing
    /// with `closing`.
    fn statement(amounts: &[i64], closing: i64) -> StatementRead {
        StatementRead {
            number: None,
            opening: nok(100_00),
            closing: nok(closing),
            transactions: amounts
                .iter()
                .map(|&amount| PrintedTransaction {
                    booking_date: "2025-01-10".into(),
                    amount,
                    statement_text: format!("Line {amount}"),
                    facts: Facts::default(),
                })
                .collect(),
            holdings: Vec::new(),
        }
    }

    #[test]
    fn a_statement_that_adds_up_has_no_likely_misreading() {
        assert_eq!(statement(&[-20_00, 50_00], 130_00).likely_misread(), None);
    }

    #[test]
    fn a_difference_of_twice_one_transaction_is_likely_its_sign_read_wrong() {
        // 50,00 in, read as money out.
        let read = statement(&[-20_00, -50_00], 130_00);

        assert_eq!(
            read.likely_misread(),
            Some(LikelyMisread::WrongSign(&read.transactions[1]))
        );
    }

    #[test]
    fn a_difference_of_one_transaction_less_is_likely_it_read_twice() {
        let read = statement(&[-20_00, 50_00, -20_00], 130_00);

        assert_eq!(
            read.likely_misread(),
            Some(LikelyMisread::ReadTwice(&read.transactions[0]))
        );
    }

    #[test]
    fn any_other_difference_is_likely_a_transaction_not_read() {
        // The -20,00 read, but not the 50,00.
        assert_eq!(
            statement(&[-20_00], 130_00).likely_misread(),
            Some(LikelyMisread::NotRead)
        );
    }
}
