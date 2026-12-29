//! The conversion command's work (US-13 to US-15), run on the notebook:
//! turns a KMyMoney file and the category mapping into the converted
//! history, computes the figures to check it against from the KMyMoney file
//! on its own, and sends both to the app with the API key. The KMyMoney file
//! never leaves the notebook.

use std::collections::{HashMap, HashSet};

use anyhow::{anyhow, bail};

use crate::conversion::PATH;
use crate::history::{
    Account, Difference, FigureKind, FiguresBuilder, History, LAST_DAY, Leg, Price, Refusal,
    Security, Split, Trade, TradeKind, Transaction, Upload,
};
use crate::kmymoney::{self, AccountKind, Ratio};
use crate::mapping::{self, Mapping};

/// Cents (øre) per unit of every currency in the file.
const MINOR_UNITS: i128 = 100;

/// Millionths per unit of a security.
const UNIT_PARTS: i128 = 1_000_000;

/// Converts `file` with `mapping` into the history and the figures to check
/// it against. Refuses while a category used up to the cutover has no
/// mapping, or the mapping names a category the file does not have.
pub fn convert(file: &kmymoney::File, mapping: &Mapping) -> anyhow::Result<Upload> {
    check_mapping(file, mapping)?;
    let accounts = Accounts::of(file)?;
    Ok(Upload {
        history: history(file, mapping, &accounts)?,
        figures: figures(file, mapping, &accounts)?,
    })
}

fn check_mapping(file: &kmymoney::File, mapping: &Mapping) -> anyhow::Result<()> {
    let unmapped: Vec<String> = mapping::used_categories(file)?
        .into_iter()
        .filter(|path| mapping.category_of(path).is_none())
        .collect();
    if !unmapped.is_empty() {
        bail!(
            "these KMyMoney categories are used but not mapped; add them to the mapping:\n  {}",
            unmapped.join("\n  ")
        );
    }
    let known: HashSet<String> = file
        .accounts
        .iter()
        .filter(|a| matches!(a.kind, AccountKind::Income | AccountKind::Expense))
        .map(|a| mapping::kmymoney_path(file, &a.id))
        .collect::<anyhow::Result<_>>()?;
    let mut unknown: Vec<&str> = mapping
        .kmymoney_categories()
        .filter(|path| !known.contains(*path))
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        bail!(
            "the mapping names KMyMoney categories the file does not have:\n  {}",
            unknown.join("\n  ")
        );
    }
    Ok(())
}

/// The file's accounts as the conversion sees them.
struct Accounts<'a> {
    by_id: HashMap<&'a str, &'a kmymoney::Account>,
    /// The position in the history of each account taken over.
    position: HashMap<&'a str, usize>,
    taken_over: Vec<&'a kmymoney::Account>,
    securities: HashMap<&'a str, usize>,
}

impl<'a> Accounts<'a> {
    /// Accounts with money and depots are taken over; a folder (accounts
    /// under it, no transactions of its own) is not.
    fn of(file: &'a kmymoney::File) -> anyhow::Result<Accounts<'a>> {
        let with_children: HashSet<&str> = file
            .accounts
            .iter()
            .filter_map(|a| a.parent.as_deref())
            .collect();
        let with_splits: HashSet<&str> = file
            .transactions
            .iter()
            .flat_map(|t| &t.splits)
            .map(|s| s.account.as_str())
            .collect();
        let taken_over: Vec<&kmymoney::Account> = file
            .accounts
            .iter()
            .filter(|a| match a.kind {
                AccountKind::Money => {
                    !with_children.contains(a.id.as_str()) || with_splits.contains(a.id.as_str())
                }
                AccountKind::Investment => true,
                _ => false,
            })
            .collect();
        let mut names = HashSet::new();
        for account in &taken_over {
            if !names.insert(account.name.as_str()) {
                bail!(
                    "two accounts are called {:?}; rename one in KMyMoney",
                    account.name
                );
            }
        }
        let mut names = HashSet::new();
        for security in &file.securities {
            if !names.insert(security.name.as_str()) {
                bail!(
                    "two securities are called {:?}; rename one in KMyMoney",
                    security.name
                );
            }
        }
        Ok(Accounts {
            by_id: file.accounts.iter().map(|a| (a.id.as_str(), a)).collect(),
            position: taken_over
                .iter()
                .enumerate()
                .map(|(position, a)| (a.id.as_str(), position))
                .collect(),
            taken_over,
            securities: file
                .securities
                .iter()
                .enumerate()
                .map(|(position, s)| (s.id.as_str(), position))
                .collect(),
        })
    }

    fn get(&self, id: &str) -> anyhow::Result<&'a kmymoney::Account> {
        self.by_id
            .get(id)
            .copied()
            .ok_or_else(|| anyhow!("the account {id} is not in the file"))
    }

