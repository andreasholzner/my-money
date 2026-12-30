//! The ledger as a beancount file (US-9), part of the backup: readable
//! without the app, opened with fava from the backup folder, so it holds
//! what fava shows and nothing that only the app knows, such as review
//! state or which decisions were automatic.
//!
//! Every account, category and transaction is in it, in German names. A
//! transaction not categorized is booked to [`UNCATEGORIZED`]. A transfer
//! whose two legs are booked on different days is two entries, one on each
//! day, through [`IN_TRANSIT`] and tied by a link; so is one whose other
//! leg is not imported yet, waiting there. A transfer between currencies
//! carries both amounts as the statements print them, the one as the
//! other's total price: no amount is converted. Each depot holds its
//! securities (US-69), each a commodity by its ISIN with its name, in lots
//! booked first in, first out exactly as the app's holdings are (US-57):
//! the charges the holdings count in a trade's money are not spending
//! here, and a sale's gain is income in [`GAINS`]. A trade whose money a
//! statement books on another day than the trade's is two entries too: its
//! units and gain on the trade's day, as the holdings have them, its money
//! on its own, through [`IN_TRANSIT`]. Every price the app
//! keeps is a price of the file. The closing balance of every reconciled
//! statement is a balance assertion, and each statement and bank document
//! is attached to its account by its path under [`ARCHIVE_FOLDER`], beside
//! the file.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use my_money_types::{Kind, StatementImport};
use time::{Date, macros::format_description};

use crate::history::LAST_DAY;
use crate::holdings;
use crate::ledger::Ledger;

/// Where the file looks for the documents, relative to itself: the backup
/// folder holds the statement archive in this folder, beside the file, as
/// the data directory does.
pub const ARCHIVE_FOLDER: &str = crate::ledger::ARCHIVE_SUBDIR;

/// The root accounts, in German.
const ASSETS: &str = "Aktiva";
const LIABILITIES: &str = "Passiva";
const INCOME: &str = "Einnahmen";
const EXPENSES: &str = "Ausgaben";

/// Where a transaction not categorized yet is booked, so the file always
/// balances.
const UNCATEGORIZED: &str = "Ausgaben:Unkategorisiert";
/// Money between two of the owner's accounts: left one, not yet in the
/// other, by the days the statements book it.
const IN_TRANSIT: &str = "Aktiva:Unterwegs";
/// The other side of an account's opening balance, and of what a
/// transaction moves in nothing but a depot.
const OPENING: &str = "Eigenkapital:Anfangssalden";
/// The other side of a difference between statements the owner accepted
/// (US-34), and of the bookings of a statement missing (US-82).
const ACCEPTED: &str = "Eigenkapital:Abweichungen";
/// The gains realized by selling securities, less the losses (US-69).
const GAINS: &str = "Einnahmen:Realisierte-Gewinne";

/// The ledger as a beancount file, of one state of it.
pub async fn export(ledger: &Ledger) -> anyhow::Result<String> {
    ledger
        .read_still(async |ledger| render(&read(ledger).await?))
        .await
}

/// An account of the owner's, as far as the file goes.
#[derive(sqlx::FromRow)]
struct Account {
    id: i64,
    name: String,
    currency: String,
    bank: Option<String>,
    closed: bool,
    loan: bool,
    depot: bool,
}

/// A transaction, with its payee's name.
#[derive(sqlx::FromRow)]
struct Txn {
    id: i64,
    date: String,
    payee: Option<String>,
}

/// A leg, with what decides where its transaction's rest goes.
#[derive(sqlx::FromRow)]
struct LegRow {
    txn_id: i64,
    account_id: i64,
    amount: i64,
    /// The day its statement books it, else its transaction's.
    date: String,
    statement_text: Option<String>,
    /// Its other leg not imported yet (US-48).
    open_transfer: bool,
    /// An account's opening balance.
    opening: bool,
    /// The bookings of a statement missing (US-82).
    gap: bool,
}

/// A part of a transaction in a category, decided: not only proposed.
#[derive(sqlx::FromRow)]
struct SplitRow {
    txn_id: i64,
    category_id: i64,
    amount: i64,
    currency: String,
}

/// A security bought, sold, added or removed in a depot, with the money
/// paid for it or received.
#[derive(sqlx::FromRow)]
struct TradeRow {
    id: i64,
    txn_id: i64,
    depot_id: i64,
    amount: i64,
    currency: String,
}

/// An imported statement, as far as the file goes.
struct Statement {
    account_id: i64,
    start: Option<String>,
    end: String,
    import: StatementImport,
}

/// A statement or bank document filed: on what day, under which account
/// (or, under none, its bank), at which path in the archive.
struct Attached {
    date: String,
    account_id: Option<i64>,
    bank: String,
    path: String,
}

/// A security, as far as the file goes.
#[derive(sqlx::FromRow)]
struct SecurityRow {
    id: i64,
    name: String,
    isin: Option<String>,
    symbol: Option<String>,
}

/// What the file is made of.
struct Data {
    accounts: Vec<Account>,
    categories: my_money_types::Categories,
    txns: Vec<Txn>,
    legs: Vec<LegRow>,
    splits: Vec<SplitRow>,
    trades: Vec<TradeRow>,
    securities: Vec<SecurityRow>,
    /// Every price the app keeps, by security.
    prices: Vec<(i64, crate::price::Prices)>,
    /// The exchange rates the app keeps (US-45): NOK for one unit of a
    /// currency on a day, as a fraction, by currency and day.
    rates: HashMap<(String, String), (i128, i128)>,
    /// Each security of each depot, day by day as the holdings count it
    /// (US-57).
    holdings: Vec<(holdings::Held, Vec<holdings::Day>)>,
    statements: Vec<Statement>,
    documents: Vec<Attached>,
    /// The day the ledger was made: when an account nothing is booked on
    /// is opened, if nothing else is in the file.
    created: String,
}

/// What the file is made of, as the ledger holds it.
async fn read(ledger: &Ledger) -> anyhow::Result<Data> {
    let pool = ledger.pool();
    let accounts = sqlx::query_as(&format!(
        "SELECT id, name, currency, bank, {} AS closed, loan, depot FROM account ORDER BY id",
        crate::accounts::CLOSED
    ))
    .fetch_all(pool)
    .await?;
    let categories = crate::category::load(pool).await?;
    let txns = sqlx::query_as(
        "SELECT txn.id, txn.date, payee.name AS payee \
         FROM txn LEFT JOIN payee ON payee.id = txn.payee_id ORDER BY txn.date, txn.id",
    )
    .fetch_all(pool)
    .await?;
    let legs = sqlx::query_as(&format!(
        "SELECT leg.txn_id, leg.account_id, leg.amount, coalesce(leg.date, txn.date) AS date, \
                leg.statement_text, {} AS open_transfer, leg.source = 'opening' AS opening, \
                leg.source = 'gap' AS gap \
         FROM leg JOIN txn ON txn.id = leg.txn_id ORDER BY leg.txn_id, leg.amount, leg.id",
        crate::transfer::open::OPEN_TRANSFER
    ))
    .fetch_all(pool)
    .await?;
    // A category the app only proposes is not decided yet.
    let splits = sqlx::query_as(&format!(
        "SELECT txn_id, category_id, amount, currency FROM split \
         WHERE NOT ifnull({}, 0) ORDER BY txn_id, id",
        crate::split::PROPOSED
    ))
    .fetch_all(pool)
    .await?;
    let trades = sqlx::query_as(
        "SELECT id, txn_id, depot_id, amount, currency FROM trade \
         WHERE kind <> 'dividend' ORDER BY txn_id, id",
    )
    .fetch_all(pool)
    .await?;
    let securities: Vec<SecurityRow> =
        sqlx::query_as("SELECT id, name, isin, symbol FROM security ORDER BY id")
            .fetch_all(pool)
            .await?;
    let ids: Vec<i64> = securities.iter().map(|security| security.id).collect();
    let prices = crate::price::of(ledger, &ids, crate::price::Need::Kept)
        .await?
        .into_iter()
        .collect();
    let holdings = holdings::timeline(ledger).await?;
    let kept: Vec<(String, String, String)> =
        sqlx::query_as("SELECT currency, day, nok_per_unit FROM exchange_rate")
            .fetch_all(pool)
            .await?;
    let rates = kept
        .into_iter()
        .filter_map(|(currency, day, rate)| Some(((currency, day), decimal_fraction(&rate)?)))
        .collect();

    let filed = crate::archive::filed(ledger).await?;
    let imported: Vec<(i64, i64)> =
        sqlx::query_as("SELECT document_id, account_id FROM statement_import")
            .fetch_all(pool)
            .await?;
    let mut statements = Vec::new();
    for (document, account_id) in imported {
        let Some(placed) = filed.iter().find(|placed| placed.document.id == document) else {
            continue;
        };
        let Some(import) = crate::import::import_of(ledger, document).await? else {
            continue;
        };
        let Some(end) = placed.document.period_end.clone() else {
            continue;
        };
        statements.push(Statement {
            account_id,
            start: placed.document.period_start.clone(),
            end,
            import,
        });
    }
    let documents = filed
        .iter()
        .filter_map(|placed| {
            let (filing, account_id) = placed.filed()?;
            let date = match &filing.kind {
                Kind::Statement(period) => period.end.clone(),
                Kind::BankDocument { date, .. } => date.clone(),
            };
            Some(Attached {
                date,
                account_id,
                bank: filing.bank.clone(),
                path: placed.document.path.clone(),
            })
        })
        .collect();
    Ok(Data {
        accounts,
        categories,
        txns,
        legs,
        splits,
        trades,
        securities,
        prices,
        rates,
        holdings,
        statements,
        documents,
        created: ledger.created_at().date().to_string(),
    })
}

