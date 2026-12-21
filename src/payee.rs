//! The payee of an imported transaction (US-35), derived from its statement
//! text, which stays as printed: the text is cleaned by rules for each bank
//! of what tells one branch, card or day from another, and what is left
//! names the other party.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use sqlx::SqliteConnection;

use crate::recognition::Bank;

/// The statement text as printed by `bank`, cleaned of card numbers, dates
/// and times, terminal and branch numbers and prefixes such as "Visa" or
/// "Kartenzahlung", and of the place where it can be told apart. Never
/// empty for a text that is not.
pub fn clean(bank: Bank, statement_text: &str) -> String {
    let lines: Vec<&str> = statement_text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let Some(&first) = lines.first() else {
        return String::new();
    };
    let cleaned = match bank {
        Bank::Dnb => dnb(&lines),
        Bank::N26 => n26(&lines),
        Bank::Dkb => dkb(&lines),
    };
    match cleaned.split_whitespace().collect::<Vec<_>>().join(" ") {
        empty if empty.is_empty() => first.to_string(),
        cleaned => cleaned,
    }
}

/// The key two cleaned texts are the same by: whatever their case and the
/// spaces between their words.
pub fn key(cleaned: &str) -> String {
    cleaned
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// An imported transaction whose payee is derived, or none yet.
#[derive(sqlx::FromRow)]
struct Deriving {
    txn_id: i64,
    bank: String,
    statement_text: Option<String>,
    payee_id: Option<i64>,
}

/// Gives every imported transaction whose payee the owner has not set the
/// payee its statement text leads to, and takes the payees no transaction
/// has any more out of the ledger. A transaction with legs on two of the
/// owner's accounts, a transfer, gets none.
pub(crate) async fn derive(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    let mut payees: HashMap<String, i64> = HashMap::new();
    for (id, name) in sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM payee ORDER BY id")
        .fetch_all(&mut *tx)
        .await?
    {
        payees.entry(key(&name)).or_insert(id);
    }
    // What KMyMoney's pairs teach: by the key of their cleaned text, the
    // payee of the latest.
    let mut taught: HashMap<String, String> = HashMap::new();
    for (bank, statement_text, payee) in sqlx::query_as::<_, (String, String, String)>(
        "SELECT bank, statement_text, payee FROM kmymoney_pair \
         WHERE bank IS NOT NULL AND payee IS NOT NULL ORDER BY date, id",
    )
    .fetch_all(&mut *tx)
    .await?
    {
        if let Some(bank) = Bank::named(&bank) {
            taught.insert(key(&clean(bank, &statement_text)), payee);
        }
    }
    let deriving: Vec<Deriving> = sqlx::query_as(
        "SELECT leg.txn_id, document.bank, leg.statement_text, txn.payee_id \
         FROM leg JOIN txn ON txn.id = leg.txn_id JOIN document ON document.id = leg.document_id \
         WHERE (txn.payee_derived = 1 OR txn.payee_id IS NULL) \
           AND NOT EXISTS (SELECT 1 FROM leg AS other \
                           WHERE other.txn_id = leg.txn_id AND other.id <> leg.id) \
         ORDER BY txn.date, leg.id",
    )
    .fetch_all(&mut *tx)
    .await?;
    for transaction in deriving {
        let Some(bank) = Bank::named(&transaction.bank) else {
            continue;
        };
        let cleaned = clean(
            bank,
            transaction.statement_text.as_deref().unwrap_or_default(),
        );
        if cleaned.is_empty() {
            continue;
        }
        let name = taught.get(&key(&cleaned)).cloned().unwrap_or(cleaned);
        let payee = match payees.get(&key(&name)) {
            Some(&id) => id,
            None => {
                let id = sqlx::query("INSERT INTO payee (name) VALUES (?)")
                    .bind(&name)
                    .execute(&mut *tx)
                    .await?
                    .last_insert_rowid();
                payees.insert(key(&name), id);
                id
            }
        };
        if transaction.payee_id != Some(payee) {
            sqlx::query("UPDATE txn SET payee_id = ?, payee_derived = 1 WHERE id = ?")
                .bind(payee)
                .bind(transaction.txn_id)
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query(
        "UPDATE txn SET payee_id = NULL, payee_derived = 0 \
         WHERE payee_derived = 1 AND (SELECT count(*) FROM leg WHERE leg.txn_id = txn.id) > 1",
    )
    .execute(&mut *tx)
    .await?;
    // Such as a payee made of a cleaned text before KMyMoney's pairs taught
    // another for it: the ledger keeps no payee of no transaction.
    sqlx::query(
        "DELETE FROM payee \
         WHERE NOT EXISTS (SELECT 1 FROM txn WHERE txn.payee_id = payee.id)",
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

/// A DNB line saying nothing of the other party: a reference, an exchange
/// rate, a card terminal's time and authorization, an amount, a number
/// alone, or how the payment was made.
static DNB_NOISE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)^(ref:.*|valutakurs:.*|kl\. \d.*|.*\d,\d\d|\d+|avtalegiro|fast oppdrag|tpp: .*)$")
});
/// An amount in another currency before a card payment's shop: "Eur 20,22 ".
static DNB_AMOUNT_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[A-Z][a-z]{2} [\d.]+,\d\d "));
/// A dividend's ISIN before the company: "Utb No0000000000 ".
static DNB_ISIN_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)^utb [a-z]{2}[0-9a-z]{10} "));
/// A year or a long number at the end: " - 2025", " 04097998979".
static DNB_NUMBER_AFTER: LazyLock<Regex> = LazyLock::new(|| pattern(r"( - \d{4}| \d{5,})$"));
/// A company's name up to its legal form, with what follows: a branch's
/// place and street, or what was paid for.
static DNB_COMPANY: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^(.*?\s(?:as|asa))\s.*$"));
/// The number after the kind of transaction: "Giro nr. 326".
static DNB_NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\s*nr\.\s*\d+$"));

/// DNB prints the kind of transaction on the first line, the other party
/// on the first of the lines below that says something of it.
fn dnb(lines: &[&str]) -> String {
    let named = lines[1..].iter().find(|line| !DNB_NOISE.is_match(line));
    let Some(named) = named else {
        return DNB_NUMBER.replace(lines[0], "").into_owned();
    };
    let named = DNB_AMOUNT_BEFORE.replace(named, "");
    let named = DNB_ISIN_BEFORE.replace(&named, "");
    let named = DNB_NUMBER_AFTER.replace(&named, "");
    DNB_COMPANY.replace(&named, "$1").into_owned()
}

/// N26 prints the other party first, over the lines down to the kind of
/// transaction, as its importer picks it out.
fn n26(lines: &[&str]) -> String {
    crate::import::n26_other_party(lines)
        .trim_matches('"')
        .to_string()
}

/// A field of DKB's older statements: "SVWZ+…".
static DKB_FIELD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Z]{4}\+"));
/// When a transfer was made, and a card used: " DATUM 30.07.2023, …",
/// " 2023-08-19T16:42".
static DKB_WHEN: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(\s+DATUM\s.*|\s*\d{4}-\d\d-\d\dT\d\d:\d\d.*)$"));