    /// The depot a security's account is in, and the security.
    fn holding(&self, stock: &kmymoney::Account) -> anyhow::Result<(usize, usize)> {
        let depot = stock
            .parent
            .as_deref()
            .and_then(|parent| self.position.get(parent))
            .filter(|position| self.taken_over[**position].kind == AccountKind::Investment)
            .ok_or_else(|| anyhow!("the security account {:?} is in no depot", stock.name))?;
        let security = self
            .securities
            .get(stock.currency.as_str())
            .ok_or_else(|| anyhow!("the security account {:?} has no security", stock.name))?;
        Ok((*depot, *security))
    }
}

/// The transactions up to the cutover, by date.
fn converted(file: &kmymoney::File) -> Vec<&kmymoney::Transaction> {
    let mut transactions: Vec<_> = file
        .transactions
        .iter()
        .filter(|t| t.date.as_str() <= LAST_DAY)
        .collect();
    transactions.sort_by(|a, b| a.date.cmp(&b.date));
    transactions
}

fn history(
    file: &kmymoney::File,
    mapping: &Mapping,
    accounts: &Accounts,
) -> anyhow::Result<History> {
    let mut history = History {
        accounts: accounts
            .taken_over
            .iter()
            .map(|a| Account {
                name: a.name.clone(),
                currency: a.currency.clone(),
                bank: a.institution.clone(),
                closed: a.closed,
                depot: a.kind == AccountKind::Investment,
                loan: a.loan,
                number: a.number.clone(),
                iban: a.iban.clone(),
            })
            .collect(),
        categories: mapping.categories().to_vec(),
        securities: file
            .securities
            .iter()
            .map(|s| Security {
                name: s.name.clone(),
                symbol: s.symbol.clone(),
                currency: s.currency.clone(),
            })
            .collect(),
        prices: file
            .prices
            .iter()
            .filter(|p| p.date.as_str() <= LAST_DAY)
            .filter_map(|p| Some((*accounts.securities.get(p.from.as_str())?, p)))
            .map(|(security, p)| {
                let too_fine = || anyhow!("the price of {} on {} is too fine", p.from, p.date);
                Ok(Price {
                    security,
                    date: p.date.clone(),
                    currency: p.to.clone(),
                    numerator: p.price.numerator.try_into().map_err(|_| too_fine())?,
                    denominator: p.price.denominator.try_into().map_err(|_| too_fine())?,
                })
            })
            .collect::<anyhow::Result<_>>()?,
        transactions: Vec::new(),
    };
    for transaction in converted(file) {
        if let Some(converted) = convert_transaction(transaction, mapping, accounts, file)? {
            history.transactions.push(converted);
        }
    }
    Ok(history)
}