impl Data {
    /// NOK for one unit of `currency` on `day`, as a fraction, if the app
    /// keeps the rate.
    fn rate(&self, currency: &str, day: &str) -> Option<(i128, i128)> {
        if currency == "NOK" {
            return Some((1, 1));
        }
        self.rates
            .get(&(currency.to_owned(), day.to_owned()))
            .copied()
    }
}

/// A positive decimal as Norges Bank writes a rate, `12.0205`, as a
/// fraction.
fn decimal_fraction(decimal: &str) -> Option<(i128, i128)> {
    let (whole, part) = decimal.split_once('.').unwrap_or((decimal, ""));
    let digits: i128 = format!("{whole}{part}").parse().ok()?;
    let denominator = 10i128.checked_pow(u32::try_from(part.len()).ok()?)?;
    (digits > 0).then_some((digits, denominator))
}

/// One line of a transaction: `amount` minor units of `currency` on
/// `account`, with its total `price` in another currency, if any; or units
/// of a security held at cost, `amount` of `currency` being their cost.
#[derive(Clone)]
struct Posting {
    account: String,
    amount: i64,
    currency: String,
    price: Option<(i64, String)>,
    held: Option<Held>,
    /// Of a trade's units, its gain or its money on the depot: booked on
    /// the day of the trade, as the holdings have it, though the money paid
    /// for it is booked on another.
    of_trade: bool,
}

/// Units of a security in a lot of a depot, added or taken out.
#[derive(Clone)]
struct Held {
    /// Millionths of a unit.
    units: i64,
    commodity: String,
    /// The lot, as beancount writes it between braces.
    lot: String,
}

impl Posting {
    /// `amount` of `currency` on `account`, without a price.
    fn new(account: &str, amount: i64, currency: &str) -> Posting {
        Posting {
            account: account.into(),
            amount,
            currency: currency.into(),
            price: None,
            held: None,
            of_trade: false,
        }
    }

    /// The units `held` on `account`, at a `cost` of `currency`.
    fn held(account: &str, held: Held, cost: i64, currency: &str) -> Posting {
        Posting {
            held: Some(held),
            ..Posting::new(account, cost, currency)
        }
    }

    /// What it weighs in the transaction: in its price's currency, if it has
    /// one.
    fn weight(&self) -> (i64, &str) {
        match &self.price {
            Some((total, currency)) => (self.amount.signum() * total, currency),
            None => (self.amount, &self.currency),
        }
    }
}

/// The kinds of directive, in the order they come on one day: an account
/// opened before anything on it, a balance asserted before the day's
/// transactions, as beancount checks it, an account closed last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Directive {
    Commodity,
    Open,
    Balance,
    Transaction,
    Price,
    Document,
    Close,
}

/// A directive of the file, sorted by its day and then by its kind.
struct Entry {
    date: String,
    directive: Directive,
    text: String,
}

/// The file's directives as they are added: each account's first and last
/// day of use are kept, to open and close it.
#[derive(Default)]
struct File {
    entries: Vec<Entry>,
    used: HashMap<String, (String, String)>,
}

impl File {
    /// Notes that `account` is used on `date`.
    fn uses(&mut self, account: &str, date: &str) {
        let used = self
            .used
            .entry(account.to_owned())
            .or_insert_with(|| (date.to_owned(), date.to_owned()));
        if date < used.0.as_str() {
            used.0 = date.to_owned();
        }
        if date > used.1.as_str() {
            used.1 = date.to_owned();
        }
    }

    /// Adds the `directive` of `date` written as `text`.
    fn add(&mut self, date: &str, directive: Directive, text: String) {
        self.entries.push(Entry {
            date: date.to_owned(),
            directive,
            text,
        });
    }

    /// A transaction on `date` with `postings`, of `payee` and saying
    /// `narration`; marked `!` if `flagged`, and tied to others by `link`.
    fn transaction(
        &mut self,
        date: &str,
        flagged: bool,
        payee: Option<&str>,
        narration: &str,
        link: Option<&str>,
        postings: &[Posting],
    ) {
        let mut text = format!("{date} {}", if flagged { "!" } else { "*" });
        if let Some(payee) = payee {
            text += &format!(" {}", quoted(payee));
        }
        text += &format!(" {}", quoted(narration));
        if let Some(link) = link {
            text += &format!(" ^{link}");
        }
        text.push('\n');
        for posting in postings {
            self.uses(&posting.account, date);
            text += &match &posting.held {
                Some(held) => format!(
                    "  {}  {} {} {}",
                    posting.account,
                    units(held.units),
                    held.commodity,
                    held.lot
                ),
                None => format!(
                    "  {}  {} {}",
                    posting.account,
                    decimal(posting.amount),
                    posting.currency
                ),
            };
            if let Some((total, currency)) = &posting.price {
                text += &format!(" @@ {} {currency}", decimal(*total));
            }
            text.push('\n');
        }
        self.add(date, Directive::Transaction, text);
    }
}

/// `text` as a beancount string, on one line.
fn quoted(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `minor` hundredths as a decimal, as every currency of the ledger has.
fn decimal(minor: i64) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    let minor = minor.unsigned_abs();
    format!("{sign}{}.{:02}", minor / 100, minor % 100)
}

/// `millionths` of a unit as a decimal, without the zeros at its end.
fn units(millionths: i64) -> String {
    let sign = if millionths < 0 { "-" } else { "" };
    let millionths = millionths.unsigned_abs();
    let whole = millionths / 1_000_000;
    let part = format!("{:06}", millionths % 1_000_000);
    let part = part.trim_end_matches('0');
    if part.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{part}")
    }
}

/// The price `numerator` / `denominator`, both positive, as a decimal:
/// exact where it ends within twelve places, else rounded to them.
fn fraction((numerator, denominator): (i128, i128)) -> String {
    const PLACES: usize = 12;
    let mut scaled = numerator / denominator;
    let mut rest = numerator % denominator;
    for _ in 0..PLACES {
        rest *= 10;
        scaled = scaled * 10 + rest / denominator;
        rest %= denominator;
    }
    if rest * 2 >= denominator {
        scaled += 1;
    }
    let scale = 10u128.pow(PLACES as u32);
    let scaled = scaled.unsigned_abs();
    let part = format!("{:012}", scaled % scale);
    let part = part.trim_end_matches('0');
    if part.is_empty() {
        format!("{}", scaled / scale)
    } else {
        format!("{}.{part}", scaled / scale)
    }
}

/// The day after `date`, `YYYY-MM-DD`.
fn next_day(date: &str) -> anyhow::Result<String> {
    let format = format_description!("[year]-[month]-[day]");
    let day = Date::parse(date, format)?;
    let next = day
        .next_day()
        .ok_or_else(|| anyhow::anyhow!("no day after {date}"))?;
    Ok(next.format(format)?)
}

/// The file of `data`; fails only on a day the ledger holds unreadably.
fn render(data: &Data) -> anyhow::Result<String> {
    let mut names = Names::default();
    for fixed in [UNCATEGORIZED, IN_TRANSIT, OPENING, ACCEPTED, GAINS] {
        names.reserve(fixed);
    }

    // The banks, each a node above its accounts, holding the bank documents
    // of none of them.
    let banks: BTreeSet<&str> = data
        .accounts
        .iter()
        .filter_map(|account| account.bank.as_deref())
        .chain(data.documents.iter().map(|document| document.bank.as_str()))
        .collect();
    let mut bank_names = Names::default();
    let mut bank_node: HashMap<&str, String> = HashMap::new();
    for bank in banks {
        let node = bank_names.unique("", bank)[1..].to_owned();
        names.reserve(&format!("{ASSETS}:{node}"));
        names.reserve(&format!("{LIABILITIES}:{node}"));
        bank_node.insert(bank, node);
    }
    let root = |loan: bool| if loan { LIABILITIES } else { ASSETS };
    // A bank's own account, above its accounts: owed, if all of them are.
    let bank_account = |bank: &str| {
        let mut accounts = data
            .accounts
            .iter()
            .filter(|account| account.bank.as_deref() == Some(bank))
            .peekable();
        let owed = accounts.peek().is_some() && accounts.all(|account| account.loan);
        format!("{}:{}", root(owed), bank_node[bank])
    };
    let mut account_name: HashMap<i64, String> = HashMap::new();
    for account in &data.accounts {
        let root = root(account.loan);
        let parent = match &account.bank {
            Some(bank) => format!("{root}:{}", bank_node[bank.as_str()]),
            None => root.to_owned(),
        };
        account_name.insert(account.id, names.unique(&parent, &account.name));
    }
    let category_name = category_names(data, &mut names);

    let commodity = commodity_names(data);
    let booked = book(data, &account_name, &commodity);

    let mut file = File::default();
    transactions(data, &account_name, &category_name, &booked, &mut file)?;
    securities(data, &commodity, &booked, &mut file);
    balances(data, &account_name, &mut file)?;
    for document in &data.documents {
        let account = match document.account_id {
            Some(id) => account_name[&id].clone(),
            None => bank_account(&document.bank),
        };
        file.uses(&account, &document.date);
        let path = quoted(&format!("{ARCHIVE_FOLDER}/{}", document.path));
        file.add(
            &document.date,
            Directive::Document,
            format!("{} document {account} {path}\n", document.date),
        );
    }

    // Every account opened on its first day of use, those never used on the
    // first day of the file; the closed closed after their last.
    let first_day = file
        .entries
        .iter()
        .map(|entry| entry.date.clone())
        .min()
        .unwrap_or_else(|| data.created.clone());
    // An account in its currency; a depot, holding securities, booked
    // first in, first out.
    let mut opened: BTreeMap<String, String> = BTreeMap::new();
    for account in &data.accounts {
        let constraint = if account.depot {
            " \"FIFO\"".to_owned()
        } else {
            format!(" {}", account.currency)
        };
        opened.insert(account_name[&account.id].clone(), constraint);
    }
    for name in category_name.values().chain(file.used.keys()) {
        opened.entry(name.clone()).or_default();
    }
    let closed: BTreeSet<&str> = data
        .accounts
        .iter()
        .filter(|account| account.closed)
        .map(|account| account_name[&account.id].as_str())
        .collect();
    for (name, constraint) in &opened {
        let (open, last) = file
            .used
            .get(name)
            .cloned()
            .unwrap_or_else(|| (first_day.clone(), first_day.clone()));
        file.add(
            &open,
            Directive::Open,
            format!("{open} open {name}{constraint}\n"),
        );
        if closed.contains(name.as_str()) {
            let close = next_day(&last)?;
            file.add(&close, Directive::Close, format!("{close} close {name}\n"));
        }
    }

    let mut entries = std::mem::take(&mut file.entries);
    entries.sort_by(|a, b| (&a.date, a.directive).cmp(&(&b.date, b.directive)));
    let currencies: BTreeSet<&str> = data
        .accounts
        .iter()
        .map(|account| account.currency.as_str())
        .collect();
    let mut text = String::from(
        "; The ledger of my-money, exported for the backup: open it with fava.\n\
         option \"title\" \"Haushaltsbuch\"\n\
         option \"name_equity\" \"Eigenkapital\"\n",
    );
    for (option, root) in [
        ("name_assets", ASSETS),
        ("name_liabilities", LIABILITIES),
        ("name_income", INCOME),
        ("name_expenses", EXPENSES),
    ] {
        text += &format!("option \"{option}\" \"{root}\"\n");
    }
    for currency in currencies {
        text += &format!("option \"operating_currency\" \"{currency}\"\n");
    }
    for entry in entries {
        text.push('\n');
        text += &entry.text;
    }
    Ok(text)
}

