//! Accounts' numbers and IBANs (ADR-0009): which account a number printed on
//! a document belongs to, and giving an account a number, on its page
//! (US-22) or by filing a statement under it (US-19), or making a new
//! account with the number of its first statement (US-19). They follow one rule,
//! so a number is never accepted that would file a statement under two
//! accounts. A statement the app recognized is filed under the account
//! whose number it prints, found anew each time: corrected, the account's
//! statements follow their numbers, and one whose number belongs to no
//! account any more waits in the list to file. Their files stay where they
//! are, filed by the numbers they print; a document filed by hand under the
//! account moves to the folder of its new number.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use my_money_types::{AccountNumber, NumberProblem};

use crate::ledger::{Changing, Ledger};

/// An account of the ledger, with what its numbers need.
#[derive(Debug, sqlx::FromRow)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub bank: Option<String>,
    pub number: Option<String>,
    pub iban: Option<String>,
    pub depot: bool,
    pub closed: bool,
}

impl Account {
    /// Whether it has a number or an IBAN to match a statement's.
    pub fn numbered(&self) -> bool {
        [&self.number, &self.iban]
            .into_iter()
            .flatten()
            .any(|number| !number.trim().is_empty())
    }
}

/// The ledger's accounts, in the order they were made.
pub async fn accounts(ledger: &Ledger) -> sqlx::Result<Vec<Account>> {
    let mut connection = ledger.pool().acquire().await?;
    accounts_in(&mut connection).await
}

/// [`accounts`], within a transaction.
pub async fn accounts_in(tx: &mut sqlx::SqliteConnection) -> sqlx::Result<Vec<Account>> {
    sqlx::query_as(&format!(
        "SELECT id, name, bank, number, iban, depot, {} AS closed FROM account ORDER BY id",
        crate::accounts::CLOSED
    ))
    .fetch_all(tx)
    .await
}

/// The account a document printing `number` and `iban` belongs to: one
/// that is not a depot, or for a bank document a depot by its own number,
/// never by an IBAN (US-85). A statement's is never a depot, which holds no
/// money (ADR-0013).
pub fn account_of<'a>(
    accounts: &'a [Account],
    number: &str,
    iban: &str,
    statement: bool,
) -> Option<&'a Account> {
    accounts
        .iter()
        .find(|account| !account.depot && belongs(&account.number, &account.iban, number, iban))
        .or_else(|| (!statement).then(|| depot_of(accounts, number)).flatten())
}

/// The depot whose number is `number`, spaces, dots and leading zeros not
/// counting, as DAB prints its depot's number with them on statements and
/// without them on notices: a depot is found by its own number only, never
/// by an IBAN, which contains the number its cash account shares with it
/// (US-85).
pub fn depot_of<'a>(accounts: &'a [Account], number: &str) -> Option<&'a Account> {
    let significant = |number: &str| plain(number).trim_start_matches('0').to_string();
    let number = significant(number);
    if number.is_empty() {
        return None;
    }
    accounts.iter().find(|account| {
        account.depot
            && account
                .number
                .as_deref()
                .is_some_and(|own| significant(own) == number)
    })
}

/// Whether an account with `own_number` and `own_iban` is the one a document
/// printing `number` and `iban` belongs to; also for accounts not in the
/// ledger, such as KMyMoney's (US-29).
pub fn belongs(
    own_number: &Option<String>,
    own_iban: &Option<String>,
    number: &str,
    iban: &str,
) -> bool {
    [own_number, own_iban]
        .into_iter()
        .flatten()
        .any(|own| has_number(own, number, iban))
}

/// `text` without spaces and dots, in capitals: a number as it is compared,
/// and as it names an account's folder in the archive.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .collect::<String>()
        .to_uppercase()
}

/// Whether an account's number, as KMyMoney has it, is that of a document
/// printing `number` and `iban`: spaces and dots don't count, and an account
/// number matches the IBAN it is contained in (US-18), as a number printed
/// without its IBAN matches the account's IBAN it is contained in (US-21).
fn has_number(account: &str, number: &str, iban: &str) -> bool {
    let account = plain(account);
    if account.is_empty() {
        return false;
    }
    if account == plain(number) || account == plain(iban) {
        return true;
    }
    if iban.trim().is_empty() {
        let number = plain(number);
        return number.bytes().all(|b| b.is_ascii_digit())
            && account.len() >= 5
            && account[..2].bytes().all(|b| b.is_ascii_uppercase())
            && contained_in(&number, &account);
    }
    let iban = plain(iban);
    if !account.bytes().all(|b| b.is_ascii_digit()) || iban.len() < 5 {
        return false;
    }
    contained_in(&account, &iban)
}