fn convert_transaction(
    transaction: &kmymoney::Transaction,
    mapping: &Mapping,
    accounts: &Accounts,
    file: &kmymoney::File,
) -> anyhow::Result<Option<Transaction>> {
    let id = &transaction.id;
    let mut converted = Transaction {
        date: transaction.date.clone(),
        payee: transaction.splits.iter().find_map(|s| s.payee.clone()),
        legs: Vec::new(),
        splits: Vec::new(),
        trades: Vec::new(),
        opening: false,
    };
    for split in &transaction.splits {
        let account = accounts.get(&split.account)?;
        match account.kind {
            AccountKind::Money => {
                let position = accounts.position.get(account.id.as_str()).ok_or_else(|| {
                    anyhow!("the transaction {id} is on {:?}, a folder", account.name)
                })?;
                let text = [&split.memo, &transaction.memo]
                    .into_iter()
                    .find(|memo| !memo.is_empty());
                converted.legs.push(Leg {
                    account: *position,
                    amount: money(split.shares, id)?,
                    statement_text: text.cloned(),
                });
            }
            AccountKind::Income | AccountKind::Expense => {
                converted.splits.push(Split {
                    category: category(file, mapping, account)?,
                    amount: -money(split.value, id)?,
                    currency: transaction.commodity.clone(),
                });
            }
            AccountKind::Stock => {
                let (depot, security) = accounts.holding(account)?;
                let units = units(split, id)?;
                let kind = match (split.action.as_str(), units < 0) {
                    ("Buy" | "Reinvest", false) => TradeKind::Buy,
                    ("Buy" | "Reinvest", true) => TradeKind::Sell,
                    ("Add", false) => TradeKind::Add,
                    ("Add", true) => TradeKind::Remove,
                    ("Dividend", _) => TradeKind::Dividend,
                    (action, _) => bail!(
                        "the transaction {id} trades {:?} as {action:?}, which the conversion does not know",
                        account.name
                    ),
                };
                let amount = if kind == TradeKind::Dividend {
                    dividend(transaction, accounts)?
                } else {
                    money(split.value, id)?
                };
                converted.trades.push(Trade {
                    depot,
                    security,
                    kind,
                    units,
                    amount,
                    currency: transaction.commodity.clone(),
                });
            }
            // The other side of an opening balance: the leg keeps the money,
            // as an opening balance.
            AccountKind::Equity => converted.opening = true,
            AccountKind::Investment => {
                bail!(
                    "the transaction {id} moves money on the depot {:?}",
                    account.name
                )
            }
            AccountKind::Top => bail!("the transaction {id} is on a top account"),
        }
    }
    let empty =
        converted.legs.is_empty() && converted.splits.is_empty() && converted.trades.is_empty();
    Ok((!empty).then_some(converted))
}

/// What a dividend paid: KMyMoney books it on its income category.
fn dividend(transaction: &kmymoney::Transaction, accounts: &Accounts) -> anyhow::Result<i64> {
    let mut paid = 0;
    for split in &transaction.splits {
        if accounts.get(&split.account)?.kind == AccountKind::Income {
            paid -= money(split.value, &transaction.id)?;
        }
    }
    Ok(paid)
}

/// The position of the category a KMyMoney category becomes.
fn category(
    file: &kmymoney::File,
    mapping: &Mapping,
    account: &kmymoney::Account,
) -> anyhow::Result<usize> {
    let path = mapping::kmymoney_path(file, &account.id)?;
    mapping
        .category_of(&path)
        .ok_or_else(|| anyhow!("the category {path:?} is not mapped"))
}

/// A security's split's units, in millionths.
fn units(split: &kmymoney::Split, transaction: &str) -> anyhow::Result<i64> {
    split
        .shares
        .scaled(UNIT_PARTS)
        .ok_or_else(|| anyhow!("the transaction {transaction} moves units finer than millionths"))
}

pub(crate) fn money(amount: Ratio, transaction: &str) -> anyhow::Result<i64> {
    amount.scaled(MINOR_UNITS).ok_or_else(|| {
        anyhow!("the transaction {transaction} has an amount that is not whole cents")
    })
}