/// Every category's full name: the top ones and all under them under
/// income, if most of their parts bring money in, else under spending.
fn category_names(data: &Data, names: &mut Names) -> HashMap<i64, String> {
    let income = crate::report::income_tops(
        &data.categories,
        data.splits
            .iter()
            .map(|split| (split.category_id, split.amount)),
    );
    let mut full: HashMap<i64, String> = HashMap::new();
    let mut todo: Vec<&my_money_types::Category> = data.categories.children(None).collect();
    todo.reverse();
    while let Some(category) = todo.pop() {
        let parent = match category.parent_id {
            Some(id) => full[&id].clone(),
            None if income.contains(&category.id) => INCOME.into(),
            None => EXPENSES.into(),
        };
        full.insert(category.id, names.unique(&parent, &category.name_de));
        todo.extend(data.categories.children(Some(category.id)).rev());
    }
    full
}

/// `rows` by the id of the transaction each is of, `txn` gives.
fn by_transaction<T>(rows: &[T], txn: impl Fn(&T) -> i64) -> HashMap<i64, Vec<&T>> {
    let mut by: HashMap<i64, Vec<&T>> = HashMap::new();
    for row in rows {
        by.entry(txn(row)).or_default().push(row);
    }
    by
}

/// Every transaction of the ledger, into `file`.
fn transactions(
    data: &Data,
    account_name: &HashMap<i64, String>,
    category_name: &HashMap<i64, String>,
    booked: &Booked,
    file: &mut File,
) -> anyhow::Result<()> {
    let fee = |category: i64| {
        data.categories
            .get(category)
            .is_some_and(|category| holdings::is_fee(&category.name_de))
    };
    let mut legs = by_transaction(&data.legs, |leg| leg.txn_id);
    let mut splits = by_transaction(&data.splits, |split| split.txn_id);
    let mut trades = by_transaction(&data.trades, |trade| trade.txn_id);
    let currency: HashMap<i64, &str> = data
        .accounts
        .iter()
        .map(|account| (account.id, account.currency.as_str()))
        .collect();
    let leg_posting = |leg: &LegRow| {
        Posting::new(
            &account_name[&leg.account_id],
            leg.amount,
            currency[&leg.account_id],
        )
    };

    for txn in &data.txns {
        let legs = legs.remove(&txn.id).unwrap_or_default();
        let splits = splits.remove(&txn.id).unwrap_or_default();
        let trades = trades.remove(&txn.id).unwrap_or_default();
        let payee = txn.payee.as_deref();

        // A transfer booked on two days: one entry on each, through the
        // money in transit, in the currency it left in. One in a currency
        // whose two amounts differ is one entry, as below, the difference
        // not categorized.
        if let [a, b] = legs.as_slice()
            && a.date != b.date
            && splits.is_empty()
            && trades.is_empty()
            && a.amount.signum() == -b.amount.signum()
            && (currency[&a.account_id] != currency[&b.account_id] || a.amount == -b.amount)
        {
            let (out, into) = if a.amount < 0 { (a, b) } else { (b, a) };
            let link = format!("umbuchung-{}", txn.id);
            let out_currency = currency[&out.account_id];
            let mut arrived = leg_posting(into);
            if currency[&into.account_id] != out_currency {
                arrived.price = Some((-out.amount, out_currency.to_owned()));
            }
            file.transaction(
                &out.date,
                false,
                payee,
                out.statement_text.as_deref().unwrap_or_default(),
                Some(&link),
                &[
                    leg_posting(out),
                    Posting::new(IN_TRANSIT, -out.amount, out_currency),
                ],
            );
            file.transaction(
                &into.date,
                false,
                payee,
                into.statement_text.as_deref().unwrap_or_default(),
                Some(&link),
                &[Posting::new(IN_TRANSIT, out.amount, out_currency), arrived],
            );
            continue;
        }

        let date = legs
            .first()
            .map_or(txn.date.as_str(), |leg| leg.date.as_str());
        let mut postings: Vec<Posting> = legs.iter().map(|leg| leg_posting(leg)).collect();
        let mut charges: Vec<Charge> = Vec::new();
        for split in &splits {
            charges.push(Charge {
                at: postings.len(),
                currency: split.currency.clone(),
                spending: split.amount < 0,
                fee: fee(split.category_id),
            });
            postings.push(Posting::new(
                &category_name[&split.category_id],
                -split.amount,
                &split.currency,
            ));
        }
        let mut units_booked = false;
        for trade in &trades {
            match booked.trades.get(&trade.id) {
                Some(held) => {
                    postings.extend(held.iter().map(|posting| Posting {
                        of_trade: true,
                        ..posting.clone()
                    }));
                    units_booked = true;
                }
                None => postings.push(Posting::new(
                    &account_name[&trade.depot_id],
                    trade.amount,
                    &trade.currency,
                )),
            }
        }
        if units_booked {
            counted_in_trades(&mut postings, &charges);
        }
        postings.retain(|posting| posting.amount != 0 || posting.held.is_some());
        if postings.is_empty() {
            continue;
        }
        price_between_currencies(&mut postings);

        let mut residual: BTreeMap<String, i64> = BTreeMap::new();
        for posting in &postings {
            let (amount, currency) = posting.weight();
            *residual.entry(currency.to_owned()).or_default() += amount;
        }
        let to = if legs.iter().any(|leg| leg.open_transfer) {
            IN_TRANSIT
        } else if legs.is_empty() || legs.iter().any(|leg| leg.opening) {
            OPENING
        } else if legs.iter().any(|leg| leg.gap) {
            // What two statements differ by, a statement between them
            // missing.
            ACCEPTED
        } else {
            UNCATEGORIZED
        };
        let mut flagged = false;
        for (currency, amount) in residual {
            if amount != 0 {
                postings.push(Posting::new(to, -amount, &currency));
                flagged |= to == UNCATEGORIZED;
            }
        }
        let mut texts: Vec<&str> = Vec::new();
        for leg in &legs {
            if let Some(text) = leg.statement_text.as_deref()
                && !text.is_empty()
                && !texts.contains(&text)
            {
                texts.push(text);
            }
        }
        let narration = texts.join(" / ");
        // A trade whose money is booked on another day than the trade, as
        // a statement may: its units, gain and money on the depot on the
        // trade's day, the money paid on its own, tied through the money in
        // transit.
        if units_booked && date != txn.date {
            let (of_trade, paid): (Vec<Posting>, Vec<Posting>) =
                postings.into_iter().partition(|posting| posting.of_trade);
            let mut moved: BTreeMap<String, i64> = BTreeMap::new();
            for posting in &of_trade {
                let (amount, currency) = posting.weight();
                *moved.entry(currency.to_owned()).or_default() += amount;
            }
            let in_transit = |sign: i64| -> Vec<Posting> {
                moved
                    .iter()
                    .filter(|(_, amount)| **amount != 0)
                    .map(|(currency, amount)| Posting::new(IN_TRANSIT, sign * amount, currency))
                    .collect()
            };
            let link = format!("handel-{}", txn.id);
            let paid: Vec<Posting> = paid.into_iter().chain(in_transit(1)).collect();
            let of_trade: Vec<Posting> = of_trade.into_iter().chain(in_transit(-1)).collect();
            file.transaction(date, flagged, payee, &narration, Some(&link), &paid);
            file.transaction(&txn.date, false, payee, &narration, Some(&link), &of_trade);
            continue;
        }
        file.transaction(date, flagged, payee, &narration, None, &postings);
    }
    Ok(())
}