/// DKB prints the kind of transaction on the first line, the other party on
/// the second; a card payment's with the place after a slash:
/// "EDEKA BEISPIEL/MUENCHEN//DE".
fn dkb(lines: &[&str]) -> String {
    let Some(named) = lines.get(1).filter(|line| !DKB_FIELD.is_match(line)) else {
        return lines[0].to_string();
    };
    let named = DKB_WHEN.replace(named, "");
    let named = if lines[0].starts_with("Kartenzahlung") {
        named.split('/').next().unwrap_or_default()
    } else {
        &named
    };
    named.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::sample;

    /// Each transaction of the sample `name`, cleaned.
    fn cleaned(bank: Bank, name: &str) -> Vec<String> {
        let reading = crate::import::read(&sample(name)).expect("an importer for it");
        let read = reading.result.expect("read in full");
        read.transactions
            .iter()
            .map(|t| clean(bank, &t.statement_text))
            .collect()
    }

    #[test]
    fn dnb_drops_the_kind_and_keeps_the_line_naming_the_other_party() {
        assert_eq!(
            cleaned(Bank::Dnb, "dnb-current"),
            [
                "Vipps:troms Billett",
                "Årspris Kort Med Visa",
                "Backstube Storgata Tromso",
                "Blaa Rock Cafe AS",
                "Telenor Norge AS",
                "Ola Hansen",
                "Honorar Fond - Plattformhonorar",
                "Overføring Mellom Egne Konti",
                "Telenor Norge AS",
                "Ticketingpayments",
                "Eksempel Arbeid AS",
                "Eksempel a",
                "Kari Hansen",
                "Kari Nordmann",
                "Lån 1234.09.08731",
                "Jula Tromsø AS",
                "Gebyr For Transaksjon",
                "Ishavskraft AS",
            ]
        );
    }

    #[test]
    fn dnb_names_a_transaction_with_nothing_but_its_kind_by_the_kind() {
        assert_eq!(
            cleaned(Bank::Dnb, "dnb-savings"),
            [
                "Mobil Overføring",
                "Lån",
                "Eksempel Eiendomsmegling AS",
                "Renter"
            ]
        );
        assert_eq!(
            cleaned(Bank::Dnb, "dnb-sparekonto"),
            [
                "Overføring Mellom Egne Konti",
                "DNB Bank Asa",
                "Kari Nordmann",
                "Renter"
            ]
        );
        assert_eq!(
            cleaned(Bank::Dnb, "dnb-fastrente"),
            ["Kari Nordmann", "Renter"]
        );
        assert_eq!(clean(Bank::Dnb, "Giro nr. 326"), "Giro");
    }

    #[test]
    fn n26_keeps_the_other_party_over_its_lines() {
        assert_eq!(
            cleaned(Bank::N26, "n26"),
            [
                "Sektion Musterstadt des Deutschen Alpenvereins (DAV) e. V.",
                "REWE Markt GmbH",
                "REMA 1000 TROMSO",
                "Max Mustermann",
                "Erika Musterfrau",
                "PayPal Europe S.a.r.l. et Cie S.C.A",
                "TransferWise Europe SA",
                "Bausparkasse Beispiel AG",
            ]
        );
    }

    #[test]
    fn dkb_drops_the_kind_the_time_the_card_and_a_card_payments_place() {
        assert_eq!(
            cleaned(Bank::Dkb, "dkb-new"),
            [
                "Max Mustermann Umbuchung",
                "Erika Musterfrau Unterkunft Lofoten",
                "ROVERETO SUD",
                "BEISPIEL.COM",
                "BEISPIEL.SHOP...PRAHA",
            ]
        );
        assert_eq!(
            cleaned(Bank::Dkb, "dkb-old"),
            [
                "Esso Station Muenchen8",
                "Max Mustermann",
                "EBOK.NO AS",
                "DEUTSCHE KREDITBANK AG",
                "P-HOTELS BEISPIEL AS",
                "Visa-Card Geldanlage",
                "Beispiel Mobilfunk GmbH",
            ]
        );
        assert_eq!(
            cleaned(Bank::Dkb, "dkb-turn"),
            ["Max Mustermann Umschichtung", "EDEKA BEISPIEL"]
        );
        // Without the other party, the kind alone.
        assert_eq!(clean(Bank::Dkb, "Abschluss\nSVWZ+Zinsen"), "Abschluss");
    }

    #[test]
    fn texts_alike_but_for_case_and_spaces_have_one_key() {
        assert_eq!(key("REMA 1000  Tromso"), key("Rema 1000 TROMSO"));
        assert_ne!(key("Rema 1000"), key("Rema 1000 Tromso"));
    }
}