/// Whether the account number `digits` is the one within `iban`.
fn contained_in(digits: &str, iban: &str) -> bool {
    if digits.is_empty() || iban.len() < 5 {
        return false;
    }
    // The account number within the IBAN: a German one is the last ten
    // digits, after the bank's code; elsewhere, as in Norway, all after the
    // check digits.
    let contained = match &iban[..2] {
        "DE" if iban.len() == 22 => &iban[12..],
        _ => &iban[4..],
    };
    let significant = |digits: &str| digits.trim_start_matches('0').to_string();
    !significant(digits).is_empty() && significant(digits) == significant(contained)
}

/// PUT [`my_money_types::ACCOUNT_NUMBER_ROUTE`]: sets the account's number
/// and IBAN, as the owner corrected them; `404` for a depot or no account.
pub async fn correct(
    State(ledger): State<Ledger>,
    Path(account_id): Path<i64>,
    Json(corrected): Json<AccountNumber>,
) -> Response {
    match set(&ledger, account_id, corrected).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(NotSet::NoSuchAccount)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(NotSet::Problem(problem))) => {
            (StatusCode::UNPROCESSABLE_ENTITY, Json(problem)).into_response()
        }
        Err(error) => {
            tracing::error!("Correcting the number of the account {account_id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Why an account's number was not set.
#[derive(Debug, PartialEq)]
pub enum NotSet {
    /// No account of that id, or a depot, which has no number here.
    NoSuchAccount,
    Problem(NumberProblem),
}

/// Gives the account `account_id` the number and IBAN `corrected`, trimmed,
/// an empty one as none; refused if another account has either. Within a
/// change: filing goes by the numbers.
pub async fn give(
    ledger: &Changing<'_>,
    account_id: i64,
    corrected: AccountNumber,
) -> anyhow::Result<Result<(), NotSet>> {
    let accounts = accounts(ledger).await?;
    if !accounts.iter().any(|a| a.id == account_id && !a.depot) {
        return Ok(Err(NotSet::NoSuchAccount));
    }
    let given = |text: Option<String>| {
        text.map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let (number, iban) = (given(corrected.number), given(corrected.iban));
    if let Some(other) = taken(&accounts, account_id, number.as_deref(), iban.as_deref()) {
        return Ok(Err(NotSet::Problem(NumberProblem::Taken {
            account: other.name.clone(),
        })));
    }
    sqlx::query("UPDATE account SET number = ?, iban = ? WHERE id = ?")
        .bind(number)
        .bind(iban)
        .bind(account_id)
        .execute(ledger.pool())
        .await?;
    Ok(Ok(()))
}

/// A new account, made from its first statement (US-19, US-92).
pub struct NewAccount<'a> {
    pub name: &'a str,
    /// A depot, which holds securities; its number is found by itself
    /// alone (US-85).
    pub depot: bool,
    /// A depot's cash account (ADR-0013).
    pub cash_account: Option<i64>,
    pub bank: Option<&'a str>,
    pub currency: &'a str,
    pub number: Option<&'a str>,
    pub iban: Option<&'a str>,
    /// Its balance before its first statement, on the day before that
    /// one's period, if it has a start; an account's first statement
    /// starts from nothing, and has none.
    pub opening: Option<(&'a str, i64)>,
}

/// Why an account was not made.
#[derive(Debug, PartialEq)]
pub enum NotMade {
    NameTaken,
    Problem(NumberProblem),
}

/// Makes the account `new`, open, with its opening balance as a
/// transaction of its own if it is not nothing; refused if another account
/// has its name, or its number or IBAN.
pub async fn make(
    ledger: &Changing<'_>,
    new: NewAccount<'_>,
) -> anyhow::Result<Result<i64, NotMade>> {
    if let Err(not_made) = check(&accounts(ledger).await?, &new) {
        return Ok(Err(not_made));
    }
    let mut tx = ledger.pool().begin().await?;
    let account: i64 = sqlx::query_scalar(
        "INSERT INTO account (name, currency, bank, closed, depot, loan, number, iban, \
                              cash_account_id) \
         VALUES (?, ?, ?, 0, ?, 0, ?, ?, ?) RETURNING id",
    )
    .bind(new.name)
    .bind(new.currency)
    .bind(new.bank)
    .bind(new.depot)
    .bind(new.number)
    .bind(new.iban)
    .bind(new.cash_account)
    .fetch_one(&mut *tx)
    .await?;
    if let Some((day, amount)) = new.opening
        && amount != 0
    {
        let txn: i64 = sqlx::query_scalar("INSERT INTO txn (date) VALUES (?) RETURNING id")
            .bind(day)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO leg (txn_id, account_id, amount, source) VALUES (?, ?, ?, 'opening')",
        )
        .bind(txn)
        .bind(account)
        .bind(amount)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Ok(account))
}

/// Whether `new` can be made beside `accounts`: not if another account has
/// its name, or another its number or IBAN, a depot another depot's
/// number.
pub fn check(accounts: &[Account], new: &NewAccount<'_>) -> Result<(), NotMade> {
    if accounts.iter().any(|account| account.name == new.name) {
        return Err(NotMade::NameTaken);
    }
    let other = if new.depot {
        new.number.and_then(|number| depot_of(accounts, number))
    } else {
        taken(accounts, 0, new.number, new.iban)
    };
    match other {
        Some(other) => Err(NotMade::Problem(NumberProblem::Taken {
            account: other.name.clone(),
        })),
        None => Ok(()),
    }
}

/// The account other than `account_id` that has `number` or `iban`: given to
/// `account_id` too, it would file a statement under either. Not a depot,
/// whose number its cash account's IBAN contains (US-85).
fn taken<'a>(
    accounts: &'a [Account],
    account_id: i64,
    number: Option<&str>,
    iban: Option<&str>,
) -> Option<&'a Account> {
    accounts
        .iter()
        .filter(|a| a.id != account_id && !a.depot)
        .find(|other| {
            number.is_some_and(|n| belongs(&other.number, &other.iban, n, ""))
                || iban.is_some_and(|i| belongs(&other.number, &other.iban, i, i))
        })
}