/// A split's posting in a transaction, and what the holdings may count of
/// it in a trade's money.
struct Charge {
    /// Where among the transaction's postings.
    at: usize,
    currency: String,
    /// Money spent, not received.
    spending: bool,
    /// In the category of the bank's fees.
    fee: bool,
}

/// Leaves out of `postings` the `charges` the holdings count in the cost of
/// a trade's units or in what a sale brought (US-57), so they are not
/// spending as well: in each currency the transaction does not balance in,
/// the fees, else all spending, else all splits, whichever is what it is
/// off by. KMyMoney books a trade's charges beside its value; the holdings
/// count them in its money, as German tax does.
fn counted_in_trades(postings: &mut Vec<Posting>, charges: &[Charge]) {
    let mut off: BTreeMap<String, i64> = BTreeMap::new();
    for posting in postings.iter() {
        let (amount, currency) = posting.weight();
        *off.entry(currency.to_owned()).or_default() += amount;
    }
    let mut counted: BTreeSet<usize> = BTreeSet::new();
    for (currency, amount) in off {
        if amount == 0 {
            continue;
        }
        let of_currency = || charges.iter().filter(|charge| charge.currency == currency);
        let kinds: [Vec<usize>; 3] = [
            of_currency()
                .filter(|charge| charge.fee && charge.spending)
                .map(|charge| charge.at)
                .collect(),
            of_currency()
                .filter(|charge| charge.spending)
                .map(|charge| charge.at)
                .collect(),
            of_currency().map(|charge| charge.at).collect(),
        ];
        if let Some(kind) = kinds.into_iter().find(|kind| {
            !kind.is_empty() && kind.iter().map(|&at| postings[at].amount).sum::<i64>() == amount
        }) {
            counted.extend(kind);
        }
    }
    let mut at = 0;
    postings.retain(|_| {
        at += 1;
        !counted.contains(&(at - 1))
    });
}

/// Balances `postings` that are in two currencies, the one's against the
/// other's, by giving the one posting in one of them the other's amount as
/// its total price: as a transfer between currencies carries the amount
/// each statement printed, converting nothing. The posting of money
/// coming in takes the price, if both are alone in their currency. Units
/// held count at their cost, in its currency, and never take a price: a
/// trade paid in another currency than its depot's has the money paid
/// priced at the cost.
fn price_between_currencies(postings: &mut [Posting]) {
    /// What a currency's postings add up to, and how many there are.
    #[derive(Default)]
    struct Off {
        amount: i64,
        postings: usize,
    }
    let mut by_currency: BTreeMap<String, Off> = BTreeMap::new();
    for posting in postings.iter() {
        let off = by_currency.entry(posting.currency.clone()).or_default();
        off.amount += posting.amount;
        off.postings += 1;
    }
    by_currency.retain(|_, off| off.amount != 0);
    let off: Vec<(String, Off)> = by_currency.into_iter().collect();
    let [first, second] = off.as_slice() else {
        return;
    };
    if first.1.amount.signum() != -second.1.amount.signum() {
        return;
    }
    // The posting alone in its currency, priced in the other's.
    let priced: Vec<(usize, &(String, Off))> = [(first, second), (second, first)]
        .into_iter()
        .filter(|(this, _)| this.1.postings == 1)
        .filter_map(|(this, other)| {
            let at = postings
                .iter()
                .position(|posting| posting.currency == this.0)
                .filter(|&at| postings[at].held.is_none())?;
            Some((at, other))
        })
        .collect();
    let chosen = priced
        .iter()
        .find(|(at, _)| postings[*at].amount > 0)
        .or(priced.first());
    if let Some((at, (currency, off))) = chosen {
        postings[*at].price = Some((off.amount.abs(), currency.clone()));
    }
}

/// The closing balance of every reconciled statement, as a balance
/// assertion on its account: of each account's statements by period, those
/// up to the first that is flagged (US-34), as from it on the ledger's
/// balance misses the statements'. A difference the owner accepted is
/// booked where it arises, so the balances after it hold.
fn balances(
    data: &Data,
    account_name: &HashMap<i64, String>,
    file: &mut File,
) -> anyhow::Result<()> {
    let mut by_account: BTreeMap<i64, Vec<&Statement>> = BTreeMap::new();
    for statement in &data.statements {
        if matches!(statement.import, StatementImport::Imported { .. }) {
            by_account
                .entry(statement.account_id)
                .or_default()
                .push(statement);
        }
    }
    for (account, mut statements) in by_account {
        statements.sort_by(|a, b| (&a.end, &a.start).cmp(&(&b.end, &b.start)));
        let account = &account_name[&account];
        for statement in statements {
            if statement.import.flagged() {
                break;
            }
            let StatementImport::Imported {
                closing,
                discontinuity,
                against_kmymoney,
                ..
            } = &statement.import
            else {
                continue;
            };
            if let Some(gap) = discontinuity
                && let Some(reason) = &gap.accepted
            {
                let date = statement.start.as_deref().unwrap_or(&statement.end);
                accepted_difference(file, date, account, &gap.difference, reason);
            }
            if let Some(against) = against_kmymoney
                && let Some(reason) = &against.accepted
            {
                accepted_difference(file, LAST_DAY, account, &against.difference, reason);
            }
            let date = next_day(&statement.end)?;
            file.uses(account, &date);
            file.add(
                &date,
                Directive::Balance,
                format!(
                    "{date} balance {account}  {} {}\n",
                    decimal(closing.amount),
                    closing.currency
                ),
            );
        }
    }
    Ok(())
}

/// A difference between statements the owner accepted with `reason`, booked
/// on `account` on `date`.
fn accepted_difference(
    file: &mut File,
    date: &str,
    account: &str,
    difference: &my_money_types::Money,
    reason: &str,
) {
    file.transaction(
        date,
        false,
        None,
        &format!("Akzeptierte Abweichung: {reason}"),
        None,
        &[
            Posting::new(account, difference.amount, &difference.currency),
            Posting::new(ACCEPTED, -difference.amount, &difference.currency),
        ],
    );
}

/// The securities' units in the depots, as the app's holdings count them
/// first in, first out (US-57): each day one of a security's trades is on,
/// its lots in the depot become what the app holds at the end of the day,
/// so beancount's units and cost are the app's on every day.
#[derive(Default)]
struct Booked {
    /// Of each trade, the postings in place of its money: those of the
    /// lots changed and the gain realized on the day of its security, by
    /// its last trade of the day; its money, on the depot until then, by
    /// any other.
    trades: HashMap<i64, Vec<Posting>>,
    /// The first day each security is in a depot, by commodity.
    first: HashMap<String, String>,
}

/// Each depot's lots of each security, day by day as the holdings have them
/// ([`holdings::timeline`]). A lot is named by a label, so beancount takes
/// exactly the lots the app does: one the app no longer has as it was is
/// taken whole, and what is left of it, or a lot new that day, added; one
/// added again keeps its label.
fn book(
    data: &Data,
    account_name: &HashMap<i64, String>,
    commodity: &HashMap<i64, String>,
) -> Booked {
    let mut booked = Booked::default();
    for (held, days) in &data.holdings {
        let depot = &account_name[&held.depot_id];
        let code = &commodity[&held.security_id];
        let currency = held.currency.as_str();
        let added = |lot: &holdings::Lot, label: &str| {
            let held = Held {
                units: lot.units,
                commodity: code.clone(),
                lot: format!(
                    "{{{{{} {currency}, {}, \"{label}\"}}}}",
                    decimal(lot.cost),
                    lot.day
                ),
            };
            Posting::held(depot, held, lot.cost, currency)
        };
        let taken = |lot: &holdings::Lot, label: &str| {
            let held = Held {
                units: -lot.units,
                commodity: code.clone(),
                lot: format!("{{\"{label}\"}}"),
            };
            Posting::held(depot, held, -lot.cost, currency)
        };

        let mut lots: Vec<(holdings::Lot, String)> = Vec::new();
        let mut gains = 0;
        let mut labels = 0;
        for day in days {
            // The lots kept as they were, in order; the others taken whole.
            let mut kept: Vec<Option<String>> = Vec::new();
            let mut from = 0;
            for lot in &day.position.lots {
                let found = (from..lots.len()).find(|&at| lots[at].0 == *lot);
                if let Some(at) = found {
                    from = at + 1;
                }
                kept.push(found.map(|at| lots[at].1.clone()));
            }
            let mut postings = Vec::new();
            let mut freed: Vec<(String, String)> = Vec::new();
            for (lot, label) in &lots {
                if !kept.contains(&Some(label.clone())) {
                    postings.push(taken(lot, label));
                    freed.push((lot.day.clone(), label.clone()));
                }
            }
            let mut now = Vec::new();
            for (lot, kept) in day.position.lots.iter().zip(kept) {
                let label = kept.unwrap_or_else(|| {
                    let label = match freed.iter().position(|(day, _)| *day == lot.day) {
                        Some(at) => freed.remove(at).1,
                        None => {
                            labels += 1;
                            format!("Los {labels}")
                        }
                    };
                    postings.push(added(lot, &label));
                    label
                });
                now.push((lot.clone(), label));
            }
            lots = now;
            // The gains realized, but while a month of Minveo's that does
            // not add up is under way: its money waits on the depot for
            // its units (US-82).
            let mut moved: i64 = postings.iter().map(|posting| posting.amount).sum();
            if !day.month_open {
                let gain = day.position.gains() - gains;
                gains += gain;
                if gain != 0 {
                    postings.push(Posting::new(GAINS, -gain, currency));
                }
                moved -= gain;
            }

            let first = booked.first.entry(code.clone()).or_insert(day.day.clone());
            if day.day < *first {
                first.clone_from(&day.day);
            }
            // The day's money on the depot, each trade's but the last's,
            // which moves it into lots and gains, or leaves it there.
            let Some((last, others)) = day.trades.split_last() else {
                continue;
            };
            for counted in others {
                booked.trades.insert(
                    counted.trade,
                    vec![Posting::new(depot, counted.money, currency)],
                );
            }
            if last.money - moved != 0 {
                postings.push(Posting::new(depot, last.money - moved, currency));
            }
            booked.trades.insert(last.trade, postings);
        }
    }
    booked
}