/// The figures, from the KMyMoney file's splits directly: every account's
/// balance, every security's units, every category's total.
fn figures(
    file: &kmymoney::File,
    mapping: &Mapping,
    accounts: &Accounts,
) -> anyhow::Result<crate::history::Figures> {
    let mut figures = FiguresBuilder::default();
    let securities: HashMap<&str, &str> = file
        .securities
        .iter()
        .map(|s| (s.id.as_str(), s.name.as_str()))
        .collect();
    for transaction in converted(file) {
        let (id, date) = (&transaction.id, &transaction.date);
        for split in &transaction.splits {
            let account = accounts.get(&split.account)?;
            match account.kind {
                AccountKind::Money => {
                    figures.balance(&account.name, date, money(split.shares, id)?);
                }
                AccountKind::Stock => {
                    let security = securities
                        .get(account.currency.as_str())
                        .ok_or_else(|| anyhow!("{:?} has no security", account.name))?;
                    figures.units(security, date, units(split, id)?);
                }
                AccountKind::Income | AccountKind::Expense => {
                    figures.category(
                        &mapping.name(category(file, mapping, account)?),
                        &transaction.commodity,
                        date,
                        -money(split.value, id)?,
                    );
                }
                _ => {}
            }
        }
    }
    Ok(figures.build())
}

/// Why sending the history to the app failed.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    /// The history differs from the figures: nothing was replaced.
    #[error("{}", report(.0))]
    Refused(Vec<Difference>),
    #[error("the app does not take the API key; make one in its settings")]
    ApiKey,
    #[error("the app refused the history, nothing was replaced: {0}")]
    Rejected(String),
    #[error("sending the history to the app failed: {0}")]
    Failed(String),
}

/// Sends the converted history to the app at `url` (such as
/// `https://my-money.fly.dev`) with the API key. `Ok` once the app replaced
/// its content with it.
pub fn send(url: &str, api_key: &str, upload: &Upload) -> Result<(), SendError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .post(format!("{}{PATH}", url.trim_end_matches('/')))
        .header("Authorization", format!("Bearer {api_key}"))
        .send_json(upload)
        .map_err(|error| SendError::Failed(error.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .unwrap_or_default();
    match status {
        200..=299 => Ok(()),
        401 => Err(SendError::ApiKey),
        409 => match serde_json::from_str::<Refusal>(&body) {
            Ok(refusal) => Err(SendError::Refused(refusal.differences)),
            Err(_) => Err(SendError::Rejected(body)),
        },
        400..=499 => Err(SendError::Rejected(body)),
        _ => Err(SendError::Failed(format!(
            "the app answered {status}: {body}"
        ))),
    }
}

/// The differences, one line each, naming the account, security or category
/// and the month or year.
pub fn report(differences: &[Difference]) -> String {
    let mut text =
        String::from("the converted history differs from the KMyMoney file; nothing was replaced:");
    for difference in differences {
        let (what, when, format): (&str, &str, fn(i64) -> String) = match difference.kind {
            FigureKind::Balance => ("balance of the account", "at the end of", money_text),
            FigureKind::Units => ("units of the security", "at the end of", units_text),
            FigureKind::CategoryTotal => ("total of the category", "in", money_text),
        };
        text.push_str(&format!(
            "\n  {what} {} {when} {}: KMyMoney {}, app {}",
            difference.of,
            difference.period,
            format(difference.expected),
            format(difference.actual)
        ));
    }
    text
}

pub(crate) fn money_text(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", cents.abs() / 100, cents.abs() % 100)
}

pub(crate) fn units_text(millionths: i64) -> String {
    let sign = if millionths < 0 { "-" } else { "" };
    let fraction = format!("{:06}", millionths.abs() % 1_000_000);
    let fraction = fraction.trim_end_matches('0');
    let whole = millionths.abs() / 1_000_000;
    if fraction.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{fraction}")
    }
}

