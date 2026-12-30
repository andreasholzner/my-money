//! The documents to file (US-19): what the app could not file by itself,
//! kept whole and listed, to open as PDF and file by hand, or delete.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use std::collections::{HashMap, hash_map::Entry};

use my_money_types::{
    AccountChoice, AccountNumber, DocumentToFile, FileAs, FileMany, FiledMany, FilingProblem,
    NewAccountDetails, NumberProblem, Proposed, ProposedAccounts, ToFile,
};

use crate::account_number::{NewAccount, NotMade, account_of, belongs, depot_of, plain};
use crate::archive;
use crate::ledger::{Changing, Ledger};
use crate::recognition;

/// GET [`my_money_types::TO_FILE_PATH`].
pub async fn list(State(ledger): State<Ledger>) -> Response {
    match read_list(&ledger).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => {
            tracing::error!("Reading the documents to file failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// GET [`my_money_types::DOCUMENT_PDF_ROUTE`]: the document's PDF, to show
/// in the browser (US-19, US-20).
pub async fn pdf(State(ledger): State<Ledger>, Path(id): Path<i64>) -> Response {
    let opened = async {
        let Some(archive::Placed { document, .. }) = archive::placed(&ledger, id).await? else {
            return anyhow::Ok(None);
        };
        let file = tokio::fs::File::open(ledger.archive_dir().join(&document.path)).await?;
        let mut response = crate::backup::stream(file, "application/pdf").await?;
        // Shown in the browser; saved, or opened by the phone's own viewer,
        // under its name in the archive rather than the address's last part.
        let name = document.path.rsplit('/').next().unwrap_or_default();
        let name: String = name
            .chars()
            .filter(|c| c.is_ascii_graphic() && *c != '"' && *c != '\\')
            .collect();
        response.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&format!("inline; filename=\"{name}\""))?,
        );
        Ok(Some(response))
    };
    match opened.await {
        Ok(Some(response)) => response,
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Opening the document {id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// DELETE [`my_money_types::DOCUMENT_ROUTE`]: removes a document of the
/// list to file, one uploaded by mistake, file and all; `409` for one that
/// is filed.
pub async fn delete(State(ledger): State<Ledger>, Path(id): Path<i64>) -> Response {
    let deleted = ledger.change(async |ledger| archive::delete(ledger, id).await);
    match deleted.await {
        Ok(done) => status_of(done).into_response(),
        Err(error) => {
            tracing::error!("Deleting the document {id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// DELETE [`my_money_types::FILING_ROUTE`]: sends a filed document back to
/// the list to file (US-22), its file and all, remembering how it was filed;
/// `409` for a statement the app recognized, whose filing is read from it,
/// and for one in the list already.
pub async fn unfile(State(ledger): State<Ledger>, Path(id): Path<i64>) -> Response {
    let sent_back = ledger.change(async |ledger| archive::send_back(ledger, id).await);
    match sent_back.await {
        Ok(done) => status_of(done).into_response(),
        Err(error) => {
            tracing::error!("Sending the document {id} back to the list failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The status of a document deleted or sent back, or why not.
fn status_of(done: Result<(), archive::NotDone>) -> StatusCode {
    match done {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(archive::NotDone::NoSuchDocument) => StatusCode::NOT_FOUND,
        Err(archive::NotDone::NotThere | archive::NotDone::Problem(_)) => StatusCode::CONFLICT,
    }
}

/// Why a document was not filed.
enum NotFiled {
    NoSuchDocument,
    /// It is filed already: not in the list.
    Filed,
    Problem(FilingProblem),
}

impl From<FilingProblem> for NotFiled {
    fn from(problem: FilingProblem) -> NotFiled {
        NotFiled::Problem(problem)
    }
}

/// POST [`my_money_types::FILING_ROUTE`]: files a document of the list as
/// the owner says.
pub async fn file(
    State(ledger): State<Ledger>,
    Path(id): Path<i64>,
    Json(how): Json<FileAs>,
) -> Response {
    match file_as(&ledger, id, how).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(NotFiled::NoSuchDocument)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(NotFiled::Filed)) => StatusCode::CONFLICT.into_response(),
        Ok(Err(NotFiled::Problem(problem))) => {
            (StatusCode::UNPROCESSABLE_ENTITY, Json(problem)).into_response()
        }
        Err(error) => {
            tracing::error!("Filing the document {id} failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// POST [`my_money_types::FILING_MANY_PATH`]: files the documents of the
/// list the owner ticked together (US-90).
pub async fn file_many(State(ledger): State<Ledger>, Json(how): Json<FileMany>) -> Response {
    match ledger
        .change(async |ledger| file_many_in(ledger, how).await)
        .await
    {
        Ok(Ok(filed)) => Json(filed).into_response(),
        Ok(Err(problem)) => (StatusCode::UNPROCESSABLE_ENTITY, Json(problem)).into_response(),
        Err(error) => {
            tracing::error!("Filing several documents failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Files each of the documents as one filed by hand (US-19), under the one
/// bank and account, or none, as the one kind, of the day its file's name
/// gives; one whose name gives none stays in the list. Refused, filing none,
/// if the bank or account does not fit, or a document is not one of the
/// list to file by hand.
/// Each is filed on its own: an error partway leaves those before it filed.
async fn file_many_in(
    ledger: &Changing<'_>,
    how: FileMany,
) -> anyhow::Result<Result<FiledMany, FilingProblem>> {
    let accounts = crate::account_number::accounts(ledger).await?;
    let account_there = how
        .account
        .as_deref()
        .is_none_or(|name| accounts.iter().any(|a| a.name == name));
    if how.bank.trim().is_empty() || !account_there {
        return Ok(Err(FilingProblem::Invalid));
    }
    let mut dated = Vec::new();
    let mut not_dated = Vec::new();
    for &id in &how.documents {
        let Some(placed) = archive::placed(ledger, id).await? else {
            return Ok(Err(FilingProblem::Invalid));
        };
        if !placed.is_to_file() || placed.document.is_read_statement() {
            return Ok(Err(FilingProblem::Invalid));
        }
        let name = placed.document.uploaded_name;
        match recognition::file_date(&name) {
            Some(date) => dated.push((id, date)),
            None => not_dated.push(name),
        }
    }
    for (id, date) in dated {
        let kind = how.kind.of(date);
        if let Err(not_done) =
            archive::file_by_hand(ledger, id, &how.bank, how.account.as_deref(), kind).await?
        {
            anyhow::bail!("the document {id}, found fit, was not filed: {not_done:?}");
        }
    }
    Ok(Ok(FiledMany { not_dated }))
}

/// Files the document `id` as the owner says. A statement filed under an
/// account that takes its number is then imported like any (US-23), as the
/// change ends.
async fn file_as(ledger: &Ledger, id: i64, how: FileAs) -> anyhow::Result<Result<(), NotFiled>> {
    ledger
        .change(async |ledger| file_as_in(ledger, id, how).await)
        .await
}

async fn file_as_in(
    ledger: &Changing<'_>,
    id: i64,
    how: FileAs,
) -> anyhow::Result<Result<(), NotFiled>> {
    let Some(placed) = archive::placed(ledger, id).await? else {
        return Ok(Err(NotFiled::NoSuchDocument));
    };
    let accounts = crate::account_number::accounts(ledger).await?;
    // A filed document is refiled by hand (US-22), but never a statement
    // the app recognized: its filing is read from it.
    let filed = !placed.is_to_file();
    let document = placed.document;
    if filed && document.is_read_statement() {
        return Ok(Err(NotFiled::Filed));
    }
    match how {
        FileAs::ByHand {
            bank,
            account,
            kind,
        } => Ok(
            archive::file_by_hand(ledger, id, &bank, account.as_deref(), kind)
                .await?
                .map_err(|not_done| match not_done {
                    archive::NotDone::NoSuchDocument => NotFiled::NoSuchDocument,
                    archive::NotDone::NotThere => NotFiled::Filed,
                    archive::NotDone::Problem(problem) => NotFiled::Problem(problem),
                }),
        ),
        FileAs::UnderAccount { account } if !filed && document.is_read_statement() => {
            under_account(ledger, &document, &accounts, &account).await
        }
        FileAs::NewAccount { account, depot } if !filed && document.is_read_statement() => {
            new_accounts(ledger, &document, account, depot).await
        }
        _ => Ok(Err(FilingProblem::Invalid.into())),
    }
}

/// Files a statement whose accounts the ledger does not have under the
/// accounts proposed for it (US-92), as the owner changed them: a new
/// account starts at the opening balance given, on the day before its first
/// statement's period, a depot is linked to its cash account; one proposed
/// that the ledger has is taken as it is, and a depot it has is linked to
/// the new cash account if it has none. Refused, making neither, if either
/// cannot be made, or if the statement would not be filed under it: its
/// statements are then filed, and imported, like any account's.
async fn new_accounts(
    ledger: &Changing<'_>,
    document: &archive::Document,
    account: Option<NewAccountDetails>,
    depot: Option<NewAccountDetails>,
) -> anyhow::Result<Result<(), NotFiled>> {
    let accounts = crate::account_number::accounts(ledger).await?;
    let number = document.number.as_deref().unwrap_or_default();
    let iban = document.iban.as_deref().unwrap_or_default();
    let existing = account_of(&accounts, number, iban, true).map(|a| a.id);
    let existing_depot = document
        .depot_number
        .as_deref()
        .map(|number| depot_of(&accounts, number).map(|depot| depot.id));
    // Each proposed account given as new is one the ledger lacks, and
    // each one it lacks is given.
    let fits = existing.is_some() == account.is_none()
        && matches!(
            (existing_depot, &depot),
            (None, None) | (Some(Some(_)), None) | (Some(None), Some(_))
        );
    if !fits {
        return Ok(Err(FilingProblem::Invalid.into()));
    }
    let first = archive::first_waiting_like(ledger, document)
        .await?
        .map(|placed| placed.document)
        .ok_or_else(|| anyhow::anyhow!("the statement {} waits no more", document.id))?;
    let account = match &account {
        Some(details) => match given(details, &first, false)? {
            Ok(given) if belongs(&given.number, &given.iban, number, iban) => Some(given),
            Ok(_) => return Ok(Err(FilingProblem::NotItsNumber.into())),
            Err(problem) => return Ok(Err(problem.into())),
        },
        None => None,
    };
    let depot = match &depot {
        Some(details) => {
            let printed = document.depot_number.as_deref().unwrap_or_default();
            match given(details, &first, true)? {
                Ok(given) if given.number.as_deref().map(plain) == Some(plain(printed)) => {
                    Some(given)
                }
                Ok(_) => return Ok(Err(FilingProblem::NotItsNumber.into())),
                Err(problem) => return Ok(Err(problem.into())),
            }
        }
        None => None,
    };
    fn as_new(given: &Given, depot: bool) -> NewAccount<'_> {
        NewAccount {
            name: &given.name,
            depot,
            cash_account: None,
            bank: Some(&given.bank),
            currency: &given.currency,
            number: given.number.as_deref(),
            iban: if depot { None } else { given.iban.as_deref() },
            opening: if depot {
                None
            } else {
                given
                    .opening
                    .as_ref()
                    .map(|(day, amount)| (day.as_str(), *amount))
            },
        }
    }
    // Both checked before either is made.
    if let (Some(account), Some(depot)) = (&account, &depot)
        && account.name == depot.name
    {
        return Ok(Err(FilingProblem::NameTaken.into()));
    }
    for (given, is_depot) in [(&account, false), (&depot, true)] {
        if let Some(given) = given
            && let Err(not_made) = crate::account_number::check(&accounts, &as_new(given, is_depot))
        {
            return Ok(Err(not_made.into()));
        }
    }
    let cash_account = match &account {
        Some(given) => match crate::account_number::make(ledger, as_new(given, false)).await? {
            Ok(id) => id,
            Err(not_made) => return Ok(Err(not_made.into())),
        },
        None => existing.ok_or_else(|| anyhow::anyhow!("no account to file under"))?,
    };
    match (&depot, existing_depot.flatten()) {
        (Some(given), _) => {
            let new = NewAccount {
                cash_account: Some(cash_account),
                ..as_new(given, true)
            };
            if let Err(not_made) = crate::account_number::make(ledger, new).await? {
                return Ok(Err(not_made.into()));
            }
        }
        (None, Some(depot)) => {
            sqlx::query(
                "UPDATE account SET cash_account_id = ? WHERE id = ? AND cash_account_id IS NULL",
            )
            .bind(cash_account)
            .bind(depot)
            .execute(ledger.pool())
            .await?;
        }
        (None, None) => {}
    }
    Ok(Ok(()))
}

impl From<NotMade> for NotFiled {
    fn from(not_made: NotMade) -> NotFiled {
        NotFiled::Problem(match not_made {
            NotMade::NameTaken => FilingProblem::NameTaken,
            NotMade::Problem(NumberProblem::Taken { account }) => {
                FilingProblem::NumberTaken { account }
            }
        })
    }
}

/// A new account as the owner gave it, trimmed, an empty number as none,
/// with the day its opening balance is booked on.
struct Given {
    name: String,
    bank: String,
    currency: String,
    number: Option<String>,
    iban: Option<String>,
    /// The day before its first statement's period, and the balance then;
    /// an account's first statement starts from nothing, and has no start.
    opening: Option<(String, i64)>,
}

/// `details` as given for an account, or a `depot`, whose first statement
/// is `first`; refused without a name, a bank or a currency, or without the
/// opening balance an account needs whose first statement has a start. A
/// depot holds no money, and has none.
fn given(
    details: &NewAccountDetails,
    first: &archive::Document,
    depot: bool,
) -> anyhow::Result<Result<Given, FilingProblem>> {
    let trimmed = |text: &str| text.trim().to_string();
    let optional = |text: &Option<String>| {
        text.as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(String::from)
    };
    let (name, bank, currency) = (
        trimmed(&details.name),
        trimmed(&details.bank),
        trimmed(&details.currency).to_uppercase(),
    );
    if name.is_empty() || bank.is_empty() || currency.is_empty() {
        return Ok(Err(FilingProblem::Invalid));
    }
    let opening = match &first.period_start {
        Some(_) if depot => None,
        Some(start) => {
            let Some(amount) = details.opening else {
                return Ok(Err(FilingProblem::NoOpeningBalance));
            };
            let format = time::macros::format_description!("[year]-[month]-[day]");
            let day = time::Date::parse(start, &format)?
                .previous_day()
                .ok_or_else(|| anyhow::anyhow!("{start} has no day before"))?
                .format(&format)?;
            Some((day, amount))
        }
        None => None,
    };
    Ok(Ok(Given {
        name,
        bank,
        currency,
        number: optional(&details.number),
        iban: optional(&details.iban).map(|iban| plain(&iban)),
        opening,
    }))
}

/// The accounts proposed for the statement `document`, which waits in the
/// list to file, its account's earliest and latest waiting statements read
/// as `first` and `latest` (US-92): its account, unless the ledger has it,
/// starting at the first's opening balance, named by the bank and the
/// latest's name for it, or the bank alone, and by its number too if
/// another account has that name; and the depot it names, if any, named the
/// same way.
fn propose(
    document: &archive::Document,
    first: Option<&recognition::Statement>,
    latest: Option<&recognition::Statement>,
    accounts: &[crate::account_number::Account],
) -> ProposedAccounts {
    let bank = document.bank.clone().unwrap_or_default();
    let number = document.number.clone().unwrap_or_default();
    let iban = document.iban.clone().filter(|iban| !iban.is_empty());
    let name = |own: Option<&str>, fallback: Option<&str>, number: &str| {
        let name = match own.or(fallback) {
            Some(own) => format!("{bank} {own}"),
            None => bank.clone(),
        };
        if accounts.iter().any(|account| account.name == name) {
            format!("{name} {number}")
        } else {
            name
        }
    };
    let opening = first.and_then(|first| first.opening.as_ref());
    let currency = opening
        .map(|money| money.currency.clone())
        .unwrap_or_default();
    let account = match account_of(accounts, &number, iban.as_deref().unwrap_or_default(), true) {
        Some(account) => Proposed::Existing {
            name: account.name.clone(),
        },
        None => Proposed::New(NewAccountDetails {
            name: name(
                latest.and_then(|latest| latest.account_name.as_deref()),
                None,
                &number,
            ),
            bank: bank.clone(),
            // A statement that prints only the IBAN (N26) gives it as its
            // number too.
            number: Some(number.clone()).filter(|number| Some(number) != iban.as_ref()),
            iban: iban.clone(),
            currency: currency.clone(),
            opening: opening.map(|money| money.amount),
        }),
    };
    let depot = document.depot_number.as_deref().map(|depot_number| {
        match depot_of(accounts, depot_number) {
            Some(depot) => Proposed::Existing {
                name: depot.name.clone(),
            },
            None => Proposed::New(NewAccountDetails {
                name: name(
                    latest
                        .and_then(|latest| latest.depot.as_ref())
                        .and_then(|depot| depot.name.as_deref()),
                    Some("Depot"),
                    depot_number,
                ),
                bank: bank.clone(),
                number: Some(depot_number.to_string()),
                iban: None,
                currency: currency.clone(),
                opening: None,
            }),
        }
    });
    ProposedAccounts { account, depot }
}

/// Files a statement whose number belongs to no account under the account
/// named `name`, which has none and takes the statement's: its statements,
/// this one and those to come, are filed under it by themselves.
async fn under_account(
    ledger: &Changing<'_>,
    document: &archive::Document,
    accounts: &[crate::account_number::Account],
    name: &str,
) -> anyhow::Result<Result<(), NotFiled>> {
    let Some(account) = accounts
        .iter()
        .find(|account| account.name == name && !account.depot && !account.numbered())
    else {
        return Ok(Err(FilingProblem::Invalid.into()));
    };
    // It would wait still, for the depot it names (US-92).
    if document
        .depot_number
        .as_deref()
        .is_some_and(|number| depot_of(accounts, number).is_none())
    {
        return Ok(Err(FilingProblem::Invalid.into()));
    }
    // Given as the account page gives it: a number another account has is
    // refused there as here.
    let number = AccountNumber {
        number: document.number.clone(),
        iban: document.iban.clone().filter(|iban| !iban.is_empty()),
    };
    Ok(crate::account_number::give(ledger, account.id, number)
        .await?
        .map_err(|_| FilingProblem::Invalid.into()))
}

/// Makes the depot proposed for the statement `id`, which waits in the
/// list only for it, its account being the ledger's (US-92), as proposed,
/// as the owner would confirm it: what the local check does with
/// Minveo's statements (US-85). The new depot's name, or `None` if the
/// statement waits for anything else, or no more.
pub async fn make_proposed_depot(ledger: &Ledger, id: i64) -> anyhow::Result<Option<String>> {
    let list = read_list(ledger).await?;
    let Some(ProposedAccounts {
        account: Proposed::Existing { .. },
        depot: Some(Proposed::New(depot)),
    }) = list
        .documents
        .into_iter()
        .find(|document| document.id == id)
        .and_then(|document| document.proposed)
    else {
        return Ok(None);
    };
    let how = FileAs::NewAccount {
        account: None,
        depot: Some(depot.clone()),
    };
    Ok(file_as(ledger, id, how).await?.ok().map(|()| depot.name))
}

/// The statement `document` is, read again: the ledger keeps only how a
/// statement is filed.
async fn read_statement(
    ledger: &Ledger,
    document: &archive::Document,
) -> anyhow::Result<Option<recognition::Statement>> {
    let pdf = tokio::fs::read(ledger.archive_dir().join(&document.path)).await?;
    Ok(tokio::task::spawn_blocking(move || recognition::recognize_statement(&pdf)).await?)
}

/// The documents waiting, oldest upload first, each statement with the
/// accounts proposed for it (US-92), with the banks of the ledger's
/// accounts and documents, those sent back to the list too (US-22), and
/// every account but the depots, by name.
async fn read_list(ledger: &Ledger) -> anyhow::Result<ToFile> {
    let waiting = archive::to_file(ledger).await?;
    let accounts = crate::account_number::accounts(ledger).await?;
    // Each account's earliest and latest statements, read once for all of
    // them.
    let mut read_ones: HashMap<i64, Option<recognition::Statement>> = HashMap::new();
    let mut documents = Vec::with_capacity(waiting.len());
    for placed in &waiting {
        let archive::Where::ToFile { read, was } = &placed.place else {
            continue;
        };
        let document = &placed.document;
        let proposed = if document.is_read_statement() {
            let like = archive::waiting_like(&waiting, document);
            let ends = [like.first(), like.last()].map(|end| end.map_or(document, |p| &p.document));
            for end in ends {
                if let Entry::Vacant(vacant) = read_ones.entry(end.id) {
                    vacant.insert(read_statement(ledger, end).await?);
                }
            }
            let [first, latest] = ends.map(|end| read_ones[&end.id].as_ref());
            Some(propose(document, first, latest, &accounts))
        } else {
            None
        };
        documents.push(DocumentToFile {
            id: document.id,
            file: document.uploaded_name.clone(),
            uploaded_at: document.uploaded_at.clone(),
            read: read.clone(),
            was: was.clone(),
            proposed,
        });
    }
    let mut banks: Vec<String> = accounts
        .iter()
        .filter_map(|account| account.bank.clone())
        .chain(archive::banks(ledger).await?)
        .collect();
    banks.sort_by_key(|bank| bank.to_lowercase());
    banks.dedup();
    let mut accounts: Vec<AccountChoice> = accounts
        .into_iter()
        .filter(|account| !account.depot)
        .map(|account| AccountChoice {
            numbered: account.numbered(),
            name: account.name,
            bank: account.bank,
        })
        .collect();
    accounts.sort_by_key(|account| account.name.to_lowercase());
    Ok(ToFile {
        documents,
        banks,
        accounts,
    })
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use crate::test_app::*;
    use axum::http::{StatusCode, header};
    use my_money_types::{
        AccountChoice, DocumentType, Filing, FilingProblem, Kind, NewAccountDetails, Outcome,
        Period, Place, Proposed, ProposedAccounts, ReadDocument, TO_FILE_PATH, ToFile,
    };

    /// The accounts without DKB's number, so its statements wait to be
    /// filed.
    fn without_dkb() -> Vec<crate::history::Account> {
        let mut accounts = accounts();
        accounts[3].number = None;
        accounts[3].iban = None;
        accounts
    }

    fn dkb_read() -> ReadDocument {
        ReadDocument {
            bank: "DKB".into(),
            number: "1012345678".into(),
            kind: Kind::Statement(Period {
                start: Some("2023-07-05".into()),
                end: "2023-10-04".into(),
            }),
        }
    }

    async fn to_file(app: &App) -> ToFile {
        get_json(app, TO_FILE_PATH).await
    }

    #[tokio::test]
    async fn the_list_has_what_waits_to_be_filed_and_the_banks_and_accounts_to_file_under() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("januar.pdf", &sample("dnb-current")),
                ("dkb.pdf", &sample("dkb-new")),
            ],
        )
        .await;

        let list = to_file(&app).await;

        let documents: Vec<_> = list
            .documents
            .iter()
            .map(|d| (d.file.as_str(), d.read.clone(), d.was.clone()))
            .collect();
        assert_eq!(
            documents,
            vec![
                ("brev.pdf", None, None),
                ("dkb.pdf", Some(dkb_read()), None)
            ]
        );
        assert_eq!(list.banks, vec!["DKB", "DNB", "N26"]);
        assert_eq!(
            list.accounts.first(),
            Some(&AccountChoice {
                name: "Bargeld".into(),
                bank: Some("DNB".into()),
                numbered: false,
            })
        );
        assert_eq!(list.accounts.len(), 5);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_in_the_list_is_already_there_when_uploaded_again() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("dkb.pdf", &sample("dkb-new")),
            ],
        )
        .await;
        let again = changed("dkb-new", "Musterstadt", "Musterstedt");

        let lines = upload(
            &app,
            &[("kopi.pdf", &bank_document()), ("igjen.pdf", &again)],
        )
        .await;

        assert_eq!(
            lines.iter().map(|l| l.outcome.clone()).collect::<Vec<_>>(),
            vec![
                Outcome::AlreadyThere {
                    place: Place::ToFile(None),
                    file: "brev.pdf".into()
                },
                Outcome::AlreadyThere {
                    place: Place::ToFile(Some(dkb_read())),
                    file: "dkb.pdf".into()
                },
            ]
        );
        assert_eq!(to_file(&app).await.documents.len(), 2);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_opens_as_its_pdf() {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let id = to_file(&app).await.documents[0].id;

        let response = request(&app, "GET", &my_money_types::document_pdf_path(id), None).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/pdf");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(body.to_vec(), bank_document());
        let none = request(
            &app,
            "GET",
            &my_money_types::document_pdf_path(id + 1),
            None,
        )
        .await;
        assert_eq!(none.status(), StatusCode::NOT_FOUND);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_document_in_the_list_can_be_deleted_but_not_one_filed() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("januar.pdf", &sample("dnb-current")),
            ],
        )
        .await;
        let document_id = id_of(&app, &bank_document()).await;
        let filed_id = id_of(&app, &sample("dnb-current")).await;

        let deleted = request(
            &app,
            "DELETE",
            &my_money_types::document_path(document_id),
            None,
        )
        .await;
        let refused = request(
            &app,
            "DELETE",
            &my_money_types::document_path(filed_id),
            None,
        )
        .await;

        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(
            archive(&app).await,
            vec!["DNB/NO1212345678903/2025-01-01_2025-01-31.pdf"]
        );
        // Gone for good: uploaded again, it is new to the app.
        let lines = upload(&app, &[("brev.pdf", &bank_document())]).await;
        assert_eq!(lines[0].outcome, Outcome::ToFile(None));
        app.ledger.close().await.unwrap();
    }

    async fn file(app: &App, id: i64, how: serde_json::Value) -> (StatusCode, String) {
        let response = request(app, "POST", &my_money_types::filing_path(id), Some(&how)).await;
        (response.status(), text(response).await)
    }

    #[tokio::test]
    async fn a_document_filed_by_hand_goes_to_its_place_in_the_archive_and_leaves_the_list() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("brev 2.pdf", &another_bank_document(2)),
                ("utskrift.pdf", &another_bank_document(3)),
            ],
        )
        .await;
        let ids: Vec<i64> = to_file(&app).await.documents.iter().map(|d| d.id).collect();

        let as_bank_document = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        assert_eq!(
            file(&app, ids[0], as_bank_document.clone()).await.0,
            StatusCode::NO_CONTENT
        );
        // Another of the same day: a name of its own.
        assert_eq!(
            file(&app, ids[1], as_bank_document).await.0,
            StatusCode::NO_CONTENT
        );
        // A new bank's statement, under no account.
        let statement = serde_json::json!({
            "how": "by_hand",
            "bank": "1822direkt",
            "account": null,
            "kind": {"statement": {"start": "2010-01-01", "end": "2010-03-31"}},
        });
        assert_eq!(
            file(&app, ids[2], statement).await.0,
            StatusCode::NO_CONTENT
        );

        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(
            archive(&app).await,
            vec![
                "1822direkt/2010-01-01_2010-03-31.pdf",
                "DNB/12345678903/2025-02-20-2.pdf",
                "DNB/12345678903/2025-02-20.pdf",
            ]
        );
        // The new bank is one of the ledger's now.
        assert!(
            to_file(&app)
                .await
                .banks
                .contains(&"1822direkt".to_string())
        );
        // Uploaded again, the bank document is where it was filed.
        let lines = upload(&app, &[("brev.pdf", &bank_document())]).await;
        assert_eq!(
            lines[0].outcome,
            Outcome::AlreadyThere {
                place: Place::Filed(Filing {
                    bank: "DNB".into(),
                    account: Some("DNB brukskonto".into()),
                    kind: Kind::bank_document("2025-02-20", None),
                }),
                file: "brev.pdf".into(),
            }
        );
        app.ledger.close().await.unwrap();
    }

    /// What is filed in the archive, not waiting in the list to file.
    async fn filed(app: &App) -> Vec<String> {
        let all = archive(app).await;
        all.into_iter()
            .filter(|path| !path.starts_with("to-file/"))
            .collect()
    }

    /// A credit card statement of DKB's, which the app leaves to file
    /// (US-86), the card holder's name changed by `n`: another one.
    fn card(n: u8) -> Vec<u8> {
        let mut bytes = document_sample("dkb-credit-card");
        let at = bytes.windows(10).position(|w| w == b"Mustermann").unwrap();
        bytes[at] = b'0' + n;
        bytes
    }

    async fn file_many(app: &App, how: serde_json::Value) -> (StatusCode, String) {
        let response = request(app, "POST", my_money_types::FILING_MANY_PATH, Some(&how)).await;
        (response.status(), text(response).await)
    }

    #[tokio::test]
    async fn documents_ticked_together_are_filed_under_one_account_each_dated_by_its_name() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                (
                    "Kreditkartenabrechnung_4907xxxxxxxx4498_per_2010_04_22.pdf",
                    &card(1),
                ),
                (
                    "Kreditkartenabrechnung_4907________4498_per_22_12_2008.pdf",
                    &card(2),
                ),
                ("Kreditkartenabrechnung.pdf", &card(3)),
                ("left alone_per_2011_01_21.pdf", &card(4)),
            ],
        )
        .await;
        let ids: Vec<i64> = to_file(&app).await.documents.iter().map(|d| d.id).collect();

        let (status, body) = file_many(
            &app,
            serde_json::json!({
                "documents": &ids[..3],
                "bank": "DNB",
                "account": "DNB brukskonto",
                "kind": "statement",
            }),
        )
        .await;

        assert_eq!(status, StatusCode::OK);
        // The one whose name has no date is named, and stays in the list,
        // with the one not ticked.
        assert_eq!(
            serde_json::from_str::<my_money_types::FiledMany>(&body).unwrap(),
            my_money_types::FiledMany {
                not_dated: vec!["Kreditkartenabrechnung.pdf".into()],
            }
        );
        let left: Vec<String> = to_file(&app)
            .await
            .documents
            .into_iter()
            .map(|d| d.file)
            .collect();
        assert_eq!(
            left,
            [
                "Kreditkartenabrechnung.pdf",
                "left alone_per_2011_01_21.pdf"
            ]
        );
        // Each a statement whose period ends on the day of its name.
        assert_eq!(
            filed(&app).await,
            vec![
                "DNB/12345678903/2008-12-22.pdf",
                "DNB/12345678903/2010-04-22.pdf",
            ]
        );
        // Filed as by hand: uploaded again, it is where it was filed.
        let lines = upload(&app, &[("again.pdf", &card(1))]).await;
        assert_eq!(
            lines[0].outcome,
            Outcome::AlreadyThere {
                place: Place::Filed(Filing {
                    bank: "DNB".into(),
                    account: Some("DNB brukskonto".into()),
                    kind: Kind::Statement(Period {
                        start: None,
                        end: "2010-04-22".into(),
                    }),
                }),
                file: "Kreditkartenabrechnung_4907xxxxxxxx4498_per_2010_04_22.pdf".into(),
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn bank_documents_ticked_together_take_the_type_given_once() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("Information_20161215.pdf", &card(1)),
                ("2022-11-06 Preise.pdf", &card(2)),
            ],
        )
        .await;
        let ids: Vec<i64> = to_file(&app).await.documents.iter().map(|d| d.id).collect();

        let (status, _) = file_many(
            &app,
            serde_json::json!({
                "documents": ids,
                "bank": "DNB",
                "account": null,
                "kind": {"bank_document": {"document_type": "change_of_terms"}},
            }),
        )
        .await;

        assert_eq!(status, StatusCode::OK);
        assert!(to_file(&app).await.documents.is_empty());
        let lines = upload(&app, &[("again.pdf", &card(2))]).await;
        assert_eq!(
            lines[0].outcome,
            Outcome::AlreadyThere {
                place: Place::Filed(Filing {
                    bank: "DNB".into(),
                    account: None,
                    kind: Kind::bank_document("2022-11-06", Some(DocumentType::ChangeOfTerms)),
                }),
                file: "2022-11-06 Preise.pdf".into(),
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn documents_ticked_together_under_an_account_there_is_not_are_all_left_in_the_list() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("Information_20161215.pdf", &card(1)),
                ("Information_20161216.pdf", &card(2)),
            ],
        )
        .await;
        let ids: Vec<i64> = to_file(&app).await.documents.iter().map(|d| d.id).collect();

        for (bank, account) in [("DNB", Some("No such account")), ("  ", None)] {
            let (status, body) = file_many(
                &app,
                serde_json::json!({
                    "documents": ids,
                    "bank": bank,
                    "account": account,
                    "kind": "statement",
                }),
            )
            .await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(
                serde_json::from_str::<FilingProblem>(&body).unwrap(),
                FilingProblem::Invalid
            );
        }
        assert_eq!(to_file(&app).await.documents.len(), 2);
        assert!(filed(&app).await.is_empty());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_recognized_bank_document_of_an_account_the_ledger_lacks_is_filed_by_hand_with_its_type()
     {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("fastrente.pdf", &document_sample("dnb-letter"))]).await;
        let list = to_file(&app).await;
        let id = list.documents[0].id;
        assert_eq!(
            list.documents[0].read,
            Some(ReadDocument {
                bank: "DNB".into(),
                number: "1234.70.22223".into(),
                kind: Kind::bank_document("2024-07-10", Some(DocumentType::Letter)),
            })
        );

        // Not a statement: no account takes its number.
        let under_account = serde_json::json!({"how": "under_account", "account": "Bargeld"});
        assert_eq!(
            file(&app, id, under_account).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": null,
            "kind": {"bank_document": {"date": "2024-07-10", "document_type": "letter"}},
        });
        assert_eq!(file(&app, id, by_hand).await.0, StatusCode::NO_CONTENT);

        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(archive(&app).await, vec!["DNB/2024-07-10_letter.pdf"]);
        let lines = upload(&app, &[("fastrente.pdf", &document_sample("dnb-letter"))]).await;
        assert_eq!(
            lines[0].outcome,
            Outcome::AlreadyThere {
                place: Place::Filed(Filing {
                    bank: "DNB".into(),
                    account: None,
                    kind: Kind::bank_document("2024-07-10", Some(DocumentType::Letter)),
                }),
                file: "fastrente.pdf".into(),
            }
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_filing_that_does_not_fit_the_document_is_refused_and_changes_nothing() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("dkb.pdf", &sample("dkb-new")),
                ("januar.pdf", &sample("dnb-current")),
            ],
        )
        .await;
        let document_id = id_of(&app, &bank_document()).await;
        let dkb_id = id_of(&app, &sample("dkb-new")).await;
        let filed_id = id_of(&app, &sample("dnb-current")).await;
        let by_hand = |bank: &str, account: Option<&str>, kind: serde_json::Value| serde_json::json!({"how": "by_hand", "bank": bank, "account": account, "kind": kind});
        let day = serde_json::json!({"bank_document": {"date": "2025-02-20"}});
        let invalid = (
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::to_string(&FilingProblem::Invalid).unwrap(),
        );

        for how in [
            by_hand(" ", None, day.clone()),
            by_hand("DNB", Some("Kein Konto"), day.clone()),
            by_hand(
                "DNB",
                None,
                serde_json::json!({"bank_document": {"date": "2025-02-30"}}),
            ),
            by_hand(
                "DNB",
                None,
                serde_json::json!({"statement": {"start": "2025-03-01", "end": "2025-02-01"}}),
            ),
        ] {
            assert_eq!(file(&app, document_id, how).await, invalid);
        }
        // What the app read of a statement is not filed by hand.
        assert_eq!(
            file(&app, dkb_id, by_hand("DKB", None, day.clone())).await,
            invalid
        );
        assert_eq!(
            file(&app, filed_id, by_hand("DNB", None, day)).await.0,
            StatusCode::CONFLICT
        );
        assert_eq!(to_file(&app).await.documents.len(), 2);
        app.ledger.close().await.unwrap();
    }

    /// The account named `name`, as its page shows it.
    async fn account(app: &App, name: &str) -> my_money_types::AccountSummary {
        let overview: my_money_types::Overview = get_json(app, my_money_types::OVERVIEW_PATH).await;
        let id = overview
            .accounts()
            .find(|account| account.name == name)
            .unwrap_or_else(|| panic!("no account {name}"))
            .id;
        let page: my_money_types::TransactionPage =
            get_json(app, &my_money_types::transactions_path(id)).await;
        page.account
    }

    #[tokio::test]
    async fn an_existing_account_takes_the_statements_number_and_its_statements_follow() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("dkb.pdf", &sample("dkb-new")),
                ("dkb gammel.pdf", &sample("dkb-old")),
            ],
        )
        .await;
        let id = id_of(&app, &sample("dkb-new")).await;
        let under = |name: &str| serde_json::json!({"how": "under_account", "account": name});

        // Not one that has a number already, nor one the ledger lacks.
        let invalid = (
            StatusCode::UNPROCESSABLE_ENTITY,
            serde_json::to_string(&FilingProblem::Invalid).unwrap(),
        );
        assert_eq!(file(&app, id, under("DNB brukskonto")).await, invalid);
        assert_eq!(file(&app, id, under("Kein Konto")).await, invalid);
        assert_eq!(
            file(&app, id, under("DKB-Cash")).await.0,
            StatusCode::NO_CONTENT
        );

        // Both statements of the account are filed under it now.
        assert!(to_file(&app).await.documents.is_empty());
        let dkb = account(&app, "DKB-Cash").await;
        assert_eq!(dkb.number.as_deref(), Some("1012345678"));
        assert_eq!(dkb.iban.as_deref(), Some("DE22120300001012345678"));
        // Its next statement matches by itself.
        let next = changed("dkb-new", "04.10.2023 um", "04.11.2023 um");
        let lines = upload(&app, &[("neu.pdf", &next)]).await;
        assert!(
            matches!(&lines[0].outcome, Outcome::Filed(f) if f.account.as_deref() == Some("DKB-Cash")),
            "{lines:?}"
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_account_taking_a_statements_number_takes_what_was_filed_by_hand_under_it_into_its_folder()
     {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let letter = id_of(&app, &bank_document()).await;
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "DKB",
            "account": "DKB-Cash",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        assert_eq!(file(&app, letter, by_hand).await.0, StatusCode::NO_CONTENT);
        // An account without a number has no folder: it lies in its bank's.
        assert_eq!(archive(&app).await, vec!["DKB/2025-02-20.pdf"]);
        upload(&app, &[("dkb.pdf", &sample("dkb-new"))]).await;
        let statement = id_of(&app, &sample("dkb-new")).await;

        let under = serde_json::json!({"how": "under_account", "account": "DKB-Cash"});
        assert_eq!(file(&app, statement, under).await.0, StatusCode::NO_CONTENT);

        assert_eq!(
            archive(&app).await,
            vec![
                "DKB/DE22120300001012345678/2023-07-05_2023-10-04.pdf",
                "DKB/DE22120300001012345678/2025-02-20.pdf",
            ]
        );
        // Put where it belongs, it stays there.
        let before = archive(&app).await;
        app.ledger.change(async |_| Ok(())).await.unwrap();
        assert_eq!(archive(&app).await, before);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_renamed_account_keeps_what_was_filed_by_hand_under_it_where_it_is() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let letter = id_of(&app, &bank_document()).await;
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        assert_eq!(file(&app, letter, by_hand).await.0, StatusCode::NO_CONTENT);

        let id = account(&app, "DNB brukskonto").await.id;
        let renamed = request(
            &app,
            "PUT",
            &my_money_types::account_name_path(id),
            Some(&serde_json::json!({"name": "Brukskonto"})),
        )
        .await;
        assert_eq!(renamed.status(), StatusCode::NO_CONTENT);

        assert_eq!(archive(&app).await, vec!["DNB/12345678903/2025-02-20.pdf"]);
        let filed: my_money_types::Archive = get_json(&app, my_money_types::ARCHIVE_PATH).await;
        let json = serde_json::to_string(&filed).unwrap();
        assert!(json.contains("\"Brukskonto\""), "{json}");
        assert!(!json.contains("DNB brukskonto"), "{json}");
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn one_tap_makes_the_account_proposed_and_files_its_statements_under_it() {
        let app = app(&history(without_dkb())).await;
        // DKB's statement of 2023 in the old layout, with another opening
        // balance than the later one's.
        let first = changed("dkb-old", " 1.000,00 H", " 1.234,56 H");
        upload(
            &app,
            &[("dkb.pdf", &sample("dkb-new")), ("dkb gammel.pdf", &first)],
        )
        .await;

        // The later statement chosen: the account still starts at the first's.
        let filed = file_as_proposed(&app, &sample("dkb-new"), |_| {}).await;

        assert_eq!(filed.0, StatusCode::NO_CONTENT, "{filed:?}");
        assert!(to_file(&app).await.documents.is_empty());
        let made = account(&app, "DKB Girokonto").await;
        assert_eq!(
            (
                made.currency.as_str(),
                made.number.as_deref(),
                made.iban.as_deref(),
                made.balance
            ),
            (
                "EUR",
                Some("1012345678"),
                Some("DE22120300001012345678"),
                1_234_56
            )
        );
        let overview: my_money_types::Overview =
            get_json(&app, my_money_types::OVERVIEW_PATH).await;
        let group = overview
            .groups
            .iter()
            .find(|g| g.accounts.iter().any(|a| a.name == "DKB Girokonto"))
            .unwrap();
        assert_eq!(group.kind, my_money_types::GroupKind::Bank("DKB".into()));
        // The opening balance is on the day before the first statement's
        // period.
        let page: my_money_types::TransactionPage =
            get_json(&app, &my_money_types::transactions_path(made.id)).await;
        let rows: Vec<_> = page
            .rows
            .iter()
            .map(|r| (r.date.as_str(), r.amount))
            .collect();
        assert_eq!(rows, vec![("2022-12-30", 1_234_56)]);
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn each_field_of_the_account_proposed_can_be_changed_before() {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("dkb.pdf", &sample("dkb-new"))]).await;

        let filed = file_as_proposed(&app, &sample("dkb-new"), |new| {
            new.name = " Lønnskonto ".into();
            new.bank = "Deutsche Kreditbank".into();
            new.number = Some("10 1234 5678".into());
            new.iban = Some("DE22 1203 0000 1012 3456 78".into());
            new.currency = "eur".into();
            new.opening = Some(-5_00);
        })
        .await;

        assert_eq!(filed.0, StatusCode::NO_CONTENT, "{filed:?}");
        let made = account(&app, "Lønnskonto").await;
        assert_eq!(
            (
                made.currency.as_str(),
                made.number.as_deref(),
                made.iban.as_deref(),
                made.balance
            ),
            (
                "EUR",
                Some("10 1234 5678"),
                Some("DE22120300001012345678"),
                -5_00
            )
        );
        let overview: my_money_types::Overview =
            get_json(&app, my_money_types::OVERVIEW_PATH).await;
        assert!(
            overview.groups.iter().any(|g| g.kind
                == my_money_types::GroupKind::Bank("Deutsche Kreditbank".into())
                && g.accounts.iter().any(|a| a.name == "Lønnskonto")),
            "{overview:?}"
        );
        assert!(to_file(&app).await.documents.is_empty());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_account_proposed_as_changed_is_refused_if_it_cannot_be_made_or_take_the_statement()
    {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("dkb.pdf", &sample("dkb-new"))]).await;
        let problem = |problem: FilingProblem| {
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                serde_json::to_string(&problem).unwrap(),
            )
        };
        let pdf = sample("dkb-new");

        assert_eq!(
            file_as_proposed(&app, &pdf, |new| new.name = "DKB-Cash".into()).await,
            problem(FilingProblem::NameTaken)
        );
        assert_eq!(
            file_as_proposed(&app, &pdf, |new| new.name = "  ".into()).await,
            problem(FilingProblem::Invalid)
        );
        assert_eq!(
            file_as_proposed(&app, &pdf, |new| new.currency = String::new()).await,
            problem(FilingProblem::Invalid)
        );
        assert_eq!(
            file_as_proposed(&app, &pdf, |new| new.opening = None).await,
            problem(FilingProblem::NoOpeningBalance)
        );
        // Its statement would not be filed under it.
        assert_eq!(
            file_as_proposed(&app, &pdf, |new| {
                new.number = Some("1012345679".into());
                new.iban = None;
            })
            .await,
            problem(FilingProblem::NotItsNumber)
        );
        // N26 Konto has that IBAN.
        assert_eq!(
            file_as_proposed(&app, &pdf, |new| {
                new.iban = Some("DE11 1001 1001 2600 0000 01".into());
            })
            .await,
            problem(FilingProblem::NumberTaken {
                account: "N26 Konto".into()
            })
        );
        assert_eq!(to_file(&app).await.documents.len(), 1);
        let overview: my_money_types::Overview =
            get_json(&app, my_money_types::OVERVIEW_PATH).await;
        assert_eq!(overview.accounts().count(), 5);
        app.ledger.close().await.unwrap();
    }

    /// The proposal for the document waiting with the PDF `pdf`.
    async fn proposal_for(app: &App, pdf: &[u8]) -> Option<ProposedAccounts> {
        let id = id_of(app, pdf).await;
        to_file(app)
            .await
            .documents
            .into_iter()
            .find(|d| d.id == id)
            .and_then(|d| d.proposed)
    }

    fn new_details(proposed: &Proposed) -> NewAccountDetails {
        match proposed {
            Proposed::New(details) => details.clone(),
            Proposed::Existing { name } => panic!("{name} proposed as existing"),
        }
    }

    #[tokio::test]
    async fn a_statement_of_an_account_the_ledger_lacks_proposes_one_filled_in_from_it() {
        let mut accounts = without_dkb();
        accounts.retain(|a| a.name != "DNB Sparekonto Pluss");
        let app = app(&history(accounts)).await;
        // The later statement waits too: the account starts at the first's.
        let first = changed("dkb-old", " 1.000,00 H", " 1.234,56 H");
        upload(
            &app,
            &[
                ("dkb.pdf", &sample("dkb-new")),
                ("alt.pdf", &first),
                ("sparing.pdf", &sample("dnb-savings")),
            ],
        )
        .await;

        let proposed = proposal_for(&app, &sample("dkb-new")).await;

        assert_eq!(
            proposed,
            Some(ProposedAccounts {
                account: Proposed::New(NewAccountDetails {
                    name: "DKB Girokonto".into(),
                    bank: "DKB".into(),
                    number: Some("1012345678".into()),
                    iban: Some("DE22120300001012345678".into()),
                    currency: "EUR".into(),
                    opening: Some(1_234_56),
                }),
                depot: None,
            })
        );
        // Named as the statement names the account.
        let dnb = proposal_for(&app, &sample("dnb-savings")).await.unwrap();
        assert_eq!(new_details(&dnb.account).name, "DNB Sparekonto Pluss");
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_proposed_name_another_account_has_is_told_apart_by_the_number() {
        let mut accounts = without_dkb();
        accounts[1].number = None;
        let app = app(&history(accounts)).await;
        upload(&app, &[("sparing.pdf", &sample("dnb-savings"))]).await;

        let dnb = proposal_for(&app, &sample("dnb-savings")).await.unwrap();

        assert_eq!(
            new_details(&dnb.account).name,
            "DNB Sparekonto Pluss 1234.60.11112"
        );
        app.ledger.close().await.unwrap();
    }

    /// Uploads DKB's statement as if it named the depot `1012 345 678`
    /// beside its account, as Minveo's do (US-85): no recognizer reads a
    /// depot yet, so the test says what one would have read.
    async fn upload_naming_a_depot(app: &App) {
        upload(app, &[("dkb.pdf", &sample("dkb-new"))]).await;
        let id = id_of(app, &sample("dkb-new")).await;
        sqlx::query("UPDATE document SET depot_number = '1012 345 678' WHERE id = ?")
            .bind(id)
            .execute(app.ledger.pool())
            .await
            .unwrap();
    }

    /// The ledger's depot, numbered as the statement names it.
    fn depot() -> crate::history::Account {
        crate::history::Account {
            name: "Fondsdepot".into(),
            currency: "EUR".into(),
            bank: Some("DKB".into()),
            closed: false,
            depot: true,
            loan: false,
            number: Some("1012345678".into()),
            iban: None,
        }
    }

    /// The name of the depot whose cash account the account `name` is, as
    /// its page says.
    async fn depot_of(app: &App, name: &str) -> Option<String> {
        let id = account(app, name).await.id;
        let page: my_money_types::TransactionPage =
            get_json(app, &my_money_types::transactions_path(id)).await;
        let depot = page.account.depot?;
        page.depots
            .into_iter()
            .find(|choice| choice.id == depot)
            .map(|choice| choice.name)
    }

    #[tokio::test]
    async fn a_statement_naming_a_depot_too_proposes_both_and_one_tap_makes_them_linked() {
        let app = app(&history(without_dkb())).await;
        upload_naming_a_depot(&app).await;

        let proposed = proposal_for(&app, &sample("dkb-new")).await.unwrap();
        assert_eq!(new_details(&proposed.account).name, "DKB Girokonto");
        assert_eq!(
            proposed.depot.as_ref().map(new_details),
            Some(NewAccountDetails {
                name: "DKB Depot".into(),
                bank: "DKB".into(),
                number: Some("1012 345 678".into()),
                iban: None,
                currency: "EUR".into(),
                opening: None,
            })
        );
        // Not under an account without a number: it would wait still.
        let id = id_of(&app, &sample("dkb-new")).await;
        let under = serde_json::json!({"how": "under_account", "account": "DKB-Cash"});
        assert_eq!(
            file(&app, id, under).await.0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let filed = file_as_proposed(&app, &sample("dkb-new"), |_| {}).await;

        assert_eq!(filed.0, StatusCode::NO_CONTENT, "{filed:?}");
        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(
            depot_of(&app, "DKB Girokonto").await.as_deref(),
            Some("DKB Depot")
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_depot_the_ledger_has_is_taken_as_it_is_and_linked_to_the_new_cash_account() {
        let mut accounts = without_dkb();
        accounts.push(depot());
        let app = app(&history(accounts)).await;
        upload_naming_a_depot(&app).await;

        let proposed = proposal_for(&app, &sample("dkb-new")).await.unwrap();
        assert_eq!(
            proposed.depot,
            Some(Proposed::Existing {
                name: "Fondsdepot".into()
            })
        );
        // The depot's number, which the IBAN contains, is no account's.
        assert_eq!(new_details(&proposed.account).name, "DKB Girokonto");
        let filed = file_as_proposed(&app, &sample("dkb-new"), |_| {}).await;

        assert_eq!(filed.0, StatusCode::NO_CONTENT, "{filed:?}");
        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(
            depot_of(&app, "DKB Girokonto").await.as_deref(),
            Some("Fondsdepot")
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_of_a_cash_account_the_ledger_has_waits_for_its_depot_and_proposes_it() {
        let app = app(&history(accounts())).await;
        upload_naming_a_depot(&app).await;

        let proposed = proposal_for(&app, &sample("dkb-new")).await;
        assert_eq!(
            proposed.as_ref().map(|p| &p.account),
            Some(&Proposed::Existing {
                name: "DKB-Cash".into()
            })
        );
        assert_eq!(
            proposed.and_then(|p| p.depot).map(|d| new_details(&d).name),
            Some("DKB Depot".into())
        );
        // A depot whose number is not the statement's is refused.
        let id = id_of(&app, &sample("dkb-new")).await;
        let depot = |number: &str| {
            serde_json::json!({"how": "new_account", "account": null, "depot": {
                "name": "Depot", "bank": "DKB", "number": number, "iban": null,
                "currency": "EUR", "opening": null,
            }})
        };
        assert_eq!(
            file(&app, id, depot("1012345679")).await,
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                serde_json::to_string(&FilingProblem::NotItsNumber).unwrap()
            )
        );
        assert_eq!(
            file(&app, id, depot("1012345678")).await.0,
            StatusCode::NO_CONTENT
        );

        assert!(to_file(&app).await.documents.is_empty());
        assert_eq!(depot_of(&app, "DKB-Cash").await.as_deref(), Some("Depot"));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_new_account_from_its_first_statement_starts_at_nothing() {
        let app = app(&history(without_dkb())).await;
        upload(&app, &[("ny.pdf", &sample("dnb-first"))]).await;

        let (status, _) = file_as_proposed(&app, &sample("dnb-first"), |new| {
            new.name = "Fastrente".into();
        })
        .await;

        assert_eq!(status, StatusCode::NO_CONTENT);
        let made = account(&app, "Fastrente").await;
        assert_eq!((made.currency.as_str(), made.balance), ("NOK", 0));
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn converting_again_puts_what_was_filed_by_hand_under_an_account_gone_back_in_the_list() {
        let app = app(&history(without_dkb())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("brev 2.pdf", &another_bank_document(2)),
            ],
        )
        .await;
        let ids: Vec<i64> = to_file(&app).await.documents.iter().map(|d| d.id).collect();
        let under = |account: Option<&str>| {
            serde_json::json!({
                "how": "by_hand",
                "bank": "DNB",
                "account": account,
                "kind": {"bank_document": {"date": "2025-02-20"}},
            })
        };
        file(&app, ids[0], under(Some("Bargeld"))).await;
        file(&app, ids[1], under(None)).await;

        // Converted again without the cash account.
        let mut without_cash = without_dkb();
        without_cash.remove(4);
        crate::conversion::put(&app.ledger, &history(without_cash))
            .await
            .unwrap();

        let list = to_file(&app).await;
        let documents: Vec<_> = list
            .documents
            .iter()
            .map(|d| (d.file.as_str(), d.was.clone()))
            .collect();
        assert_eq!(
            documents,
            vec![(
                "brev.pdf",
                Some(Filing {
                    bank: "DNB".into(),
                    account: Some("Bargeld".into()),
                    kind: Kind::bank_document("2025-02-20", None),
                })
            )]
        );
        // Filed again, it moves to its new place.
        assert_eq!(
            file(&app, ids[0], under(None)).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            archive(&app).await,
            vec!["DNB/2025-02-20-2.pdf", "DNB/2025-02-20.pdf"]
        );
        app.ledger.close().await.unwrap();
    }

    async fn things_to_do(app: &App) -> Vec<my_money_types::ThingToDo> {
        let things: my_money_types::ThingsToDo =
            get_json(app, my_money_types::THINGS_TO_DO_PATH).await;
        things.lines
    }

    #[tokio::test]
    async fn the_things_to_do_have_a_line_with_the_number_of_documents_to_file() {
        let app = app(&history(without_dkb())).await;
        let to_file_line = |lines: Vec<my_money_types::ThingToDo>| {
            lines
                .into_iter()
                .find(|line| line.kind() == my_money_types::TaskKind::ToFile)
        };
        assert_eq!(to_file_line(things_to_do(&app).await), None);

        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("dkb.pdf", &sample("dkb-new")),
                ("januar.pdf", &sample("dnb-current")),
            ],
        )
        .await;

        assert_eq!(
            to_file_line(things_to_do(&app).await),
            Some(my_money_types::ThingToDo::ToFile { documents: 2 })
        );
        app.ledger.close().await.unwrap();
    }

    /// The bytes the backup pulls of the archive's file at `path`.
    async fn backed_up(app: &App, path: &str) -> Vec<u8> {
        let response = request(app, "GET", &format!("/api/backup/documents/{path}"), None).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    #[tokio::test]
    async fn a_document_filed_by_hand_is_refiled_and_moves_to_its_new_place_unchanged() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let id = id_of(&app, &bank_document()).await;
        let letter = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        assert_eq!(
            file(&app, id, letter.clone()).await.0,
            StatusCode::NO_CONTENT
        );
        // Filed again as it is: it stays where it is.
        assert_eq!(file(&app, id, letter).await.0, StatusCode::NO_CONTENT);
        assert_eq!(archive(&app).await, vec!["DNB/12345678903/2025-02-20.pdf"]);

        let statement = serde_json::json!({
            "how": "by_hand",
            "bank": "N26",
            "account": "N26 Konto",
            "kind": {"statement": {"start": "2025-03-01", "end": "2025-03-31"}},
        });
        assert_eq!(file(&app, id, statement).await.0, StatusCode::NO_CONTENT);

        let opened: my_money_types::ArchivedDocument =
            get_json(&app, &my_money_types::document_path(id)).await;
        assert_eq!(
            opened.filing,
            Filing {
                bank: "N26".into(),
                account: Some("N26 Konto".into()),
                kind: Kind::Statement(Period {
                    start: Some("2025-03-01".into()),
                    end: "2025-03-31".into(),
                }),
            }
        );
        assert!(!opened.recognized);
        let moved = "N26/DE11100110012600000001/2025-03-01_2025-03-31.pdf";
        assert_eq!(archive(&app).await, vec![moved]);
        assert_eq!(backed_up(&app, moved).await, bank_document());
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_recognized_bank_document_is_refiled_by_hand_but_a_recognized_statement_is_not() {
        let app = app(&history(accounts())).await;
        upload(
            &app,
            &[
                ("gebühren.pdf", &document_sample("n26-fee-statement")),
                ("n26.pdf", &sample("n26")),
            ],
        )
        .await;
        let fees = id_of(&app, &document_sample("n26-fee-statement")).await;
        let statement = id_of(&app, &sample("n26")).await;
        let opened: my_money_types::ArchivedDocument =
            get_json(&app, &my_money_types::document_path(fees)).await;
        assert!(opened.recognized && opened.refilable);
        let read: my_money_types::ArchivedDocument =
            get_json(&app, &my_money_types::document_path(statement)).await;
        assert!(read.recognized && !read.refilable);
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "N26",
            "account": null,
            "kind": {"bank_document": {"date": "2025-03-17", "document_type": "letter"}},
        });

        // A statement the app recognized is filed as it reads it.
        assert_eq!(
            file(&app, statement, by_hand.clone()).await.0,
            StatusCode::CONFLICT
        );
        // Only filed by hand: no account takes a bank document's number.
        assert_eq!(
            file(
                &app,
                fees,
                serde_json::json!({"how": "under_account", "account": "Bargeld"})
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(file(&app, fees, by_hand).await.0, StatusCode::NO_CONTENT);

        let opened: my_money_types::ArchivedDocument =
            get_json(&app, &my_money_types::document_path(fees)).await;
        assert!(!opened.recognized);
        assert_eq!(
            opened.filing,
            Filing {
                bank: "N26".into(),
                account: None,
                kind: Kind::bank_document("2025-03-17", Some(DocumentType::Letter)),
            }
        );
        assert_eq!(
            archive(&app).await,
            vec![
                "N26/2025-03-17_letter.pdf",
                "N26/DE11100110012600000001/2025-01-01_2025-01-31.pdf",
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_filed_document_is_sent_back_to_the_list_with_how_it_was_filed() {
        let app = app(&history(accounts())).await;
        upload(
            &app,
            &[
                ("brev.pdf", &bank_document()),
                ("gebühren.pdf", &document_sample("n26-fee-statement")),
                ("n26.pdf", &sample("n26")),
            ],
        )
        .await;
        let letter = id_of(&app, &bank_document()).await;
        let fees = id_of(&app, &document_sample("n26-fee-statement")).await;
        let statement = id_of(&app, &sample("n26")).await;
        let letter_filing = serde_json::json!({
            "how": "by_hand",
            "bank": "DNB",
            "account": "DNB brukskonto",
            "kind": {"bank_document": {"date": "2025-02-20"}},
        });
        file(&app, letter, letter_filing.clone()).await;
        let back =
            async |id: i64| request(&app, "DELETE", &my_money_types::filing_path(id), None).await;

        // Not a statement the app recognized.
        assert_eq!(back(statement).await.status(), StatusCode::CONFLICT);
        assert_eq!(back(letter).await.status(), StatusCode::NO_CONTENT);
        assert_eq!(back(fees).await.status(), StatusCode::NO_CONTENT);
        // Nor one in the list already, nor one that is not there at all.
        assert_eq!(back(letter).await.status(), StatusCode::CONFLICT);
        assert_eq!(back(letter + 100).await.status(), StatusCode::NOT_FOUND);

        let list = to_file(&app).await;
        let documents: Vec<_> = list
            .documents
            .iter()
            .map(|d| (d.file.as_str(), d.read.clone(), d.was.clone()))
            .collect();
        assert_eq!(
            documents,
            vec![
                (
                    "brev.pdf",
                    None,
                    Some(Filing {
                        bank: "DNB".into(),
                        account: Some("DNB brukskonto".into()),
                        kind: Kind::bank_document("2025-02-20", None),
                    })
                ),
                (
                    "gebühren.pdf",
                    None,
                    Some(Filing {
                        bank: "N26".into(),
                        account: Some("N26 Konto".into()),
                        kind: Kind::bank_document("2025-03-17", Some(DocumentType::FeeStatement)),
                    })
                ),
            ]
        );
        let opened = request(&app, "GET", &my_money_types::document_path(letter), None).await;
        assert_eq!(opened.status(), StatusCode::NOT_FOUND);
        let paths = archive(&app).await;
        assert_eq!(paths.len(), 3);
        assert_eq!(
            paths.iter().filter(|p| p.starts_with("to-file/")).count(),
            2,
            "{paths:?}"
        );
        // In the list, it is filed again, or deleted, as any other.
        assert_eq!(
            file(&app, letter, letter_filing).await.0,
            StatusCode::NO_CONTENT
        );
        let deleted = request(&app, "DELETE", &my_money_types::document_path(fees), None).await;
        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            archive(&app).await,
            vec![
                "DNB/12345678903/2025-02-20.pdf",
                "N26/DE11100110012600000001/2025-01-01_2025-01-31.pdf",
            ]
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_statement_recognized_after_one_filed_by_hand_in_its_place_is_filed_beside_it() {
        let app = app(&history(accounts())).await;
        upload(&app, &[("brev.pdf", &bank_document())]).await;
        let id = id_of(&app, &bank_document()).await;
        let by_hand = serde_json::json!({
            "how": "by_hand",
            "bank": "N26",
            "account": "N26 Konto",
            "kind": {"statement": {"start": "2025-01-01", "end": "2025-01-31"}},
        });
        assert_eq!(file(&app, id, by_hand).await.0, StatusCode::NO_CONTENT);

        let lines = upload(&app, &[("n26.pdf", &sample("n26"))]).await;

        assert!(
            matches!(lines[0].outcome, Outcome::Imported { .. }),
            "{lines:?}"
        );
        assert_eq!(
            archive(&app).await,
            vec![
                "N26/DE11100110012600000001/2025-01-01_2025-01-31-2.pdf",
                "N26/DE11100110012600000001/2025-01-01_2025-01-31.pdf",
            ]
        );
        app.ledger.close().await.unwrap();
    }
}
