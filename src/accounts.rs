//! The accounts as the SPA shows them (ADR-0006): the overview of every
//! account with its balance (US-70), and each account's transactions
//! (US-16). Read only: nothing here changes the ledger.

use crate::holdings::UnitsFrom;
use axum::{
    Json,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use std::{cmp::Ordering, collections::BTreeMap};

use my_money_types::{
    AccountName, AccountSummary, Categorized, Device, Facts, Group, GroupKind, Money, OtherSide,
    Overview, OverviewQuery, ReportingCurrency, SplitLine, TradeLine, TransactionPage,
    TransactionQuery, TransactionRow,
};

use crate::language::Language;
use crate::ledger::Ledger;
use crate::reporting_currency;
use crate::split::{AUTOMATIC, By};
use crate::transfer::{DERIVED, MATCHED};

/// GET [`my_money_types::DEVICE_PATH`]: the device's language and
/// Whether the account, a row `account`, is closed, as SQL: closed in
/// KMyMoney, or on the closing date the owner set (US-82).
pub(crate) const CLOSED: &str = "(account.closed OR account.closing_date IS NOT NULL)";

/// reporting currency (US-53).
pub async fn device(language: Language, headers: HeaderMap) -> Json<Device> {
    Json(Device {
        language: language.shared(),
        reporting_currency: reporting_currency::of_device(&headers),
        trend_choice: crate::report::trend_choice_of_device(&headers),
    })
}

/// GET [`my_money_types::OVERVIEW_PATH`], its names ordered as the device's
/// language orders them, its net worth converted into the reporting
/// currency of an [`OverviewQuery`] (US-53).
pub async fn overview(
    State(ledger): State<Ledger>,
    language: Language,
    query: Result<Query<OverviewQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match read_overview(&ledger, language, query.currency).await {
        Ok(overview) => Json(overview).into_response(),
        Err(error) => {
            tracing::error!("Reading the overview failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Every account with its balance, a depot's the value of its securities
/// (US-61), and a depot that never held one left out: the accounts by bank, a
/// loan under its bank too, then those at no bank (US-75). The banks come in
/// the order of how many transactions their accounts had in the last three
/// months, the most first, then by name; within a group the accounts come the
/// same way, then by balance, the higher first, then by name. The net worth
/// adds up all of them per currency, a loan's negative balance included.
///
/// The net worth of each currency is converted into `currency` at the
/// latest rate (US-53).
async fn read_overview(
    ledger: &Ledger,
    language: Language,
    currency: ReportingCurrency,
) -> anyhow::Result<Overview> {
    let today = ledger.today().to_string();
    let mut rows: Vec<OverviewRow> = sqlx::query_as(&format!(
        "SELECT account.id, account.name, account.currency, account.bank, {CLOSED} AS closed, \
                coalesce(sum(leg.amount), 0) AS balance, \
                (SELECT count(DISTINCT recent_leg.txn_id) FROM leg AS recent_leg \
                 JOIN txn ON txn.id = recent_leg.txn_id \
                 WHERE recent_leg.account_id = account.id AND {recent_leg}) AS recent \
         FROM account LEFT JOIN leg ON leg.account_id = account.id \
         WHERE NOT account.depot \
         GROUP BY account.id",
        recent_leg = in_last_three_months("recent_leg"),
    ))
    .bind(&today)
    .fetch_all(ledger.pool())
    .await?;
    // The depots, their balance the market value of their securities (US-61); one
    // holding none counts as closed.
    let mut depots: Vec<OverviewRow> = sqlx::query_as(&format!(
        "SELECT account.id, account.name, account.currency, account.bank, {CLOSED} AS closed, \
                0 AS balance, \
                (SELECT count(DISTINCT trade.txn_id) FROM trade \
                 JOIN txn ON txn.id = trade.txn_id \
                 WHERE trade.depot_id = account.id \
                   AND txn.date >= date(?, '-3 months')) AS recent \
         FROM account WHERE account.depot",
    ))
    .bind(&today)
    .fetch_all(ledger.pool())
    .await?;
    let securities = crate::securities::of_depots(ledger).await?;
    depots.retain_mut(|depot| {
        let Some(of_depot) = securities.iter().find(|of| of.id == depot.id) else {
            return false;
        };
        depot.balance = of_depot.total.value;
        depot.closed |= !of_depot.holds();
        depot.securities = true;
        true
    });
    rows.extend(depots);
    // A transfer between two accounts of one bank counts once for the bank.
    let banks: BTreeMap<String, i64> = sqlx::query_as(&format!(
        "SELECT account.bank, count(DISTINCT leg.txn_id) \
         FROM account JOIN leg ON leg.account_id = account.id \
         JOIN txn ON txn.id = leg.txn_id \
         WHERE account.bank IS NOT NULL AND NOT account.depot AND {recent} \
         GROUP BY account.bank",
        recent = in_last_three_months("leg"),
    ))
    .bind(&today)
    .fetch_all(ledger.pool())
    .await?
    .into_iter()
    .collect();

    let collator = language.collator();
    rows.sort_by(|a, b| {
        (b.recent.cmp(&a.recent))
            .then(b.balance.cmp(&a.balance))
            .then_with(|| collator.compare(&a.name, &b.name))
    });
    let mut groups: Vec<Group> = Vec::new();
    let mut net_worth: BTreeMap<String, i64> = BTreeMap::new();
    for row in rows {
        let kind = match row.bank {
            Some(bank) => GroupKind::Bank(bank),
            None => GroupKind::NoBank,
        };
        *net_worth.entry(row.currency.clone()).or_default() += row.balance;
        let account = AccountSummary {
            id: row.id,
            name: row.name,
            currency: row.currency,
            closed: row.closed,
            balance: row.balance,
            number: None,
            iban: None,
            without_statements: false,
            closing_date: None,
            result: None,
            depot: None,
            securities: row.securities,
        };
        match groups.iter_mut().find(|group| group.kind == kind) {
            Some(group) => group.accounts.push(account),
            None => groups.push(Group {
                kind,
                accounts: vec![account],
            }),
        }
    }
    groups.sort_by(|a, b| match (&a.kind, &b.kind) {
        (GroupKind::Bank(a), GroupKind::Bank(b)) => {
            let recent = |bank| banks.get(bank).copied().unwrap_or(0);
            (recent(b).cmp(&recent(a))).then_with(|| collator.compare(a, b))
        }
        (GroupKind::Bank(_), GroupKind::NoBank) => Ordering::Less,
        (GroupKind::NoBank, GroupKind::Bank(_)) => Ordering::Greater,
        (GroupKind::NoBank, GroupKind::NoBank) => Ordering::Equal,
    });
    let net_worth: Vec<Money> = net_worth
        .into_iter()
        .map(|(currency, amount)| Money { currency, amount })
        .collect();
    let day = reporting_currency::latest_day(ledger);
    let amounts: Vec<(Money, time::Date)> =
        net_worth.iter().map(|money| (money.clone(), day)).collect();
    let converted = ledger
        .rates()
        .convert(&amounts, currency.code())
        .await
        .into_iter()
        .zip(&net_worth)
        .filter_map(|(converted, money)| Some((money.currency.clone(), converted?)))
        .collect();
    Ok(Overview {
        groups,
        net_worth,
        reporting_currency: currency,
        converted,
    })
}

/// An account of the overview, with how many transactions it had in the
/// last three months.
#[derive(sqlx::FromRow)]
struct OverviewRow {
    id: i64,
    name: String,
    currency: String,
    bank: Option<String>,
    closed: bool,
    balance: i64,
    recent: i64,
    /// It is a depot (US-61).
    #[sqlx(default)]
    securities: bool,
}

/// The condition on the leg `leg` of `txn` that it was booked within the
/// three months up to today, bound as its one parameter, by which the
/// overview orders the banks and accounts (US-75): on its own date, if it
/// has one (US-44).
fn in_last_three_months(leg: &str) -> String {
    format!("coalesce({leg}.date, txn.date) >= date(?, '-3 months')")
}

/// How many rows a page of transactions has.
const PAGE_SIZE: usize = 50;

/// GET [`my_money_types::transactions_path`]: a page of one account's
/// transactions, in the device's language. Not found for a depot, which has
/// no money of its own.
pub async fn transactions(
    State(ledger): State<Ledger>,
    Path(account_id): Path<i64>,
    language: Language,
    query: Result<Query<TransactionQuery>, QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match read_page(&ledger, account_id, &query, language).await {
        Ok(Some(page)) => Json(page).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            tracing::error!("Reading the transactions failed: {error:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// One leg of the account, with what the list shows of its transaction.
#[derive(sqlx::FromRow)]
struct Leg {
    id: i64,
    txn_id: i64,
    date: String,
    payee: Option<String>,
    payee_intermediary: bool,
    amount: i64,
    statement_text: Option<String>,
    balance: i64,
    date_of_use: Option<String>,
    value_date: Option<String>,
    other_party: Option<String>,
    kind: Option<String>,
    bank_category: Option<String>,
    iban: Option<String>,
    bic: Option<String>,
    reference: Option<String>,
    original_amount: Option<i64>,
    original_currency: Option<String>,
    exchange_rate: Option<String>,
    card_fee: Option<i64>,
    archive_reference: Option<String>,
    wkn: Option<String>,
    /// Its statement does not add up (US-34).
    possibly_changing: bool,
    /// Its category was set automatically (US-38).
    automatic: bool,
    /// Imported from a statement.
    imported: bool,
    /// Derived (US-80).
    derived: bool,
    /// The account it is set to be a transfer to (US-47), and its name.
    transfer_to: Option<i64>,
    transfer_to_name: Option<String>,
    /// The security of the trade its transaction is, if any, and the
    /// units, with where they come from (US-82).
    security: Option<String>,
    units: Option<i64>,
    units_from: Option<UnitsFrom>,
}

impl Leg {
    /// The trade it is, as its row shows it (US-82): units neither of a
    /// distribution, nor of a trade with none known.
    fn trade(&self) -> Option<TradeLine> {
        Some(TradeLine {
            security: self.security.clone()?,
            units: self
                .units
                .filter(|_| !matches!(self.units_from, Some(UnitsFrom::None | UnitsFrom::Unknown))),
            worked_out: matches!(
                self.units_from,
                Some(UnitsFrom::Change | UnitsFrom::Shared | UnitsFrom::Adjustment)
            ),
        })
    }

    /// What the statement prints of it besides (US-23).
    fn facts(&self) -> Facts {
        Facts {
            date_of_use: self.date_of_use.clone(),
            value_date: self.value_date.clone(),
            other_party: self.other_party.clone(),
            kind: self.kind.clone(),
            bank_category: self.bank_category.clone(),
            iban: self.iban.clone(),
            bic: self.bic.clone(),
            reference: self.reference.clone(),
            original: self
                .original_amount
                .zip(self.original_currency.clone())
                .map(|(amount, currency)| Money { currency, amount }),
            exchange_rate: self.exchange_rate.clone(),
            card_fee: self.card_fee,
            archive_reference: self.archive_reference.clone(),
            security: self.wkn.clone(),
        }
    }

    fn matches(&self, search: &Search) -> bool {
        let holds = |text: &Option<String>| {
            text.as_ref()
                .is_some_and(|text| text.to_lowercase().contains(&search.text))
        };
        holds(&self.payee)
            || holds(&self.statement_text)
            || search.amount == Some(self.amount.abs())
    }
}

/// What a search looks for: text in the payee or the statement text, any
/// case, or an amount, either sign.
struct Search {
    text: String,
    amount: Option<i64>,
}

impl Search {
    fn of(query: &str) -> Option<Search> {
        let query = query.trim();
        (!query.is_empty()).then(|| Search {
            text: query.to_lowercase(),
            amount: my_money_types::parse_amount(query).map(i64::abs),
        })
    }
}

async fn read_page(
    ledger: &Ledger,
    account_id: i64,
    query: &TransactionQuery,
    language: Language,
) -> anyhow::Result<Option<TransactionPage>> {
    #[allow(clippy::type_complexity)]
    let account: Option<(
        i64,
        String,
        String,
        bool,
        i64,
        Option<String>,
        Option<String>,
        bool,
        Option<String>,
    )> = sqlx::query_as(&format!(
        "SELECT account.id, account.name, account.currency, {CLOSED}, \
                coalesce((SELECT sum(amount) FROM leg WHERE leg.account_id = account.id), 0), \
                account.number, account.iban, account.without_statements, account.closing_date \
         FROM account WHERE account.id = ? AND NOT account.depot",
    ))
    .bind(account_id)
    .fetch_optional(ledger.pool())
    .await?;
    let Some((id, name, currency, closed, balance, number, iban, without_statements, closing_date)) =
        account
    else {
        return Ok(None);
    };
    let years: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT substr(coalesce(leg.date, txn.date), 1, 4) \
         FROM leg JOIN txn ON txn.id = leg.txn_id \
         WHERE leg.account_id = ? ORDER BY 1 DESC",
    )
    .bind(account_id)
    .fetch_all(ledger.pool())
    .await?;

    // Every leg, newest first, each with the balance once it is counted:
    // on the day its statement booked it, the leg that came in of a
    // transfer matched from two statements too (US-44).
    // A few thousand at most: filtered here, where any case of any letter
    // compares as it should.
    let legs: Vec<Leg> = sqlx::query_as(&format!(
        "SELECT leg.id, txn.id AS txn_id, coalesce(leg.date, txn.date) AS date, payee.name AS payee, \
                coalesce(payee.intermediary, 0) AS payee_intermediary, leg.amount, \
                leg.statement_text, leg.date_of_use, leg.value_date, leg.other_party, \
                leg.kind, leg.bank_category, leg.iban, leg.bic, \
                leg.reference, leg.original_amount, leg.original_currency, \
                leg.exchange_rate, leg.card_fee, leg.archive_reference, leg.wkn, \
                EXISTS (SELECT 1 FROM statement_import \
                        WHERE statement_import.document_id = leg.document_id \
                          AND statement_import.difference <> 0) AS possibly_changing, \
                EXISTS (SELECT 1 FROM split WHERE split.txn_id = txn.id \
                          AND {AUTOMATIC}) AS automatic, \
                leg.source = 'statement' AS imported, \
                {DERIVED} AS derived, leg.transfer_to, \
                (SELECT name FROM account AS other WHERE other.id = leg.transfer_to) \
                  AS transfer_to_name, \
                trade.security, trade.units, trade.units_from, \
                sum(leg.amount) OVER (ORDER BY coalesce(leg.date, txn.date), txn.id, leg.id) \
                  AS balance \
         FROM leg JOIN txn ON txn.id = leg.txn_id LEFT JOIN payee ON payee.id = txn.payee_id \
         LEFT JOIN (SELECT trade.txn_id, security.name AS security, trade.units, \
                           trade.units_from, \
                           row_number() OVER (PARTITION BY trade.txn_id ORDER BY trade.id) AS nth \
                    FROM trade JOIN security ON security.id = trade.security_id) AS trade \
           ON trade.txn_id = txn.id AND trade.nth = 1 \
         WHERE leg.account_id = ? \
         ORDER BY coalesce(leg.date, txn.date) DESC, txn.id DESC, leg.id DESC",
    ))
    .bind(account_id)
    .fetch_all(ledger.pool())
    .await?;

    let mut from = legs.iter();
    if let Some(before) = query.before {
        from.by_ref().find(|leg| leg.id == before);
    }
    let search = query.search.as_deref().and_then(Search::of);
    let mut page: Vec<&Leg> = from
        .skip_while(|leg| query.at.is_some_and(|at| leg.id != at))
        .skip_while(|leg| query.until.as_ref().is_some_and(|until| leg.date > *until))
        .filter(|leg| search.as_ref().is_none_or(|search| leg.matches(search)))
        .filter(|leg| !query.automatic || leg.automatic)
        .take(PAGE_SIZE + 1)
        .collect();
    let more = page.len() > PAGE_SIZE;
    page.truncate(PAGE_SIZE);

    let txn_ids = serde_json::to_string(&page.iter().map(|leg| leg.txn_id).collect::<Vec<_>>())?;
    let tree = crate::category::load(ledger.pool()).await?;
    let splits: Vec<SplitRow> = sqlx::query_as(
        "SELECT split.txn_id, split.category_id, split.amount, split.currency, split.origin, \
                split.note \
         FROM split \
         WHERE split.txn_id IN (SELECT value FROM json_each(?)) \
         ORDER BY split.id",
    )
    .bind(&txn_ids)
    .fetch_all(ledger.pool())
    .await?;
    let others: Vec<OtherLeg> = sqlx::query_as(&format!(
        "SELECT leg.txn_id, leg.id, leg.account_id, account.name AS account_name, leg.amount, \
                account.currency, {MATCHED} AS automatic \
         FROM leg JOIN account ON account.id = leg.account_id JOIN txn ON txn.id = leg.txn_id \
         WHERE leg.txn_id IN (SELECT value FROM json_each(?)) AND leg.account_id <> ? \
         ORDER BY leg.id",
    ))
    .bind(&txn_ids)
    .bind(account_id)
    .fetch_all(ledger.pool())
    .await?;

    let leg_ids: Vec<i64> = page.iter().map(|leg| leg.id).collect();
    let may = crate::transfer::may_of_legs(ledger.pool(), &leg_ids).await?;

    let rows = page
        .into_iter()
        .map(|leg| {
            let (status, may) = may.get(&leg.id).copied().unwrap_or_default();
            let splits_of = splits.iter().filter(|split| split.txn_id == leg.txn_id);
            let splits: Vec<SplitLine> = splits_of
                .clone()
                .map(|split| SplitLine {
                    category_id: split.category_id,
                    category: tree.path(split.category_id, language.shared()),
                    amount: split.amount,
                    currency: split.currency.clone(),
                    note: split.note.clone(),
                })
                .collect();
            let category = match splits.as_slice() {
                [] => Categorized::None,
                [one] => Categorized::One {
                    name: one.category.clone(),
                },
                parts => Categorized::Split { parts: parts.len() },
            };
            let category_from_kmymoney = splits_of
                .clone()
                .any(|split| By::of(split.origin.as_deref()) == By::KMyMoney);
            let category_guess =
                splits_of
                    .clone()
                    .find_map(|split| match By::of(split.origin.as_deref()) {
                        By::App(guess) => Some(guess),
                        By::Owner | By::KMyMoney => None,
                    });
            let transfer = others
                .iter()
                .find(|other| other.txn_id == leg.txn_id)
                .map(|other| OtherSide {
                    account_id: other.account_id,
                    account_name: other.account_name.clone(),
                    row_id: other.id,
                    amount: other.amount,
                    currency: other.currency.clone(),
                    automatic: other.automatic,
                });
            TransactionRow {
                id: leg.id,
                date: leg.date.clone(),
                payee: leg.payee.clone(),
                payee_intermediary: leg.payee_intermediary,
                amount: leg.amount,
                balance: leg.balance,
                category,
                category_from_kmymoney,
                category_guess,
                transfer_to: match (&transfer, leg.transfer_to, &leg.transfer_to_name) {
                    (None, Some(id), Some(name)) => Some(AccountName {
                        id,
                        name: name.clone(),
                    }),
                    _ => None,
                },
                transfer,
                imported: leg.imported,
                derived: leg.derived,
                status,
                may,
                statement_text: leg.statement_text.clone(),
                splits,
                facts: leg.facts(),
                possibly_changing: leg.possibly_changing,
                trade: leg.trade(),
            }
        })
        .collect();
    // The depots, by name, each with its cash account, if it has one.
    let mut depots: Vec<(i64, String, Option<i64>)> =
        sqlx::query_as("SELECT id, name, cash_account_id FROM account WHERE depot ORDER BY id")
            .fetch_all(ledger.pool())
            .await?;
    depots.sort_by(|a, b| language.collator().compare(&a.1, &b.1));
    Ok(Some(TransactionPage {
        account: AccountSummary {
            id,
            name,
            currency,
            closed,
            balance,
            number,
            iban,
            without_statements,
            closing_date,
            result: crate::without_statements::result_of(ledger, id, language).await?,
            depot: depots
                .iter()
                .find(|(_, _, cash_account)| *cash_account == Some(id))
                .map(|(depot, _, _)| *depot),
            securities: false,
        },
        depots: depots
            .into_iter()
            .map(|(id, name, _)| AccountName { id, name })
            .collect(),
        years: years.iter().filter_map(|year| year.parse().ok()).collect(),
        rows,
        more,
    }))
}

/// A part of a transaction in a category, named in the device's language.
#[derive(sqlx::FromRow)]
struct SplitRow {
    txn_id: i64,
    category_id: i64,
    amount: i64,
    currency: String,
    origin: Option<String>,
    note: Option<String>,
}

/// A transaction's leg on another account than the one listed.
#[derive(sqlx::FromRow)]
struct OtherLeg {
    txn_id: i64,
    id: i64,
    account_id: i64,
    account_name: String,
    amount: i64,
    currency: String,
    automatic: bool,
}

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;
    use crate::config::Password;
    use crate::history::{Account, Category, History, Leg, Split, Transaction};
    use crate::totp::{Secret, code_at, unix_now};
    use axum::{Router, body::Body, http::Request, http::header};
    use serde::de::DeserializeOwned;
    use tower::ServiceExt;

    const PASSWORD: &str = "correct horse battery staple";

    /// The app over a ledger holding `history`, and a session that opens it.
    async fn app(history: &History) -> (Router, String, Ledger, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        crate::conversion::put(&ledger, history).await.unwrap();
        let auth = crate::auth::Auth::new(ledger.clone(), Password::new(PASSWORD.into()).unwrap())
            .with_failure_delay(std::time::Duration::ZERO);
        let app = crate::http::router(
            ledger.clone(),
            auth,
            crate::versions::Versions::unversioned(),
            data.path().join("spa"),
        );
        let session = session(&app).await;
        (app, session, ledger, data)
    }

    /// Logs in and sets up the second factor, as the owner did once.
    async fn session(app: &Router) -> String {
        let response = send(
            app,
            "POST",
            "/login",
            &format!("password={}", PASSWORD.replace(' ', "+")),
            None,
        )
        .await;
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        let session = set_cookie.split(';').next().unwrap().to_string();
        let page = text(send(app, "GET", "/second-factor", "", Some(&session)).await).await;
        let (_, rest) = page.split_once(r#"<code id="secret">"#).unwrap();
        let secret = Secret::from_base32(rest.split_once("</code>").unwrap().0).unwrap();
        let form = format!("code={}", code_at(&secret, unix_now()));
        send(app, "POST", "/second-factor", &form, Some(&session)).await;
        session
    }

    async fn send(
        app: &Router,
        method: &str,
        path: &str,
        form: &str,
        cookie: Option<&str>,
    ) -> Response {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        app.clone()
            .oneshot(request.body(Body::from(form.to_string())).unwrap())
            .await
            .unwrap()
    }

    async fn text(response: Response) -> String {
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    async fn get_json<T: DeserializeOwned>(app: &Router, path: &str, cookie: &str) -> T {
        let response = send(app, "GET", path, "", Some(cookie)).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        serde_json::from_str(&text(response).await).unwrap()
    }

    fn account(name: &str, currency: &str, bank: Option<&str>) -> Account {
        Account {
            name: name.into(),
            currency: currency.into(),
            bank: bank.map(Into::into),
            closed: false,
            depot: false,
            loan: false,
            number: None,
            iban: None,
        }
    }

    fn leg(account: usize, amount: i64) -> Leg {
        Leg {
            account,
            amount,
            statement_text: None,
        }
    }

    fn transaction(date: &str, legs: Vec<Leg>) -> Transaction {
        Transaction {
            date: date.into(),
            payee: None,
            legs,
            splits: vec![],
            trades: vec![],
            opening: false,
        }
    }

    // The accounts of `accounts()`, by position.
    const DNB_CURRENT: usize = 0;
    const DNB_SAVINGS: usize = 1;
    const N26: usize = 2;
    const CASH: usize = 3;
    const OLD_SAVINGS: usize = 4;
    const HOUSE_LOAN: usize = 5;

    fn accounts() -> Vec<Account> {
        vec![
            account("DNB brukskonto", "NOK", Some("DNB")),
            account("DNB sparekonto", "NOK", Some("DNB")),
            account("N26 Konto", "EUR", Some("N26")),
            account("Bargeld", "EUR", None),
            Account {
                closed: true,
                ..account("Altes Sparbuch", "EUR", None)
            },
            Account {
                loan: true,
                ..account("Huslån", "NOK", Some("DNB"))
            },
            Account {
                depot: true,
                ..account("Depot", "EUR", Some("N26"))
            },
        ]
    }

    fn categories() -> Vec<Category> {
        vec![
            Category {
                name_de: "Haushalt".into(),
                name_no: "Husholdning".into(),
                parent: None,
            },
            Category {
                name_de: "Lebensmittel".into(),
                name_no: "Dagligvarer".into(),
                parent: Some(0),
            },
            Category {
                name_de: "Gehalt".into(),
                name_no: "Lønn".into(),
                parent: None,
            },
        ]
    }

    fn split(category: usize, amount: i64, currency: &str) -> Split {
        Split {
            category,
            amount,
            currency: currency.into(),
        }
    }

    #[tokio::test]
    async fn the_overview_shows_every_account_with_its_balance_grouped_by_bank() {
        let history = History {
            accounts: accounts(),
            categories: categories(),
            transactions: vec![
                transaction("2020-01-01", vec![leg(DNB_CURRENT, 1_000_00)]),
                transaction("2020-02-01", vec![leg(DNB_CURRENT, -250_50)]),
                transaction("2020-01-01", vec![leg(DNB_SAVINGS, 50_000_00)]),
                transaction("2020-01-01", vec![leg(N26, 300_00)]),
                transaction("2020-01-01", vec![leg(CASH, 20_00)]),
                transaction("2004-12-30", vec![leg(OLD_SAVINGS, 10_00)]),
                transaction("2005-01-10", vec![leg(OLD_SAVINGS, -10_00)]),
                transaction("2020-01-01", vec![leg(HOUSE_LOAN, -2_000_000_00)]),
                transaction("2020-03-01", vec![leg(HOUSE_LOAN, 10_000_00)]),
            ],
            ..History::default()
        };
        let (app, session, ledger, _data) = app(&history).await;

        let overview: Overview = get_json(&app, "/api/overview", &session).await;

        type Shown<'a> = Vec<(GroupKind, Vec<(&'a str, &'a str, bool, i64)>)>;
        let groups: Shown = overview
            .groups
            .iter()
            .map(|group| {
                (
                    group.kind.clone(),
                    group
                        .accounts
                        .iter()
                        .map(|a| (a.name.as_str(), a.currency.as_str(), a.closed, a.balance))
                        .collect(),
                )
            })
            .collect();
        // The depot, which never held a security, is left out (US-61).
        assert_eq!(
            groups,
            vec![
                (
                    GroupKind::Bank("DNB".into()),
                    vec![
                        ("DNB sparekonto", "NOK", false, 50_000_00),
                        ("DNB brukskonto", "NOK", false, 749_50),
                        ("Huslån", "NOK", false, -1_990_000_00),
                    ]
                ),
                (
                    GroupKind::Bank("N26".into()),
                    vec![("N26 Konto", "EUR", false, 300_00)]
                ),
                (
                    GroupKind::NoBank,
                    vec![
                        ("Bargeld", "EUR", false, 20_00),
                        ("Altes Sparbuch", "EUR", true, 0),
                    ]
                ),
            ]
        );
        // Accounts count positive, the loan negative.
        assert_eq!(
            overview.net_worth,
            vec![
                Money {
                    currency: "EUR".into(),
                    amount: 320_00
                },
                Money {
                    currency: "NOK".into(),
                    amount: 749_50 + 50_000_00 - 1_990_000_00
                },
            ]
        );
        ledger.close().await.unwrap();
    }

    /// The day `days` before today, as the ledger writes dates.
    fn days_ago(days: i64) -> String {
        (crate::clock::TEST_DAY - time::Duration::days(days)).to_string()
    }

    /// Each group's kind and its accounts' names, in the order shown.
    fn group_and_account_names(overview: &Overview) -> Vec<(GroupKind, Vec<&str>)> {
        overview
            .groups
            .iter()
            .map(|group| {
                let names = group.accounts.iter().map(|a| a.name.as_str()).collect();
                (group.kind.clone(), names)
            })
            .collect()
    }

    #[tokio::test]
    async fn the_banks_and_accounts_used_most_in_the_last_three_months_come_first() {
        let open = |name, bank: Option<&str>| account(name, "NOK", bank);
        let history = History {
            accounts: vec![
                open("A-Bank alt", Some("A-Bank")),   // 0
                open("B-Bank Konto", Some("B-Bank")), // 1
                open("C-Bank Konto", Some("C-Bank")), // 2
                open("D-Bank Rest", Some("D-Bank")),  // 3
                open("D-Bank Mehr", Some("D-Bank")),  // 4
                open("D-Bank Viel", Some("D-Bank")),  // 5
                open("D-Bank Aktiv", Some("D-Bank")), // 6
                open("Bargeld", None),                // 7
                open("Kasse", None),                  // 8
                Account {
                    loan: true,
                    ..open("Huslån", Some("A-Bank")) // 9
                },
                Account {
                    loan: true,
                    ..open("Billån", Some("B-Bank")) // 10
                },
                open("D-Bank Klein", Some("D-Bank")), // 11
            ],
            categories: categories(),
            transactions: vec![
                // A-Bank: busy long ago, idle lately but for one loan payment,
                // which counts for the bank.
                transaction("2020-01-01", vec![leg(0, 1_00)]),
                transaction("2020-01-02", vec![leg(0, 1_00)]),
                transaction("2020-01-03", vec![leg(0, 1_00)]),
                transaction(&days_ago(100), vec![leg(0, 1_00)]),
                transaction("2020-01-01", vec![leg(9, -1_000_00)]),
                transaction(&days_ago(20), vec![leg(9, 10_00)]),
                // B-Bank: three lately, as many as D-Bank, so the name puts it first.
                transaction(&days_ago(10), vec![leg(1, 1_00)]),
                transaction(&days_ago(11), vec![leg(1, 1_00)]),
                transaction(&days_ago(12), vec![leg(1, 1_00)]),
                // C-Bank: one lately, as many as A-Bank, so it comes after it.
                transaction(&days_ago(10), vec![leg(2, 1_00)]),
                // D-Bank: three lately.
                transaction(&days_ago(5), vec![leg(6, 1_00)]),
                transaction(&days_ago(6), vec![leg(6, 1_00)]),
                // A transfer between two of its accounts counts once for the bank.
                transaction(&days_ago(7), vec![leg(6, -1_00), leg(4, 1_00)]),
                // Mehr and Viel tie at none lately; the higher balance comes first.
                transaction("2020-01-01", vec![leg(5, 500_00)]),
                transaction("2020-01-01", vec![leg(4, 100_00)]),
                // Rest ties with Viel on both, so the name decides; Klein has
                // less and comes after them, though its name is first.
                transaction("2020-01-01", vec![leg(3, 500_00)]),
                transaction("2020-01-01", vec![leg(11, 100_00)]),
                // At no bank: Kasse used within the three months, Bargeld not.
                transaction(&days_ago(80), vec![leg(8, 1_00)]),
                // A loan is ordered like any account of its bank.
                transaction("2020-01-01", vec![leg(10, -2_000_00)]),
            ],
            ..History::default()
        };
        let (app, session, ledger, _data) = app(&history).await;

        let overview: Overview = get_json(&app, "/api/overview", &session).await;

        assert_eq!(
            group_and_account_names(&overview),
            vec![
                (
                    GroupKind::Bank("B-Bank".into()),
                    vec!["B-Bank Konto", "Billån"]
                ),
                (
                    GroupKind::Bank("D-Bank".into()),
                    vec![
                        "D-Bank Aktiv",
                        "D-Bank Mehr",
                        "D-Bank Rest",
                        "D-Bank Viel",
                        "D-Bank Klein"
                    ]
                ),
                (
                    GroupKind::Bank("A-Bank".into()),
                    vec!["Huslån", "A-Bank alt"]
                ),
                (GroupKind::Bank("C-Bank".into()), vec!["C-Bank Konto"]),
                (GroupKind::NoBank, vec!["Kasse", "Bargeld"]),
            ]
        );
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn names_come_in_the_alphabetical_order_of_the_language_regardless_of_case() {
        let history = History {
            accounts: vec![
                account("Ølkasse", "NOK", None),
                account("Zinsen", "EUR", None),
                account("Ärzte", "EUR", None),
                account("bargeld", "EUR", None),
                account("Østkonto", "NOK", Some("Øst Bank")),
                account("Vestkonto", "NOK", Some("Vest Bank")),
            ],
            categories: categories(),
            ..History::default()
        };
        let (app, session, ledger, _data) = app(&history).await;

        let german: Overview = get_json(&app, "/api/overview", &session).await;
        let norwegian: Overview = get_json(
            &app,
            "/api/overview",
            &format!("my_money_language=nb; {session}"),
        )
        .await;

        let banks = |overview: &Overview| -> Vec<GroupKind> {
            overview.groups.iter().map(|g| g.kind.clone()).collect()
        };
        let at_no_bank = |overview: &Overview| -> Vec<String> {
            let group = overview.groups.last().unwrap();
            group.accounts.iter().map(|a| a.name.clone()).collect()
        };
        assert_eq!(
            banks(&german),
            vec![
                GroupKind::Bank("Øst Bank".into()),
                GroupKind::Bank("Vest Bank".into()),
                GroupKind::NoBank
            ]
        );
        assert_eq!(
            at_no_bank(&german),
            vec!["Ärzte", "bargeld", "Ølkasse", "Zinsen"]
        );
        assert_eq!(
            banks(&norwegian),
            vec![
                GroupKind::Bank("Vest Bank".into()),
                GroupKind::Bank("Øst Bank".into()),
                GroupKind::NoBank
            ]
        );
        assert_eq!(
            at_no_bank(&norwegian),
            vec!["bargeld", "Zinsen", "Ärzte", "Ølkasse"]
        );
        ledger.close().await.unwrap();
    }

    fn paid(date: &str, payee: &str, text: &str, amount: i64, splits: Vec<Split>) -> Transaction {
        Transaction {
            payee: Some(payee.into()),
            legs: vec![Leg {
                statement_text: Some(text.into()),
                ..leg(DNB_CURRENT, amount)
            }],
            splits,
            ..transaction(date, vec![])
        }
    }

    /// The rows of a page as (date, payee, amount, balance, category).
    fn rows(page: &TransactionPage) -> Vec<(&str, Option<&str>, i64, i64, Categorized)> {
        page.rows
            .iter()
            .map(|r| {
                (
                    r.date.as_str(),
                    r.payee.as_deref(),
                    r.amount,
                    r.balance,
                    r.category.clone(),
                )
            })
            .collect()
    }

    fn one(name: &str) -> Categorized {
        Categorized::One { name: name.into() }
    }

    #[tokio::test]
    async fn an_accounts_transactions_come_newest_first_with_the_running_balance() {
        let history = History {
            accounts: accounts(),
            categories: categories(),
            transactions: vec![
                paid(
                    "2023-01-25",
                    "Arbeitgeber GmbH",
                    "LOHN",
                    3_000_00,
                    vec![split(2, 3_000_00, "NOK")],
                ),
                paid(
                    "2023-02-03",
                    "Rema 1000",
                    "REMA 1000 OSLO",
                    -800_00,
                    vec![split(1, -800_00, "NOK")],
                ),
                paid(
                    "2023-02-03",
                    "Kiwi",
                    "KIWI MAJORSTUEN",
                    -200_00,
                    vec![split(1, -150_00, "NOK"), split(0, -50_00, "NOK")],
                ),
                paid(
                    "2024-07-01",
                    "Kiwi",
                    "KIWI",
                    -100_00,
                    vec![split(1, -100_00, "NOK")],
                ),
                transaction("2023-01-01", vec![leg(N26, 5_00)]),
            ],
            ..History::default()
        };
        let (app, session, ledger, _data) = app(&history).await;
        let path = format!(
            "/api/accounts/{}/transactions",
            account_id(&app, &session, "DNB brukskonto").await
        );

        let page: TransactionPage = get_json(&app, &path, &session).await;

        assert_eq!(page.account.name, "DNB brukskonto");
        assert_eq!(page.account.balance, 1_900_00);
        assert_eq!(page.years, vec![2024, 2023]);
        // On one day, in the order they were recorded.
        assert_eq!(
            rows(&page),
            vec![
                (
                    "2024-07-01",
                    Some("Kiwi"),
                    -100_00,
                    1_900_00,
                    one("Haushalt › Lebensmittel")
                ),
                (
                    "2023-02-03",
                    Some("Kiwi"),
                    -200_00,
                    2_000_00,
                    Categorized::Split { parts: 2 }
                ),
                (
                    "2023-02-03",
                    Some("Rema 1000"),
                    -800_00,
                    2_200_00,
                    one("Haushalt › Lebensmittel")
                ),
                (
                    "2023-01-25",
                    Some("Arbeitgeber GmbH"),
                    3_000_00,
                    3_000_00,
                    one("Gehalt")
                ),
            ]
        );
        assert!(!page.more);
        // The details: the statement text, and the splits.
        let split_row = &page.rows[1];
        assert_eq!(split_row.statement_text.as_deref(), Some("KIWI MAJORSTUEN"));
        assert_eq!(
            split_row.splits,
            vec![
                SplitLine {
                    category_id: 2,
                    category: "Haushalt › Lebensmittel".into(),
                    amount: -150_00,
                    currency: "NOK".into(),
                    note: None,
                },
                SplitLine {
                    category_id: 1,
                    category: "Haushalt".into(),
                    amount: -50_00,
                    currency: "NOK".into(),
                    note: None,
                },
            ]
        );
        // In Norwegian, the categories' Norwegian names.
        let cookie = format!("my_money_language=nb; {session}");
        let page: TransactionPage = get_json(&app, &path, &cookie).await;
        assert_eq!(page.rows[0].category, one("Husholdning › Dagligvarer"));
        ledger.close().await.unwrap();
    }

    /// The id the overview gives the account called `name`.
    async fn account_id(app: &Router, session: &str, name: &str) -> i64 {
        let overview: Overview = get_json(app, "/api/overview", session).await;
        overview
            .groups
            .iter()
            .flat_map(|g| &g.accounts)
            .find(|a| a.name == name)
            .unwrap()
            .id
    }

    /// One purchase a day on the current account, from 1.1.2020 on.
    fn daily_purchases(days: i64) -> History {
        let start = time::macros::date!(2020 - 01 - 01);
        History {
            accounts: accounts(),
            categories: categories(),
            transactions: (0..days)
                .map(|day| {
                    let date = (start + time::Duration::days(day)).to_string();
                    paid(&date, "Rema 1000", "REMA", -(day + 1) * 100, vec![])
                })
                .collect(),
            ..History::default()
        }
    }

    #[tokio::test]
    async fn the_list_comes_in_pages_each_after_the_last_row_of_the_one_before() {
        let (app, session, ledger, _data) = app(&daily_purchases(120)).await;
        let path = format!(
            "/api/accounts/{}/transactions",
            account_id(&app, &session, "DNB brukskonto").await
        );

        let first: TransactionPage = get_json(&app, &path, &session).await;
        let after =
            |page: &TransactionPage| format!("{path}?before={}", page.rows.last().unwrap().id);
        let second: TransactionPage = get_json(&app, &after(&first), &session).await;
        let third: TransactionPage = get_json(&app, &after(&second), &session).await;

        assert_eq!((first.rows.len(), first.more), (50, true));
        assert_eq!((second.rows.len(), second.more), (50, true));
        assert_eq!((third.rows.len(), third.more), (20, false));
        let dates: Vec<&str> = [&first, &second, &third]
            .iter()
            .flat_map(|page| page.rows.iter().map(|r| r.date.as_str()))
            .collect();
        assert_eq!(dates.first(), Some(&"2020-04-29"));
        assert_eq!(dates[50], "2020-03-10");
        assert_eq!(dates.last(), Some(&"2020-01-01"));
        // Every row once, the running balance continuing across the pages.
        assert!(dates.windows(2).all(|pair| pair[0] > pair[1]));
        assert_eq!(
            second.rows[0].balance,
            first.rows[49].balance - first.rows[49].amount
        );
        assert_eq!(third.rows.last().unwrap().balance, -100);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_list_jumps_to_the_end_of_a_chosen_month_or_year() {
        let (app, session, ledger, _data) = app(&daily_purchases(400)).await;
        let path = format!(
            "/api/accounts/{}/transactions",
            account_id(&app, &session, "DNB brukskonto").await
        );

        let march: TransactionPage =
            get_json(&app, &format!("{path}?until=2020-03-31"), &session).await;
        let year: TransactionPage =
            get_json(&app, &format!("{path}?until=2020-12-31"), &session).await;

        assert_eq!(march.rows[0].date, "2020-03-31");
        assert_eq!(march.rows[0].balance, -(1..=91).sum::<i64>() * 100);
        assert!(march.more);
        assert_eq!(year.rows[0].date, "2020-12-31");
        assert_eq!(year.years, vec![2021, 2020]);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_search_finds_transactions_by_payee_statement_text_or_amount() {
        let history = History {
            accounts: accounts(),
            categories: categories(),
            transactions: vec![
                paid(
                    "2023-01-25",
                    "Arbeitgeber GmbH",
                    "LOHN JANUAR",
                    3_000_00,
                    vec![],
                ),
                paid(
                    "2023-02-03",
                    "Rema 1000",
                    "REMA 1000 OSLO",
                    -1_234_50,
                    vec![],
                ),
                paid(
                    "2023-02-04",
                    "Ärztehaus",
                    "PRAXIS DR. MÜLLER",
                    -45_00,
                    vec![],
                ),
                paid("2023-02-05", "Kiwi", "KIWI", -12_00, vec![]),
            ],
            ..History::default()
        };
        let (app, session, ledger, _data) = app(&history).await;
        let path = format!(
            "/api/accounts/{}/transactions",
            account_id(&app, &session, "DNB brukskonto").await
        );
        let found = async |search: &str| -> Vec<(Option<String>, i64)> {
            let page: TransactionPage =
                get_json(&app, &format!("{path}?search={search}"), &session).await;
            page.rows
                .into_iter()
                .map(|r| (r.payee, r.balance))
                .collect()
        };
        let rema = vec![(Some("Rema 1000".to_string()), 1_765_50)];

        // By payee, in any case of any letter.
        assert_eq!(found("rema").await, rema);
        assert_eq!(
            found("%C3%A4rzte").await,
            vec![(Some("Ärztehaus".to_string()), 1_720_50)]
        );
        // By statement text.
        assert_eq!(found("m%C3%BCller").await.len(), 1);
        assert_eq!(found("oslo").await, rema);
        // By amount, as either language writes it, without its sign.
        assert_eq!(found("1.234,50").await, rema);
        assert_eq!(found("1%C2%A0234,5").await, rema);
        assert_eq!(found("1%E2%80%AF234,50").await, rema);
        assert_eq!(found("-1234,50").await, rema);
        assert_eq!(found("1234.50").await, rema);
        assert_eq!(found("3000").await.len(), 1);
        assert_eq!(found("nothing+like+it").await, vec![]);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_transfer_shows_the_other_account_and_leads_to_the_same_transfer_there() {
        let history = History {
            accounts: accounts(),
            categories: categories(),
            transactions: vec![
                transaction("2023-01-02", vec![leg(N26, 1_000_00)]),
                // 500 EUR at the bank's rate, 5,750 NOK on the other side.
                Transaction {
                    payee: None,
                    legs: vec![
                        Leg {
                            statement_text: Some("Overføring til DNB".into()),
                            ..leg(N26, -500_00)
                        },
                        Leg {
                            statement_text: Some("Overføring fra N26".into()),
                            ..leg(DNB_CURRENT, 5_750_00)
                        },
                    ],
                    ..transaction("2023-01-10", vec![])
                },
                transaction("2023-01-20", vec![leg(DNB_CURRENT, -100_00)]),
            ],
            ..History::default()
        };
        let (app, session, ledger, _data) = app(&history).await;
        let n26 = account_id(&app, &session, "N26 Konto").await;
        let dnb = account_id(&app, &session, "DNB brukskonto").await;

        let page: TransactionPage =
            get_json(&app, &format!("/api/accounts/{n26}/transactions"), &session).await;

        let row = &page.rows[0];
        assert_eq!(row.category, Categorized::None);
        let other = row.transfer.clone().unwrap();
        assert_eq!(
            (
                other.account_id,
                other.account_name.as_str(),
                other.amount,
                other.currency.as_str()
            ),
            (dnb, "DNB brukskonto", 5_750_00, "NOK")
        );
        let there: TransactionPage = get_json(
            &app,
            &format!("/api/accounts/{dnb}/transactions?at={}", other.row_id),
            &session,
        )
        .await;
        assert_eq!(there.rows[0].id, other.row_id);
        assert_eq!(there.rows[0].amount, 5_750_00);
        assert_eq!(there.rows[0].transfer.as_ref().unwrap().row_id, row.id);
        assert_eq!(
            there.rows[0].statement_text.as_deref(),
            Some("Overføring fra N26")
        );
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_accounts_page_shows_its_number_and_iban_from_kmymoney() {
        let mut history = daily_purchases(1);
        history.accounts[0].number = Some("1234.56.78903".into());
        history.accounts[0].iban = Some("NO1212345678903".into());
        let (app, session, ledger, _data) = app(&history).await;
        let with_number = account_id(&app, &session, &history.accounts[0].name).await;
        let without = account_id(&app, &session, &history.accounts[1].name).await;

        let page: TransactionPage = get_json(
            &app,
            &format!("/api/accounts/{with_number}/transactions"),
            &session,
        )
        .await;
        assert_eq!(page.account.number.as_deref(), Some("1234.56.78903"));
        assert_eq!(page.account.iban.as_deref(), Some("NO1212345678903"));
        let page: TransactionPage = get_json(
            &app,
            &format!("/api/accounts/{without}/transactions"),
            &session,
        )
        .await;
        assert_eq!(page.account.number, None);
        assert_eq!(page.account.iban, None);
        ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_depot_or_an_unknown_account_has_no_transactions_here() {
        let (app, session, ledger, _data) = app(&daily_purchases(1)).await;
        let depot: i64 = sqlx::query_scalar("SELECT id FROM account WHERE depot")
            .fetch_one(ledger.pool())
            .await
            .unwrap();

        for id in [depot, 9999] {
            let path = format!("/api/accounts/{id}/transactions");
            let response = send(&app, "GET", &path, "", Some(&session)).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
        let response = send(&app, "GET", "/api/overview", "", None).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        ledger.close().await.unwrap();
    }
}