/// Each security's commodity: its ISIN; else its symbol, if beancount
/// takes it as one; else its name made into one. No two the same, nor one
/// a currency of the ledger.
fn commodity_names(data: &Data) -> HashMap<i64, String> {
    let mut taken: BTreeSet<String> = data
        .accounts
        .iter()
        .map(|account| account.currency.clone())
        .collect();
    let mut names = HashMap::new();
    for security in &data.securities {
        let base = [&security.isin, &security.symbol]
            .into_iter()
            .flatten()
            .find(|code| is_commodity(code))
            .cloned()
            .unwrap_or_else(|| commodity_of(&security.name));
        let mut name = base.clone();
        let mut n = 1;
        while taken.contains(&name) {
            n += 1;
            let suffix = format!("-{n}");
            let keep = base.len().min(MAX_COMMODITY - suffix.len());
            name = format!("{}{suffix}", &base[..keep]);
        }
        taken.insert(name.clone());
        names.insert(security.id, name);
    }
    names
}

/// The longest commodity beancount takes.
const MAX_COMMODITY: usize = 24;

/// Whether beancount takes `code` as a commodity: capital letters and
/// digits, `'._-` between them, starting with a letter.
fn is_commodity(code: &str) -> bool {
    let bytes = code.as_bytes();
    (2..=MAX_COMMODITY).contains(&bytes.len())
        && bytes[0].is_ascii_uppercase()
        && bytes[bytes.len() - 1].is_ascii_alphanumeric()
        && !bytes[bytes.len() - 1].is_ascii_lowercase()
        && bytes.iter().all(|&byte| {
            byte.is_ascii_uppercase() || byte.is_ascii_digit() || b"'._-".contains(&byte)
        })
}

/// `name` made into a commodity: its letters and digits in capitals, `-`
/// between the words, cut to fit.
fn commodity_of(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.to_ascii_uppercase())
        .collect();
    let mut code = words.join("-");
    if !code.starts_with(|c: char| c.is_ascii_uppercase()) {
        code.insert(0, 'X');
    }
    code.truncate(MAX_COMMODITY - 3);
    let code = code.trim_end_matches('-').to_owned();
    if code.len() < 2 {
        format!("{code}X")
    } else {
        code
    }
}

/// Each security as a commodity, with its name, from its first day in a
/// depot or its first price; and every price the app keeps of it.
fn securities(data: &Data, commodity: &HashMap<i64, String>, booked: &Booked, file: &mut File) {
    let names: HashMap<i64, &str> = data
        .securities
        .iter()
        .map(|security| (security.id, security.name.as_str()))
        .collect();
    let mut depot_currencies: HashMap<i64, BTreeSet<&str>> = HashMap::new();
    for (held, _) in &data.holdings {
        depot_currencies
            .entry(held.security_id)
            .or_default()
            .insert(held.currency.as_str());
    }
    for (security, prices) in &data.prices {
        let code = &commodity[security];
        let first = [
            booked.first.get(code).map(String::as_str),
            prices.all().first().map(|price| price.day.as_str()),
        ]
        .into_iter()
        .flatten()
        .min();
        let Some(first) = first else {
            continue;
        };
        file.add(
            first,
            Directive::Commodity,
            format!(
                "{first} commodity {code}\n  name: {}\n",
                quoted(names[security])
            ),
        );
        for price in prices.all() {
            file.add(
                &price.day,
                Directive::Price,
                format!(
                    "{} price {code}  {} {}\n",
                    price.day,
                    fraction((price.price.0.into(), price.price.1.into())),
                    price.currency
                ),
            );
            // In the currency of a depot holding it, at the day's rates
            // the app keeps, as it values the depot: beancount values a
            // security only in the currency of its cost.
            for currency in depot_currencies.get(security).into_iter().flatten() {
                if price.currency == *currency || prices.has(&price.day, currency) {
                    continue;
                }
                let (Some(from), Some(to)) = (
                    data.rate(&price.currency, &price.day),
                    data.rate(currency, &price.day),
                ) else {
                    continue;
                };
                let numerator = i128::from(price.price.0) * from.0 * to.1;
                let denominator = i128::from(price.price.1) * from.1 * to.0;
                file.add(
                    &price.day,
                    Directive::Price,
                    format!(
                        "{} price {code}  {} {currency}\n",
                        price.day,
                        fraction((numerator, denominator))
                    ),
                );
            }
        }
    }
}

/// `name` as one part of a beancount account name: what beancount does not
/// accept in one turned into `-`, the first letter upper case.
fn component(name: &str) -> String {
    let mut parts = name
        .split(|c: char| !(c.is_alphabetic() || c.is_ascii_digit()))
        .filter(|part| !part.is_empty());
    let mut converted: String = match parts.next() {
        Some(first) => {
            let mut chars = first.chars();
            let initial = chars.next().unwrap_or('X');
            let upper: String = initial.to_uppercase().collect();
            let accepted = |c: char| c.is_uppercase() || c.is_ascii_digit();
            if upper.starts_with(accepted) {
                upper + chars.as_str()
            } else {
                // A letter with no upper case, as in some scripts.
                format!("X{first}")
            }
        }
        None => "X".into(),
    };
    for part in parts {
        converted.push('-');
        converted.push_str(part);
    }
    converted
}

/// The account names given so far: no two the same, though two names in
/// the ledger may convert to one.
#[derive(Default)]
struct Names {
    given: std::collections::HashSet<String>,
}

impl Names {
    /// Takes `full`, a name the file gives itself, before any other.
    fn reserve(&mut self, full: &str) {
        self.given.insert(full.to_owned());
    }

    /// The account `name` under `parent`, a full name, converted
    /// ([`component`]); the second to convert to a name taken gets `-2`,
    /// and so on.
    fn unique(&mut self, parent: &str, name: &str) -> String {
        let base = format!("{parent}:{}", component(name));
        let mut full = base.clone();
        let mut n = 1;
        while self.given.contains(&full) {
            n += 1;
            full = format!("{base}-{n}");
        }
        self.given.insert(full.clone());
        full
    }
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    #[test]
    fn a_name_beancount_does_not_accept_is_converted_the_same_way_every_time() {
        assert_eq!(component("DNB brukskonto"), "DNB-brukskonto");
        assert_eq!(component("Gesundheit & Pflege"), "Gesundheit-Pflege");
        assert_eq!(component("ärzte"), "Ärzte");
        assert_eq!(component("1822direkt Tagesgeld"), "1822direkt-Tagesgeld");
        assert_eq!(component("Bøker (brukt)"), "Bøker-brukt");
        assert_eq!(component("Øl, vin"), "Øl-vin");
        assert_eq!(component("Bücher"), "Bücher");
        assert_eq!(component("& Co"), "Co");
        assert_eq!(component("?"), "X");
        assert_eq!(component("-teil"), "Teil");
        assert_eq!(component("x²"), "X");
    }

    #[test]
    fn no_two_names_end_up_the_same() {
        let mut names = Names::default();
        assert_eq!(names.unique("Ausgaben", "A & B"), "Ausgaben:A-B");
        assert_eq!(names.unique("Ausgaben", "A B"), "Ausgaben:A-B-2");
        assert_eq!(names.unique("Ausgaben", "A-B"), "Ausgaben:A-B-3");
        assert_eq!(names.unique("Einnahmen", "A B"), "Einnahmen:A-B");
        names.reserve("Aktiva:Unterwegs");
        assert_eq!(names.unique("Aktiva", "unterwegs"), "Aktiva:Unterwegs-2");
    }

    mod route {
        use std::path::Path;
        use std::sync::Arc;

        use crate::exchange_rate::{ExchangeRates, tests::Bank};
        use crate::history::{
            Account, Category, History, Leg, Price, Security, Split, Trade, TradeKind, Transaction,
        };
        use crate::test_app::{self, App, document_sample, sample};

        /// What beancount's own check says of the file `text`, put in a
        /// backup folder with the app's statement archive beside it:
        /// `None` if it accepts it.
        fn bean_check(app: &App, text: &str) -> Option<String> {
            let folder = tempfile::tempdir().unwrap();
            copy(
                app.ledger.archive_dir(),
                &folder.path().join(super::super::ARCHIVE_FOLDER),
            );
            let file = folder.path().join("ledger.beancount");
            std::fs::write(&file, text).unwrap();
            let output = std::process::Command::new("bean-check")
                .arg(&file)
                .output()
                .expect("beancount's bean-check, installed with `pipx install beancount`");
            (!output.status.success()).then(|| {
                String::from_utf8_lossy(&output.stdout).into_owned()
                    + &String::from_utf8_lossy(&output.stderr)
            })
        }