#[cfg(test)]
// Amounts in cents read best as 2628_35.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::auth::Auth;
    use crate::config::Password;
    use crate::conversion::ledger_figures;
    use crate::history::*;
    use crate::kmymoney;
    use crate::ledger::Ledger;
    use crate::mapping::{self, Mapping};

    const KMYMONEY: &[u8] = include_bytes!("../testdata/history.kmy");

    fn file() -> kmymoney::File {
        kmymoney::File::parse(KMYMONEY).unwrap()
    }

    /// The drafted mapping, as the owner might keep it.
    fn mapping() -> Mapping {
        Mapping::parse(&mapping::draft(&file()).unwrap()).unwrap()
    }

    /// The app, listening on a port of its own, with its API key.
    struct App {
        url: String,
        key: String,
        ledger: Ledger,
        _data: tempfile::TempDir,
    }

    async fn app() -> App {
        let data = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(data.path()).await.unwrap();
        let auth = Auth::new(ledger.clone(), Password::new("secret".into()).unwrap());
        let key = auth.make_api_key().await.unwrap().as_str().to_string();
        let router = crate::http::router(
            ledger.clone(),
            auth,
            crate::versions::Versions::unversioned(),
            data.path().join("spa"),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        App {
            url,
            key,
            ledger,
            _data: data,
        }
    }

    async fn send_to(app: &App, upload: Upload) -> Result<(), SendError> {
        let (url, key) = (app.url.clone(), app.key.clone());
        tokio::task::spawn_blocking(move || send(&url, &key, &upload))
            .await
            .unwrap()
    }

    fn value(figures: &[Figure], of: &str, period: &str) -> i64 {
        figures
            .iter()
            .find(|f| f.of == of && f.period == period)
            .map_or(0, |f| f.value)
    }

    #[tokio::test]
    async fn the_kmymoney_file_converted_is_taken_over_by_the_app() {
        let app = app().await;

        send_to(&app, convert(&file(), &mapping()).unwrap())
            .await
            .unwrap();

        // Worked out by hand from the file.
        let stored = ledger_figures(&app.ledger).await.unwrap();
        assert_eq!(value(&stored.balances, "N26 Konto", "2024-12"), 2628_35);
        assert_eq!(
            value(&stored.balances, "DNB brukskonto", "2024-12"),
            4915_00
        );
        assert_eq!(
            value(&stored.balances, "Altes Sparbuch", "2005-01"),
            1000_00
        );
        assert_eq!(value(&stored.balances, "Altes Sparbuch", "2005-02"), 0);
        assert_eq!(value(&stored.units, "Weltfonds A", "2023-07"), 12_500_000);
        assert_eq!(value(&stored.units, "Weltfonds A", "2024-12"), 10_125_000);
        let totals = &stored.category_totals;
        assert_eq!(value(totals, "Lebensmittel (EUR)", "2005"), -50_00);
        assert_eq!(value(totals, "Lebensmittel (NOK)", "2023"), -600_00);
        assert_eq!(
            value(totals, "Wohnen:Nebenkosten:Strom (NOK)", "2023"),
            -200_00
        );
        assert_eq!(value(totals, "Sonstiges:Bankgebühren (EUR)", "2023"), -1_00);
        assert_eq!(
            value(totals, "Sonstiges:Bankgebühren (NOK)", "2024"),
            -35_00
        );
        assert_eq!(value(totals, "Gehalt (EUR)", "2023"), 3000_00);
        assert_eq!(
            value(totals, "Kapitalerträge:Weltfonds (EUR)", "2023"),
            12_34
        );
        assert_eq!(value(totals, "Garten (EUR)", "2024"), -42_99);
        app.ledger.close().await.unwrap();
    }

    #[test]
    fn the_figures_are_computed_from_the_kmymoney_file() {
        let figures = convert(&file(), &mapping()).unwrap().figures;

        assert_eq!(value(&figures.balances, "N26 Konto", "2024-12"), 2628_35);
        assert_eq!(value(&figures.units, "Weltfonds A", "2024-12"), 10_125_000);
        assert_eq!(
            value(&figures.category_totals, "Lebensmittel (NOK)", "2023"),
            -600_00
        );
    }

    #[test]
    fn accounts_keep_their_currency_bank_whether_they_are_closed_and_loans() {
        let history = convert(&file(), &mapping()).unwrap().history;

        let accounts: Vec<_> = history
            .accounts
            .iter()
            .map(|a| {
                (
                    a.name.as_str(),
                    a.currency.as_str(),
                    a.bank.as_deref(),
                    a.closed,
                    a.depot,
                    a.loan,
                )
            })
            .collect();
        // The folder "Aktiva" and KMyMoney's opening balances are no accounts.
        assert_eq!(
            accounts,
            vec![
                ("DNB brukskonto", "NOK", Some("DNB"), false, false, false),
                ("N26 Konto", "EUR", Some("N26"), false, false, false),
                ("Altes Sparbuch", "EUR", None, true, false, false),
                ("Depot", "EUR", Some("N26"), false, true, false),
                ("Huslån", "NOK", Some("DNB"), false, false, true),
            ]
        );
    }

    #[test]
    fn accounts_keep_their_number_and_their_iban() {
        let history = convert(&file(), &mapping()).unwrap().history;

        let numbers: Vec<_> = history
            .accounts
            .iter()
            .map(|a| (a.name.as_str(), a.number.as_deref(), a.iban.as_deref()))
            .collect();
        assert_eq!(
            numbers,
            vec![
                (
                    "DNB brukskonto",
                    Some("1234.56.78903"),
                    Some("NO1212345678903")
                ),
                ("N26 Konto", None, Some("DE00000000000000000000")),
                ("Altes Sparbuch", None, None),
                ("Depot", None, None),
                ("Huslån", None, None),
            ]
        );
    }

    #[test]
    fn a_transaction_between_two_accounts_becomes_a_transfer_also_between_currencies() {
        let history = convert(&file(), &mapping()).unwrap().history;

        let transfer = history
            .transactions
            .iter()
            .find(|t| t.date == "2023-05-15")
            .unwrap();
        let legs: Vec<_> = transfer
            .legs
            .iter()
            .map(|l| {
                (
                    history.accounts[l.account].name.as_str(),
                    l.amount,
                    l.statement_text.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            legs,
            vec![
                ("N26 Konto", -500_00, Some("Nach DNB")),
                ("DNB brukskonto", 5750_00, Some("Overføring fra N26")),
            ]
        );
        assert!(transfer.splits.is_empty());
    }

    #[test]
    fn an_opening_balance_booked_against_equity_is_marked_as_one() {
        let history = convert(&file(), &mapping()).unwrap().history;

        let opening: Vec<(&str, i64)> = history
            .transactions
            .iter()
            .filter(|t| t.opening)
            .map(|t| {
                (
                    history.accounts[t.legs[0].account].name.as_str(),
                    t.legs[0].amount,
                )
            })
            .collect();
        assert_eq!(
            opening,
            [("Altes Sparbuch", 1_000_00), ("Huslån", -2_000_000_00)]
        );
    }

    #[test]
    fn a_transaction_keeps_its_payee_statement_text_and_splits_in_the_mapped_categories() {
        let history = convert(&file(), &mapping()).unwrap().history;

        let groceries = history
            .transactions
            .iter()
            .find(|t| t.date == "2023-06-01")
            .unwrap();
        assert_eq!(groceries.payee.as_deref(), Some("Rema 1000"));
        assert_eq!(
            groceries.legs[0].statement_text.as_deref(),
            Some("REMA 1000 OSLO")
        );
        let splits: Vec<_> = groceries
            .splits
            .iter()
            .map(|s| {
                let category = &history.categories[s.category];
                (category.name_no.as_str(), s.amount, s.currency.as_str())
            })
            .collect();
        // Electricity from the German tree, paid in NOK, counts in NOK.
        assert_eq!(
            splits,
            vec![("Matvarer", -600_00, "NOK"), ("Strøm", -200_00, "NOK")]
        );
        // Without a statement text of its own, a leg has the transaction's memo.
        let closing = history
            .transactions
            .iter()
            .find(|t| t.date == "2005-02-01")
            .unwrap();
        assert_eq!(closing.legs[0].statement_text.as_deref(), Some("Auflösung"));
    }

    #[test]
    fn securities_come_with_their_trades_dividends_and_prices_up_to_the_cutover() {
        let history = convert(&file(), &mapping()).unwrap().history;

        assert_eq!(
            history.securities,
            vec![Security {
                name: "Weltfonds A".into(),
                symbol: Some("WELT".into()),
                currency: "EUR".into(),
            }]
        );
        let trades: Vec<_> = history
            .transactions
            .iter()
            .flat_map(|t| t.trades.iter().map(|trade| (t.date.as_str(), trade)))
            .map(|(date, t)| (date, t.kind, t.units, t.amount))
            .collect();
        assert_eq!(
            trades,
            vec![
                ("2023-07-03", TradeKind::Buy, 12_500_000, 1000_00),
                ("2023-12-29", TradeKind::Dividend, 0, 12_34),
                ("2024-02-10", TradeKind::Sell, -2_500_000, -210_00),
                ("2024-03-01", TradeKind::Add, 125_000, 0),
            ]
        );
        let prices: Vec<_> = history
            .prices
            .iter()
            .map(|p| (p.date.as_str(), p.numerator, p.denominator))
            .collect();
        assert_eq!(prices, vec![("2023-07-03", 80, 1), ("2024-12-31", 841, 10)]);
    }

    #[test]
    fn transactions_after_the_cutover_are_not_taken_over() {
        let history = convert(&file(), &mapping()).unwrap().history;

        assert!(
            history
                .transactions
                .iter()
                .all(|t| t.date.as_str() <= "2024-12-31")
        );
        assert_eq!(history.transactions.len(), 13);
    }

    #[test]
    fn the_command_refuses_to_convert_while_a_used_category_has_no_mapping() {
        let draft = mapping::draft(&file()).unwrap();
        let without_garden = draft.replace("kmymoney = [\"Aufwendungen:Garten\"]\n", "");
        let without_salary = without_garden.replace("kmymoney = [\"Einkommen:Gehalt\"]\n", "");

        let error = convert(&file(), &Mapping::parse(&without_salary).unwrap())
            .unwrap_err()
            .to_string();

        assert!(error.contains("Aufwendungen:Garten"), "{error}");
        assert!(error.contains("Einkommen:Gehalt"), "{error}");
        assert!(!error.contains("Lebensmittel"), "{error}");
    }

    #[test]
    fn the_command_refuses_a_mapping_of_a_category_the_file_does_not_have() {
        let draft = mapping::draft(&file()).unwrap();
        let typo = draft.replace(
            "\"Einkommen:Gehalt\"",
            "\"Einkommen:Gehalt\", \"Einkommen:Gehlat\"",
        );

        let error = convert(&file(), &Mapping::parse(&typo).unwrap())
            .unwrap_err()
            .to_string();

        assert!(error.contains("Einkommen:Gehlat"), "{error}");
    }

    #[tokio::test]
    async fn on_a_difference_the_command_names_it_and_fails() {
        let app = app().await;
        let mut upload = convert(&file(), &mapping()).unwrap();
        let n26 = upload
            .figures
            .balances
            .iter_mut()
            .find(|f| f.of == "N26 Konto" && f.period == "2024-12")
            .unwrap();
        n26.value += 1;

        let error = send_to(&app, upload).await.unwrap_err();

        let SendError::Refused(differences) = &error else {
            panic!("{error}");
        };
        assert_eq!(differences.len(), 1);
        let message = error.to_string();
        assert!(message.contains("N26 Konto"), "{message}");
        assert!(message.contains("2024-12"), "{message}");
        assert!(message.contains("2628.36"), "{message}");
        assert!(message.contains("2628.35"), "{message}");
        assert_eq!(
            ledger_figures(&app.ledger).await.unwrap(),
            Figures::default()
        );
        app.ledger.close().await.unwrap();
    }

    #[tokio::test]
    async fn the_command_fails_without_the_right_api_key() {
        let app = app().await;
        let upload = convert(&file(), &mapping()).unwrap();
        let url = app.url.clone();

        let error = tokio::task::spawn_blocking(move || send(&url, "wrong", &upload))
            .await
            .unwrap()
            .unwrap_err();

        assert!(error.to_string().contains("API key"), "{error}");
        app.ledger.close().await.unwrap();
    }

    #[test]
    fn a_gzipped_kmymoney_file_reads_the_same() {
        let mut gzipped = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        gzipped.write_all(KMYMONEY).unwrap();
        let file = kmymoney::File::parse(&gzipped.finish().unwrap()).unwrap();

        assert_eq!(
            convert(&file, &mapping()).unwrap(),
            convert(&self::file(), &mapping()).unwrap()
        );
    }
}