/// Sets the account's number and IBAN; the documents filed by hand under it
/// move to the folder of its new number as the change ends, as its
/// statements follow their numbers, their imported transactions with them
/// (US-23).
async fn set(
    ledger: &Ledger,
    account_id: i64,
    corrected: AccountNumber,
) -> anyhow::Result<Result<(), NotSet>> {
    ledger
        .change(async |ledger| give(ledger, account_id, corrected).await)
        .await
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use crate::test_app::*;
    use axum::http::StatusCode;
    use my_money_types::{
        Filing, Kind, NumberProblem, Overview, Period, Place, ReadDocument, TO_FILE_PATH, ToFile,
        TransactionPage, account_number_path, transactions_path,
    };

    use super::{Account, account_of, depot_of, has_number, taken};

    fn numbered(id: i64, number: Option<&str>, iban: Option<&str>) -> Account {
        Account {
            id,
            name: format!("account {id}"),
            bank: None,
            number: number.map(Into::into),
            iban: iban.map(Into::into),
            depot: false,
            closed: false,
        }
    }

    #[test]
    fn an_account_number_matches_the_iban_it_is_contained_in_and_no_other() {
        let statement = ("1003088091", "DE81120300001003088091");
        assert!(has_number("1003088091", statement.0, statement.1));
        assert!(has_number(
            "DE81 1203 0000 1003 0880 91",
            statement.0,
            statement.1
        ));
        assert!(has_number(
            "1226.56.04461",
            "NO9112265604461",
            "NO9112265604461"
        ));
        assert!(!has_number("1003088092", statement.0, statement.1));
        assert!(!has_number(
            "3088091",
            "DE81120300001003088091",
            "DE81120300001003088091"
        ));
        assert!(!has_number(
            "DE81120300001003088092",
            statement.0,
            statement.1
        ));
        assert!(!has_number("", statement.0, statement.1));
    }

    #[test]
    fn a_number_printed_without_its_iban_matches_the_accounts_iban() {
        assert!(has_number("NO91 1226 5604 461", "1226.56.04461", ""));
        assert!(has_number("1226.56.04461", "12265604461", ""));
        assert!(!has_number("NO91 1226 5604 462", "1226.56.04461", ""));
        assert!(!has_number("DE81120300001003088091", "", ""));
    }

    #[test]
    fn a_statement_belongs_to_the_account_with_its_number_or_iban_and_a_number_of_one_is_taken() {
        let accounts = [
            numbered(1, Some("1003088091"), None),
            numbered(2, None, Some("NO91 1226 5604 461")),
            numbered(3, None, None),
        ];
        let of = |number, iban| account_of(&accounts, number, iban, true).map(|a| a.id);
        assert_eq!(of("1003088091", "DE81120300001003088091"), Some(1));
        assert_eq!(of("1226.56.04461", ""), Some(2));
        assert_eq!(of("1226.56.04462", ""), None);

        // What would file a statement under another account is taken.
        let taken_by = |id, number, iban| taken(&accounts, id, number, iban).map(|a| a.id);
        assert_eq!(taken_by(3, None, Some("DE81120300001003088091")), Some(1));
        assert_eq!(taken_by(3, Some("1226.56.04461"), None), Some(2));
        assert_eq!(taken_by(1, Some("1003088091"), None), None);
        assert_eq!(taken_by(3, Some("4711"), Some("NO1212345678903")), None);
    }

    #[test]
    fn a_depot_is_found_by_its_own_number_and_never_by_an_iban() {
        // Minveo's: the cash account's IBAN holds the number the depot
        // shares with it (US-85).
        let accounts = [
            numbered(1, Some("001234567006"), None),
            Account {
                depot: true,
                ..numbered(2, Some("0012 3456.7006"), None)
            },
        ];
        let depot = |number| depot_of(&accounts, number).map(|a| a.id);
        // Spaces, dots and leading zeros do not count.
        assert_eq!(depot("1234567006"), Some(2));
        assert_eq!(depot("001234567006"), Some(2));
        assert_eq!(depot("1234567007"), None);
        assert_eq!(depot("DE12701204001234567006"), None);

        // A statement's account is never a depot; a bank document's is a
        // depot only by its number, never by an IBAN.
        let of =
            |number, iban, statement| account_of(&accounts, number, iban, statement).map(|a| a.id);
        let iban = "DE12701204001234567006";
        assert_eq!(of(iban, iban, true), Some(1));
        assert_eq!(of(iban, iban, false), Some(1));
        let only_depot = &accounts[1..];
        assert_eq!(
            account_of(only_depot, iban, iban, false).map(|a| a.id),
            None
        );
        assert_eq!(
            account_of(only_depot, "1234567006", "", false).map(|a| a.id),
            Some(2)
        );
        assert_eq!(
            account_of(only_depot, "1234567006", "", true).map(|a| a.id),
            None
        );
    }

    #[tokio::test]
    async fn an_account_is_made_with_its_opening_balance_and_never_with_a_name_or_number_taken() {
        use super::{NewAccount, NotMade, make};
        let app = app(&history(accounts())).await;
        let new = |name, number, opening| NewAccount {
            name,
            depot: false,
            cash_account: None,
            bank: Some("DKB"),
            currency: "EUR",
            number,
            iban: None,
            opening,
        };
        let made = async |account: NewAccount<'_>| {
            app.ledger
                .change(async |ledger| make(ledger, account).await)
                .await
                .unwrap()
        };

        assert_eq!(
            made(new("Bargeld", Some("4711"), None)).await,
            Err(NotMade::NameTaken)
        );
        assert_eq!(
            made(new("Neu", Some("1234.56.78903"), None)).await,
            Err(NotMade::Problem(NumberProblem::Taken {
                account: "DNB brukskonto".into()
            }))
        );
        let id = made(new("Neu", Some("4711"), Some(("2024-12-31", 123_45))))
            .await
            .unwrap();

        let page: TransactionPage = get_json(&app, &transactions_path(id)).await;
        assert_eq!(page.account.number.as_deref(), Some("4711"));
        assert_eq!((page.rows.len(), page.account.balance), (1, 123_45));
        app.ledger.close().await.unwrap();
    }

    async fn id_of_account(app: &App, name: &str) -> i64 {
        let overview: Overview = get_json(app, my_money_types::OVERVIEW_PATH).await;
        overview
            .accounts()
            .find(|account| account.name == name)
            .unwrap_or_else(|| panic!("no account {name}"))
            .id
    }

    async fn correct(
        app: &App,
        id: i64,
        number: Option<&str>,
        iban: Option<&str>,
    ) -> (StatusCode, String) {
        let body = serde_json::json!({"number": number, "iban": iban});
        let response = request(app, "PUT", &account_number_path(id), Some(&body)).await;
        (response.status(), text(response).await)
    }

    /// Where the document with the bytes `of` is, as an upload of it again
    /// says.
    async fn place_of(app: &App, of: &[u8]) -> Place {
        match &upload(app, &[("igjen.pdf", of)]).await[0].outcome {
            my_money_types::Outcome::AlreadyThere { place, .. } => place.clone(),
            outcome => panic!("{outcome:?}"),
        }
    }

    fn dkb_period() -> Kind {
        Kind::Statement(Period {
            start: Some("2023-07-05".into()),
            end: "2023-10-04".into(),
        })
    }

    #[tokio::test]
    async fn a_corrected_number_takes_the_accounts_statements_with_it() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("dkb.pdf", &sample("dkb-new"))]).await;
        let dkb = id_of_account(&app, "DKB-Cash").await;
        let cash = id_of_account(&app, "Bargeld").await;

        // DKB's account has a wrong number: its statement waits to be filed.
        assert_eq!(
            correct(&app, dkb, Some(" 1012345679 "), Some("")).await.0,
            StatusCode::NO_CONTENT
        );
        let page: TransactionPage = get_json(&app, &transactions_path(dkb)).await;
        assert_eq!(
            (page.account.number.as_deref(), page.account.iban.as_deref()),
            (Some("1012345679"), None)
        );
        assert_eq!(
            place_of(&app, &sample("dkb-new")).await,
            Place::ToFile(Some(ReadDocument {
                bank: "DKB".into(),
                number: "1012345678".into(),
                kind: dkb_period(),
            }))
        );
        let list: ToFile = get_json(&app, TO_FILE_PATH).await;
        assert_eq!(list.documents.len(), 1);

        // Given to another account, the number takes the statement there.
        assert_eq!(
            correct(&app, cash, None, Some("DE22 1203 0000 1012 3456 78"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            place_of(&app, &sample("dkb-new")).await,
            Place::Filed(Filing {
                bank: "DKB".into(),
                account: Some("Bargeld".into()),
                kind: dkb_period(),
            })
        );
        // The file stays where it is: filed by the statement's own IBAN.
        assert_eq!(
            archive(&app).await,
            vec!["DKB/DE22120300001012345678/2023-07-05_2023-10-04.pdf"]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_filed_by_hand_under_the_account_moves_to_its_new_numbers_folder() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let letter = id_of(&app, &bank_document()).await;
        let how = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        let filed = request(
            &app,
            "POST",
            &my_money_types::filing_path(letter),
            Some(&how),
        )
        .await;
        assert_eq!(filed.status(), StatusCode::NO_CONTENT);
        assert_eq!(archive(&app).await, vec!["DNB/12345678903/2025-02-20.pdf"]);
        let current = id_of_account(&app, "DNB brukskonto").await;

        assert_eq!(
            correct(&app, current, Some("1234.56.78904"), None).await.0,
            StatusCode::NO_CONTENT
        );

        assert_eq!(archive(&app).await, vec!["DNB/12345678904/2025-02-20.pdf"]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_number_another_account_has_is_refused_and_changes_nothing() {
        let app = app(&history(accounts())).await;
        let cash = id_of_account(&app, "Bargeld").await;

        // The DNB current account's number, within an IBAN.
        let (status, body) = correct(&app, cash, None, Some("NO12 1234 5678 903")).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            serde_json::from_str::<NumberProblem>(&body).unwrap(),
            NumberProblem::Taken {
                account: "DNB brukskonto".into()
            }
        );
        let page: TransactionPage = get_json(&app, &transactions_path(cash)).await;
        assert_eq!((page.account.number, page.account.iban), (None, None));
        // An account keeps its own number.
        let current = id_of_account(&app, "DNB brukskonto").await;
        assert_eq!(
            correct(
                &app,
                current,
                Some("1234.56.78903"),
                Some("NO1212345678903")
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_depot_or_an_unknown_account_has_no_number_here() {
        let mut accounts = accounts();
        accounts.push(crate::history::Account {
            depot: true,
            ..account("Depot", "DNB", None)
        });
        let app = app(&history(accounts)).await;
        let depot: i64 = sqlx::query_scalar("SELECT id FROM account WHERE depot")
            .fetch_one(app.ledger.pool())
            .await
            .unwrap();

        for id in [depot, 9999] {
            assert_eq!(
                correct(&app, id, Some("1"), None).await.0,
                StatusCode::NOT_FOUND
            );
        }
        app.ledger.close().await.unwrap();
    }
}