        /// The folder `from` and all in it, as `to`.
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    copy(&entry.path(), &to.join(entry.file_name()));
                } else {
                    std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
                }
            }
        }

        /// The beancount file as the backup delivers it.
        async fn beancount(app: &App) -> String {
            let response = test_app::request(app, "GET", crate::backup::BEANCOUNT_PATH, None).await;
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            test_app::text(response).await
        }

        /// The id of the leg read from a statement of `amount`.
        async fn leg(app: &App, amount: i64) -> i64 {
            sqlx::query_scalar("SELECT id FROM leg WHERE amount = ? AND source = 'statement'")
                .bind(amount)
                .fetch_one(app.ledger.pool())
                .await
                .unwrap()
        }

        /// A transaction of KMyMoney's on the account at `account`, in
        /// the category at `category`, if any.
        fn booked(date: &str, account: usize, amount: i64, category: Option<usize>) -> Transaction {
            Transaction {
                date: date.into(),
                payee: None,
                legs: vec![Leg {
                    account,
                    amount,
                    statement_text: Some("Aus KMyMoney".into()),
                }],
                splits: category
                    .map(|category| Split {
                        category,
                        amount,
                        currency: "NOK".into(),
                    })
                    .into_iter()
                    .collect(),
                trades: vec![],
                opening: false,
            }
        }

        /// The owner's accounts, N26's in euros, with KMyMoney's history up
        /// to `dnb` on the DNB current account, a salary in and groceries
        /// out, and to the balance of N26's first statement.
        fn history(dnb: i64) -> History {
            let mut accounts = test_app::accounts();
            for account in &mut accounts {
                if account.name == "N26 Konto" {
                    account.currency = "EUR".into();
                }
            }
            let category = |name: &str| Category {
                name_de: name.into(),
                name_no: name.into(),
                parent: None,
            };
            History {
                accounts,
                categories: vec![category("Gehalt"), category("Lebensmittel")],
                transactions: vec![
                    booked("2024-12-01", 0, dnb + 54_33, Some(0)),
                    booked("2024-12-15", 0, -54_33, Some(1)),
                    booked("2024-12-31", 2, 1_000_00, None),
                ],
                ..History::default()
            }
        }

        /// The app over `history`, with the euro at 6.70 kroner all
        /// January.
        async fn app(history: &History) -> App {
            let bank = Arc::new(Bank::default());
            let mut day = time::macros::date!(2025 - 01 - 01);
            while day.month() == time::Month::January {
                bank.publish("EUR", day, "6.70");
                day = day.next_day().unwrap();
            }
            test_app::app_with_rates(history, ExchangeRates::new(bank)).await
        }

        /// January's statements of the DNB current account and of N26.
        async fn upload_january(app: &App) {
            test_app::upload(
                app,
                &[
                    ("januar.pdf", &sample("dnb-current")),
                    ("n26.pdf", &sample("n26")),
                ],
            )
            .await;
        }

        /// The file, which beancount's own check must accept.
        async fn checked(app: &App) -> String {
            let text = beancount(app).await;
            if let Some(errors) = bean_check(app, &text) {
                panic!("{errors}\n{text}");
            }
            text
        }

        #[tokio::test]
        async fn the_backup_holds_the_ledger_as_a_beancount_file_beancount_accepts() {
            let app = app(&history(12_345_67)).await;
            upload_january(&app).await;
            test_app::upload(
                &app,
                &[("årsoppgave.pdf", &document_sample("dnb-tax-summary"))],
            )
            .await;
            test_app::set_category(&app, leg(&app, 42_683_21).await, "Gehalt").await;

            let text = checked(&app).await;

            // German names throughout, the root accounts too.
            assert!(text.contains("option \"name_assets\" \"Aktiva\""), "{text}");
            assert!(
                text.contains(" open Aktiva:DNB:DNB-brukskonto NOK\n"),
                "{text}"
            );
            assert!(text.contains(" open Aktiva:N26:N26-Konto EUR\n"), "{text}");
            // Each category under income or spending, by most of its parts.
            assert!(
                text.contains("  Einnahmen:Gehalt  -42683.21 NOK\n"),
                "{text}"
            );
            assert!(
                text.contains("  Ausgaben:Lebensmittel  54.33 NOK\n"),
                "{text}"
            );
            // Not categorized yet.
            assert!(
                text.contains("  Ausgaben:Unkategorisiert  898.00 NOK\n"),
                "{text}"
            );
            // The transfer from kroner to euros, its legs on their own days,
            // each with its amount as on its statement.
            assert!(text.contains("2025-01-17 * \"Kontoregulering nr. 325 Overføring Mellom Egne Konti\" ^umbuchung-"), "{text}");
            assert!(
                text.contains(
                    "  Aktiva:DNB:DNB-brukskonto  -10000.00 NOK\n  Aktiva:Unterwegs  10000.00 NOK\n"
                ),
                "{text}"
            );
            assert!(text.contains("  Aktiva:Unterwegs  -10000.00 NOK\n  Aktiva:N26:N26-Konto  1500.00 EUR @@ 10000.00 NOK\n"), "{text}");
            // The closing balance of the reconciled statement.
            assert!(
                text.contains("2025-02-01 balance Aktiva:DNB:DNB-brukskonto  33952.25 NOK\n"),
                "{text}"
            );
            // The statements and bank documents, beside the file.
            assert!(
                text.contains("2025-01-31 document Aktiva:DNB:DNB-brukskonto \"archive/"),
                "{text}"
            );
            assert!(text.contains(" document Aktiva:DNB \"archive/"), "{text}");
            app.ledger.close().await.unwrap();
        }

        #[tokio::test]
        async fn a_flagged_statement_has_no_balance_assertion_until_its_difference_is_accepted() {
            // A cent less in KMyMoney than on the statement on 31.12.2024.
            let app = app(&history(12_345_66)).await;
            upload_january(&app).await;

            let text = checked(&app).await;
            assert!(
                !text.contains("balance Aktiva:DNB:DNB-brukskonto"),
                "{text}"
            );
            assert!(
                text.contains("2025-02-01 balance Aktiva:N26:N26-Konto  1114.01 EUR\n"),
                "{text}"
            );

            let january = sample("dnb-current");
            let id = test_app::id_of(&app, &january).await;
            let response = test_app::request(
                &app,
                "PUT",
                &my_money_types::accepted_path(id, my_money_types::Check::Kmymoney),
                Some(&serde_json::json!({ "reason": "Rundung" })),
            )
            .await;
            assert_eq!(response.status(), axum::http::StatusCode::NO_CONTENT);

            let text = checked(&app).await;
            assert!(
                text.contains(
                    "2024-12-31 * \"Akzeptierte Abweichung: Rundung\"\n  \
                     Aktiva:DNB:DNB-brukskonto  0.01 NOK\n  \
                     Eigenkapital:Abweichungen  -0.01 NOK\n"
                ),
                "{text}"
            );
            assert!(
                text.contains("2025-02-01 balance Aktiva:DNB:DNB-brukskonto  33952.25 NOK\n"),
                "{text}"
            );
            app.ledger.close().await.unwrap();
        }

        /// Millionths of a unit of a security.
        const UNIT: i64 = 1_000_000;

        /// A trade of KMyMoney's between the giro account, at 0, and the
        /// depot, at 1, with the money on the giro account and the splits
        /// beside the trade's value.
        fn traded(
            date: &str,
            security: usize,
            kind: TradeKind,
            units: i64,
            (amount, currency): (i64, &str),
            giro: i64,
            splits: &[(usize, i64)],
        ) -> Transaction {
            Transaction {
                date: date.into(),
                payee: None,
                legs: vec![Leg {
                    account: 0,
                    amount: giro,
                    statement_text: None,
                }],
                splits: splits
                    .iter()
                    .map(|&(category, amount)| Split {
                        category,
                        amount,
                        currency: currency.into(),
                    })
                    .collect(),
                trades: vec![Trade {
                    depot: 1,
                    security,
                    kind,
                    units,
                    amount,
                    currency: currency.into(),
                }],
                opening: false,
            }
        }

        /// A giro account and a depot at ING, in euros; a fund known by
        /// its ISIN, bought twice, the first time with a load, and sold in
        /// part with taxes and fees; and a fund in dollars known by its
        /// name, bought with euros.
        fn securities() -> History {
            let account = |name: &str, depot: bool| Account {
                currency: "EUR".into(),
                depot,
                ..test_app::account(name, "ING", None)
            };
            let category = |name: &str| Category {
                name_de: name.into(),
                name_no: name.into(),
                parent: None,
            };
            History {
                accounts: vec![account("Diba Giro", false), account("DiBa Depot", true)],
                categories: vec![
                    category("Ausgabeaufschlag"),
                    category("Abgeltungssteuer"),
                    category("Bankgebühren"),
                ],
                securities: vec![
                    Security {
                        name: "Fonds A".into(),
                        symbol: Some("DE0001234567".into()),
                        currency: "EUR".into(),
                    },
                    Security {
                        name: "Fonds B (thesaurierend)".into(),
                        symbol: None,
                        currency: "USD".into(),
                    },
                ],
                prices: vec![
                    Price {
                        security: 0,
                        date: "2022-06-30".into(),
                        currency: "EUR".into(),
                        numerator: 31,
                        denominator: 1,
                    },
                    Price {
                        security: 1,
                        date: "2022-06-30".into(),
                        currency: "USD".into(),
                        numerator: 70,
                        denominator: 3,
                    },
                ],
                transactions: vec![
                    traded(
                        "2020-01-10",
                        0,
                        TradeKind::Buy,
                        10 * UNIT,
                        (100_00, "EUR"),
                        -105_00,
                        &[(0, -5_00)],
                    ),
                    traded(
                        "2021-01-10",
                        0,
                        TradeKind::Buy,
                        10 * UNIT,
                        (200_00, "EUR"),
                        -200_00,
                        &[],
                    ),
                    traded(
                        "2021-03-01",
                        1,
                        TradeKind::Buy,
                        5_500_000,
                        (120_00, "USD"),
                        -100_00,
                        &[(0, -3_00)],
                    ),
                    traded(
                        "2021-03-01",
                        1,
                        TradeKind::Buy,
                        UNIT,
                        (20_00, "USD"),
                        -18_00,
                        &[],
                    ),
                    traded(
                        "2022-01-10",
                        0,
                        TradeKind::Sell,
                        -15 * UNIT,
                        (-450_00, "EUR"),
                        440_10,
                        &[(1, -5_00), (2, -4_90)],
                    ),
                ],
            }
        }

        /// What beancount itself holds of each security in each account
        /// at the end of each of `days`: `day account commodity units
        /// cost`, units in millionths and cost in hundredths.
        fn lots(app: &App, text: &str, days: &[String]) -> Vec<String> {
            const SCRIPT: &str = r#"
import sys
from beancount import loader
from beancount.core import data, inventory
entries, errors, _ = loader.load_file(sys.argv[1])
assert not errors, errors
for day in sys.argv[2:]:
    held = {}
    for entry in entries:
        if isinstance(entry, data.Transaction) and str(entry.date) <= day:
            for posting in entry.postings:
                if posting.cost is not None:
                    held.setdefault(posting.account, inventory.Inventory()).add_position(posting)
    for account, positions in sorted(held.items()):
        for currency in sorted(positions.currencies()):
            units = sum(p.units.number for p in positions if p.units.currency == currency)
            cost = sum(p.units.number * p.cost.number for p in positions if p.units.currency == currency)
            print(day, account, currency, round(units * 1000000), round(cost * 100))
"#;
            run_python(app, text, SCRIPT, days)
        }

        /// The lines `script` prints, run by the Python beancount is
        /// installed in over the file `text`, put beside the app's archive,
        /// and `days`.
        fn run_python(app: &App, text: &str, script: &str, days: &[String]) -> Vec<String> {
            let folder = tempfile::tempdir().unwrap();
            copy(
                app.ledger.archive_dir(),
                &folder.path().join(super::super::ARCHIVE_FOLDER),
            );
            let file = folder.path().join("ledger.beancount");
            std::fs::write(&file, text).unwrap();
            // The Python beancount is installed in, as bean-check names it.
            let bean_check = String::from_utf8(
                std::process::Command::new("sh")
                    .args(["-c", "command -v bean-check"])
                    .output()
                    .unwrap()
                    .stdout,
            )
            .unwrap();
            let first_line = std::fs::read_to_string(bean_check.trim())
                .unwrap()
                .lines()
                .next()
                .unwrap()
                .to_owned();
            let python = first_line.trim_start_matches("#!").trim();
            let output = std::process::Command::new(python)
                .arg("-I")
                .arg("-c")
                .arg(script)
                .arg(&file)
                .args(days)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        /// The money, not units, on the depot in beancount at the end of
        /// each of `days`, in hundredths of its currency.
        fn depot_money(app: &App, text: &str, days: &[String]) -> Vec<String> {
            const SCRIPT: &str = r#"
import sys
from beancount import loader
from beancount.core import data
entries, errors, _ = loader.load_file(sys.argv[1])
assert not errors, errors
for day in sys.argv[2:]:
    money = 0
    for entry in entries:
        if isinstance(entry, data.Transaction) and str(entry.date) <= day:
            for posting in entry.postings:
                if posting.account == "Aktiva:ING:DiBa-Depot" and posting.cost is None:
                    money += posting.units.number
    print(round(money * 100))
"#;
            run_python(app, text, SCRIPT, days)
        }

        /// What the app holds at the end of each of `days`, as [`lots`]
        /// gives beancount's, the commodities by `commodity` of the
        /// security's name.
        async fn holdings(app: &App, days: &[String], commodity: &[(&str, &str)]) -> Vec<String> {
            let mut lines = Vec::new();
            for day in days {
                for holding in crate::holdings::on(&app.ledger, day).await.unwrap() {
                    if holding.position.lots.is_empty() {
                        continue;
                    }
                    assert_eq!(holding.held.depot, "DiBa Depot");
                    let code = commodity
                        .iter()
                        .find(|(name, _)| *name == holding.held.security)
                        .unwrap()
                        .1;
                    lines.push(format!(
                        "{day} Aktiva:ING:DiBa-Depot {code} {} {}",
                        holding.position.units(),
                        holding.position.cost()
                    ));
                }
            }
            lines.sort();
            lines
        }

        #[tokio::test]
        async fn a_depot_holds_its_securities_in_lots_first_in_first_out_as_the_app_does() {
            let app = app(&securities()).await;
            // The dollar at 10.00 kroner and the euro at 10.50 the day of
            // the prices.
            sqlx::query(
                "INSERT INTO exchange_rate (currency, day, nok_per_unit, banking_day) \
                 VALUES ('USD', '2022-06-30', '10.00', '2022-06-30'), \
                        ('EUR', '2022-06-30', '10.50', '2022-06-30')",
            )
            .execute(app.ledger.pool())
            .await
            .unwrap();

            let text = checked(&app).await;

            // Each security a commodity, by its ISIN, else by its name.
            assert!(
                text.contains("2020-01-10 commodity DE0001234567\n  name: \"Fonds A\"\n"),
                "{text}"
            );
            assert!(
                text.contains(
                    "2021-03-01 commodity FONDS-B-THESAURIEREND\n  name: \"Fonds B (thesaurierend)\"\n"
                ),
                "{text}"
            );
            assert!(
                text.contains(" open Aktiva:ING:DiBa-Depot \"FIFO\"\n"),
                "{text}"
            );
            // A buy's load is in its cost, not spending.
            assert!(
                text.contains(
                    "  Aktiva:ING:Diba-Giro  -105.00 EUR\n  \
                     Aktiva:ING:DiBa-Depot  10 DE0001234567 {{105.00 EUR, 2020-01-10, \"Los 1\"}}\n"
                ),
                "{text}"
            );
            // Bought in dollars with euros: at the euros paid. Two buys
            // the same day: the units come with the last, the money of the
            // first on the depot until then.
            assert!(
                text.contains(
                    "  Aktiva:ING:Diba-Giro  -100.00 EUR\n  \
                     Aktiva:ING:DiBa-Depot  100.00 EUR\n"
                ),
                "{text}"
            );
            assert!(
                text.contains(
                    "  Aktiva:ING:Diba-Giro  -18.00 EUR\n  \
                     Aktiva:ING:DiBa-Depot  5.5 FONDS-B-THESAURIEREND {{100.00 EUR, 2021-03-01, \"Los 1\"}}\n  \
                     Aktiva:ING:DiBa-Depot  1 FONDS-B-THESAURIEREND {{18.00 EUR, 2021-03-01, \"Los 2\"}}\n  \
                     Aktiva:ING:DiBa-Depot  -100.00 EUR\n"
                ),
                "{text}"
            );
            // The sale takes the first lot whole and half the second, its
            // fees in what it brought, its taxes spending, its gain income:
            // 450.00 - 4.90 - 105.00 - 100.00.
            assert!(
                text.contains(
                    "  Aktiva:ING:Diba-Giro  440.10 EUR\n  \
                     Ausgaben:Abgeltungssteuer  5.00 EUR\n  \
                     Aktiva:ING:DiBa-Depot  -10 DE0001234567 {\"Los 1\"}\n  \
                     Aktiva:ING:DiBa-Depot  -10 DE0001234567 {\"Los 2\"}\n  \
                     Aktiva:ING:DiBa-Depot  5 DE0001234567 {{100.00 EUR, 2021-01-10, \"Los 2\"}}\n  \
                     Einnahmen:Realisierte-Gewinne  -240.10 EUR\n"
                ),
                "{text}"
            );
            assert!(!text.contains("  Ausgaben:Ausgabeaufschlag  "), "{text}");
            assert!(!text.contains("  Ausgaben:Bankgebühren  "), "{text}");
            // Every trade balances by itself.
            assert!(!text.contains("  Ausgaben:Unkategorisiert  "), "{text}");
            // Every price, exact or to twelve places.
            assert!(
                text.contains("2022-06-30 price DE0001234567  31 EUR\n"),
                "{text}"
            );
            assert!(
                text.contains("2022-06-30 price FONDS-B-THESAURIEREND  23.333333333333 USD\n"),
                "{text}"
            );
            // And in the depot's currency, at the day's rates, so its
            // value is had.
            assert!(
                text.contains("2022-06-30 price FONDS-B-THESAURIEREND  22.222222222222 EUR\n"),
                "{text}"
            );
            assert_eq!(text.matches("price DE0001234567").count(), 1, "{text}");

            // Beancount holds what the app does, on every day of a change.
            let days: Vec<String> = ["2020-01-10", "2021-01-10", "2021-03-01", "2022-01-10"]
                .map(String::from)
                .to_vec();
            let commodity = [
                ("Fonds A", "DE0001234567"),
                ("Fonds B (thesaurierend)", "FONDS-B-THESAURIEREND"),
            ];
            let mut beancount = lots(&app, &text, &days);
            beancount.sort();
            assert_eq!(beancount, holdings(&app, &days, &commodity).await);
            app.ledger.close().await.unwrap();
        }

        /// Books a trade of Minveo's import of Fonds A on the depot, its
        /// units from `units_from`, as Minveo's import does.
        async fn minveo(app: &App, day: &str, kind: &str, units: i64, amount: i64, from: &str) {
            let pool = app.ledger.pool();
            let txn: i64 = sqlx::query_scalar("INSERT INTO txn (date) VALUES (?) RETURNING id")
                .bind(day)
                .fetch_one(pool)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, currency, \
                                    units_from) \
                 SELECT ?, account.id, security.id, ?, ?, ?, 'EUR', ? FROM account, security \
                 WHERE account.name = 'DiBa Depot' AND security.name = 'Fonds A'",
            )
            .bind(txn)
            .bind(kind)
            .bind(units)
            .bind(amount)
            .bind(from)
            .execute(pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO depot_booking (importer, key, txn_id) VALUES ('minveo', 'test ' || ?1, ?1)",
            )
            .bind(txn)
            .execute(pool)
            .await
            .unwrap();
        }

        #[tokio::test]
        async fn the_money_of_a_month_of_minveos_that_does_not_add_up_waits_on_the_depot_for_its_units()
         {
            let app = app(&securities()).await;
            // March: 3 units more, for 50.00 paid less 20.00 received.
            minveo(&app, "2025-03-10", "buy", 0, 50_00, "unknown").await;
            minveo(&app, "2025-03-20", "sell", 0, -20_00, "unknown").await;
            minveo(&app, "2025-03-31", "add", 3 * UNIT, 0, "adjustment").await;
            // April: 5 units fewer, the rest of the second lot, for 80.00.
            minveo(&app, "2025-04-15", "sell", 0, -80_00, "unknown").await;
            minveo(&app, "2025-04-30", "remove", -5 * UNIT, 0, "adjustment").await;

            let text = checked(&app).await;

            // The money is on the depot until the month's units come.
            assert!(
                text.contains("2025-03-10 * \"\"\n  Aktiva:ING:DiBa-Depot  50.00 EUR\n"),
                "{text}"
            );
            assert!(
                text.contains(
                    "2025-03-31 * \"\"\n  \
                     Aktiva:ING:DiBa-Depot  3 DE0001234567 {{30.00 EUR, 2025-03-31, \"Los 3\"}}\n  \
                     Aktiva:ING:DiBa-Depot  -30.00 EUR\n"
                ),
                "{text}"
            );
            // 80.00 received for units that cost 100.00.
            assert!(
                text.contains(
                    "2025-04-30 * \"\"\n  \
                     Aktiva:ING:DiBa-Depot  -5 DE0001234567 {\"Los 2\"}\n  \
                     Einnahmen:Realisierte-Gewinne  20.00 EUR\n  \
                     Aktiva:ING:DiBa-Depot  80.00 EUR\n"
                ),
                "{text}"
            );

            let days: Vec<String> = ["2025-03-15", "2025-03-31", "2025-04-20", "2025-04-30"]
                .map(String::from)
                .to_vec();
            let commodity = [
                ("Fonds A", "DE0001234567"),
                ("Fonds B (thesaurierend)", "FONDS-B-THESAURIEREND"),
            ];
            let mut beancount = lots(&app, &text, &days);
            beancount.sort();
            assert_eq!(beancount, holdings(&app, &days, &commodity).await);
            app.ledger.close().await.unwrap();
        }

        /// Dates the giro account's leg of the trade of `txn_date` and
        /// `giro` on `leg_date`, as a statement books it on another day.
        async fn leg_on(app: &App, txn_date: &str, giro: i64, leg_date: &str) {
            let moved = sqlx::query(
                "UPDATE leg SET date = ? WHERE amount = ? \
                 AND txn_id IN (SELECT id FROM txn WHERE date = ?)",
            )
            .bind(leg_date)
            .bind(giro)
            .bind(txn_date)
            .execute(app.ledger.pool())
            .await
            .unwrap();
            assert_eq!(moved.rows_affected(), 1);
        }

        #[tokio::test]
        async fn a_trade_booked_on_the_giro_account_on_another_day_moves_its_units_on_the_trades_day()
         {
            let mut history = securities();
            history.transactions = vec![
                // Booked by the giro account three days later.
                traded(
                    "2020-01-10",
                    0,
                    TradeKind::Buy,
                    10 * UNIT,
                    (100_00, "EUR"),
                    -100_00,
                    &[],
                ),
                // Sold in part before that.
                traded(
                    "2020-01-11",
                    0,
                    TradeKind::Sell,
                    -5 * UNIT,
                    (-60_00, "EUR"),
                    60_00,
                    &[],
                ),
                // Two buys of one day, the second booked two days later.
                traded(
                    "2021-01-10",
                    0,
                    TradeKind::Buy,
                    UNIT,
                    (20_00, "EUR"),
                    -20_00,
                    &[],
                ),
                traded(
                    "2021-01-10",
                    0,
                    TradeKind::Buy,
                    UNIT,
                    (30_00, "EUR"),
                    -30_00,
                    &[],
                ),
            ];
            let app = app(&history).await;
            leg_on(&app, "2020-01-10", -100_00, "2020-01-13").await;
            leg_on(&app, "2021-01-10", -30_00, "2021-01-12").await;

            let text = checked(&app).await;

            // The money on the giro account on its day, the units on the
            // trade's, tied through the money in transit.
            assert!(text.contains("2020-01-13 * \"\" ^handel-"), "{text}");
            assert!(text.contains("  Aktiva:Unterwegs  100.00 EUR\n"), "{text}");
            assert!(!text.contains("  Ausgaben:Unkategorisiert  "), "{text}");
            let days: Vec<String> = [
                "2020-01-10",
                "2020-01-11",
                "2020-01-13",
                "2021-01-10",
                "2021-01-11",
                "2021-01-12",
            ]
            .map(String::from)
            .to_vec();
            let commodity = [("Fonds A", "DE0001234567")];
            let mut beancount = lots(&app, &text, &days);
            beancount.sort();
            assert_eq!(beancount, holdings(&app, &days, &commodity).await);
            // And no money left on the depot at the end of any of them.
            assert_eq!(depot_money(&app, &text, &days), vec!["0"; days.len()]);
            app.ledger.close().await.unwrap();
        }

        #[tokio::test]
        async fn a_trade_paid_in_another_currency_than_the_depots_balances_at_the_price_paid() {
            let mut history = securities();
            history.accounts[0].currency = "NOK".into();
            history.transactions = vec![traded(
                "2020-01-10",
                0,
                TradeKind::Buy,
                10 * UNIT,
                (90_00, "EUR"),
                -1_000_00,
                &[],
            )];
            let app = app(&history).await;

            let text = checked(&app).await;

            assert!(
                text.contains(
                    "  Aktiva:ING:Diba-Giro  -1000.00 NOK @@ 90.00 EUR\n  \
                     Aktiva:ING:DiBa-Depot  10 DE0001234567 {{90.00 EUR, 2020-01-10, \"Los 1\"}}\n"
                ),
                "{text}"
            );
            assert!(!text.contains("  Ausgaben:Unkategorisiert  "), "{text}");
            assert!(!text.contains("2020-01-10 ! "), "{text}");
            app.ledger.close().await.unwrap();
        }

        #[tokio::test]
        async fn a_loan_is_owed_a_closed_account_closed_and_an_open_transfer_in_transit() {
            let mut history = history(12_345_67);
            history.accounts.push(Account {
                loan: true,
                bank: Some("BHW Bausparkasse".into()),
                ..test_app::bhw()
            });
            history.accounts.push(Account {
                closed: true,
                ..test_app::account("Altes Sparkonto", "Altbank", None)
            });
            let old = history.accounts.len() - 1;
            history
                .transactions
                .push(booked("2010-05-01", old, 100_00, None));
            history
                .transactions
                .push(booked("2012-06-30", old, -100_00, None));
            let app = app(&history).await;
            upload_january(&app).await;
            test_app::upload(&app, &[("brief.pdf", &document_sample("bhw-letter"))]).await;

            let text = checked(&app).await;
            assert!(
                text.contains(" open Passiva:BHW-Bausparkasse:BHW-Dispo-maXX NOK\n"),
                "{text}"
            );
            assert!(
                text.contains("2010-05-01 open Aktiva:Altbank:Altes-Sparkonto NOK\n"),
                "{text}"
            );
            assert!(
                text.contains("2012-07-01 close Aktiva:Altbank:Altes-Sparkonto\n"),
                "{text}"
            );
            // A letter of a bank the owner only owes to.
            assert!(
                text.contains(" document Passiva:BHW-Bausparkasse \"archive/"),
                "{text}"
            );
            // Paid to BHW, whose statements are not imported yet.
            assert!(
                text.contains(
                    "  Aktiva:N26:N26-Konto  -450.00 EUR\n  Aktiva:Unterwegs  450.00 EUR\n"
                ),
                "{text}"
            );
            app.ledger.close().await.unwrap();
        }
    }
}