/// Through the app: statements uploaded, KMyMoney's pairs sent, and the
/// payees read back from the transaction list.
#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod in_the_app {
    use my_money_types::{TransactionPage, TransactionRow, transactions_path};

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};

    use crate::config::Password;
    use crate::history::{History, Leg, Transaction};
    use crate::kmymoney_pairs::{PATH, Pair, Pairs};
    use crate::test_app::{self, App, sample};

    /// The owner's accounts, and the savings account of the sample.
    async fn app() -> App {
        let mut accounts = test_app::accounts();
        accounts.push(test_app::account(
            "DNB Sparekonto",
            "DNB",
            Some("1234.60.33334"),
        ));
        test_app::app(&History {
            accounts,
            ..History::default()
        })
        .await
    }

    /// The rows of the account `name`, newest first.
    async fn rows(app: &App, name: &str) -> Vec<TransactionRow> {
        let id: i64 = sqlx::query_scalar("SELECT id FROM account WHERE name = ?")
            .bind(name)
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();
        let page: TransactionPage = test_app::get_json(app, &transactions_path(id)).await;
        assert!(!page.more);
        page.rows
    }

    /// The payee of the row of `amount` on the account `name`.
    async fn payee(app: &App, name: &str, amount: i64) -> Option<String> {
        rows(app, name)
            .await
            .into_iter()
            .find(|row| row.amount == amount)
            .expect("a row of the amount")
            .payee
    }

    #[tokio::test]
    async fn every_imported_transaction_gets_its_cleaned_text_as_payee_and_keeps_its_text() {
        let app = app().await;

        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        let rows = rows(&app, "DNB brukskonto").await;
        assert_eq!(rows.len(), 18);
        assert!(rows.iter().all(|row| row.payee.is_some()));
        let card = rows.iter().find(|row| row.amount == -209_70).unwrap();
        assert_eq!(card.payee.as_deref(), Some("Jula Tromsø AS"));
        assert_eq!(
            card.statement_text.as_deref(),
            Some("Varekjøp\nKl. 14.34 Versjon 2 Aut. 234560\nJula Tromsø AS Karlsøyvegen Tromsø")
        );
    }

    /// A pair of KMyMoney's payee `payee` with the DNB current account's
    /// transaction of `date`, `amount` and `statement_text`.
    fn pair(date: &str, amount: i64, statement_text: &str, payee: &str) -> Pair {
        Pair {
            account: "DNB brukskonto".into(),
            bank: "DNB".into(),
            date: date.into(),
            amount,
            statement_text: statement_text.into(),
            payee: Some(payee.into()),
            splits: Vec::new(),
            take_over: false,
        }
    }

    /// Sends `pairs` as the check command does, in place of those before.
    async fn send_pairs(app: &App, pairs: Vec<Pair>) {
        let auth = crate::auth::Auth::new(app.ledger.clone(), Password::new("x".into()).unwrap());
        let key = auth.make_api_key().await.unwrap().as_str().to_string();
        let request = Request::post(PATH)
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&Pairs { pairs }).unwrap()))
            .unwrap();
        let response = test_app::send(&app.router, request).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn kmymoneys_payee_of_the_same_cleaned_text_is_taken_also_by_transactions_imported_before()
     {
        let app = app().await;
        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        // Of 2024, another branch and number than in January 2025.
        send_pairs(
            &app,
            vec![pair(
                "2024-11-04",
                -899_00,
                "Giro nr. 112\nTelenor Norge AS Mobil\nAvtalegiro",
                "Telenor",
            )],
        )
        .await;

        // The payment and the refund: one payee.
        assert_eq!(
            payee(&app, "DNB brukskonto", -898_00).await.as_deref(),
            Some("Telenor")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", 898_00).await.as_deref(),
            Some("Telenor")
        );
        // Others keep their cleaned text.
        assert_eq!(
            payee(&app, "DNB brukskonto", -472_91).await.as_deref(),
            Some("Ishavskraft AS")
        );
    }

    #[tokio::test]
    async fn a_transaction_imported_later_gets_the_payee_of_the_latest_pair_of_its_text() {
        let app = app().await;
        send_pairs(
            &app,
            vec![
                pair(
                    "2024-12-01",
                    -100_00,
                    "Overføring innland nr. 5\nKari Nordmann",
                    "Kari",
                ),
                pair(
                    "2024-03-01",
                    -100_00,
                    "Overføring innland nr. 2\nKari Nordmann",
                    "K. Nordmann",
                ),
            ],
        )
        .await;

        test_app::upload(&app, &[("sparekonto.pdf", &sample("dnb-sparekonto"))]).await;

        assert_eq!(
            payee(&app, "DNB Sparekonto", -120_000_00).await.as_deref(),
            Some("Kari")
        );
    }

    #[tokio::test]
    async fn a_transfer_between_the_owners_accounts_has_no_payee() {
        let app = app().await;
        test_app::upload(
            &app,
            &[
                ("januar.pdf", &sample("dnb-current")),
                ("sparekonto.pdf", &sample("dnb-sparekonto")),
            ],
        )
        .await;

        // The savings account's transfer out joined with the current
        // account's transfer in, as matching a transfer will (US-44).
        sqlx::query(
            "UPDATE leg SET txn_id = (SELECT txn_id FROM leg WHERE amount = 1150000) \
             WHERE amount = -12000000",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap();
        app.ledger.change(async |_| Ok(())).await.unwrap();

        assert_eq!(payee(&app, "DNB brukskonto", 11_500_00).await, None);
        assert_eq!(payee(&app, "DNB Sparekonto", -120_000_00).await, None);
    }

    #[tokio::test]
    async fn a_payee_the_ledger_has_already_is_reused_whatever_its_case() {
        let mut accounts = test_app::accounts();
        accounts.push(test_app::account(
            "DNB Sparekonto",
            "DNB",
            Some("1234.60.33334"),
        ));
        let app = test_app::app(&History {
            accounts,
            transactions: vec![Transaction {
                date: "2024-12-02".into(),
                payee: Some("ISHAVSKRAFT AS".into()),
                legs: vec![Leg {
                    account: 0,
                    amount: -401_00,
                    statement_text: None,
                }],
                splits: Vec::new(),
                trades: Vec::new(),
            }],
            ..History::default()
        })
        .await;

        test_app::upload(&app, &[("januar.pdf", &sample("dnb-current"))]).await;

        assert_eq!(
            payee(&app, "DNB brukskonto", -472_91).await.as_deref(),
            Some("ISHAVSKRAFT AS")
        );
        assert_eq!(
            payee(&app, "DNB brukskonto", -401_00).await.as_deref(),
            Some("ISHAVSKRAFT AS")
        );
    }
}
