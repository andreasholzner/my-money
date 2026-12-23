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
//! other's total price: no amount is converted. Securities are only money
//! paid and received, booked to the depot (US-69 adds holdings). The
//! closing balance of every reconciled statement is a balance assertion,
//! and each statement and bank document is attached to its account by its
//! path under [`ARCHIVE_FOLDER`], beside the file.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use my_money_types::{Kind, StatementImport};
use time::{Date, macros::format_description};

use crate::history::LAST_DAY;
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
/// (US-34).
const ACCEPTED: &str = "Eigenkapital:Abweichungen";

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

/// A category, under its German name.
#[derive(sqlx::FromRow)]
struct Category {
    id: i64,
    parent_id: Option<i64>,
    name_de: String,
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
}

/// A part of a transaction in a category, decided: not only proposed.
#[derive(sqlx::FromRow)]
struct SplitRow {
    txn_id: i64,
    category_id: i64,
    amount: i64,
    currency: String,
}

/// Money paid for a security or received for it, in a depot.
#[derive(sqlx::FromRow)]
struct TradeRow {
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

/// What the file is made of.
struct Data {
    accounts: Vec<Account>,
    categories: Vec<Category>,
    txns: Vec<Txn>,
    legs: Vec<LegRow>,
    splits: Vec<SplitRow>,
    trades: Vec<TradeRow>,
    statements: Vec<Statement>,
    documents: Vec<Attached>,
    /// The day the ledger was made: when an account nothing is booked on
    /// is opened, if nothing else is in the file.
    created: String,
}

/// What the file is made of, as the ledger holds it.
async fn read(ledger: &Ledger) -> anyhow::Result<Data> {
    let pool = ledger.pool();
    let accounts = sqlx::query_as(
        "SELECT id, name, currency, bank, closed, loan, depot FROM account ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    let categories = sqlx::query_as("SELECT id, parent_id, name_de FROM category ORDER BY id")
        .fetch_all(pool)
        .await?;
    let txns = sqlx::query_as(
        "SELECT txn.id, txn.date, payee.name AS payee \
         FROM txn LEFT JOIN payee ON payee.id = txn.payee_id ORDER BY txn.date, txn.id",
    )
    .fetch_all(pool)
    .await?;
    let legs = sqlx::query_as(&format!(
        "SELECT leg.txn_id, leg.account_id, leg.amount, coalesce(leg.date, txn.date) AS date, \
                leg.statement_text, {} AS open_transfer, leg.source = 'opening' AS opening \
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
        "SELECT txn_id, depot_id, amount, currency FROM trade \
         WHERE kind <> 'dividend' ORDER BY txn_id, id",
    )
    .fetch_all(pool)
    .await?;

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
        statements,
        documents,
        created: ledger.created_at().date().to_string(),
    })
}

/// One line of a transaction: `amount` minor units of `currency` on
/// `account`, with its total `price` in another currency, if any.
#[derive(Clone)]
struct Posting {
    account: String,
    amount: i64,
    currency: String,
    price: Option<(i64, String)>,
}

impl Posting {
    /// `amount` of `currency` on `account`, without a price.
    fn new(account: &str, amount: i64, currency: &str) -> Posting {
        Posting {
            account: account.into(),
            amount,
            currency: currency.into(),
            price: None,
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
    Open,
    Balance,
    Transaction,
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
            text += &format!(
                "  {}  {} {}",
                posting.account,
                decimal(posting.amount),
                posting.currency
            );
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
    for fixed in [UNCATEGORIZED, IN_TRANSIT, OPENING, ACCEPTED] {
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

    let mut file = File::default();
    transactions(data, &account_name, &category_name, &mut file)?;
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
    let mut opened: BTreeMap<String, Option<&str>> = BTreeMap::new();
    for account in &data.accounts {
        let currency = (!account.depot).then_some(account.currency.as_str());
        opened.insert(account_name[&account.id].clone(), currency);
    }
    for name in category_name.values().chain(file.used.keys()) {
        opened.entry(name.clone()).or_insert(None);
    }
    let closed: BTreeSet<&str> = data
        .accounts
        .iter()
        .filter(|account| account.closed)
        .map(|account| account_name[&account.id].as_str())
        .collect();
    for (name, currency) in &opened {
        let (open, last) = file
            .used
            .get(name)
            .cloned()
            .unwrap_or_else(|| (first_day.clone(), first_day.clone()));
        let currency = currency.map(|c| format!(" {c}")).unwrap_or_default();
        file.add(
            &open,
            Directive::Open,
            format!("{open} open {name}{currency}\n"),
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
    let parent: HashMap<i64, Option<i64>> = data
        .categories
        .iter()
        .map(|category| (category.id, category.parent_id))
        .collect();
    let top = |mut id: i64| {
        while let Some(Some(up)) = parent.get(&id) {
            id = *up;
        }
        id
    };
    let mut leaning: HashMap<i64, i64> = HashMap::new();
    for split in &data.splits {
        *leaning.entry(top(split.category_id)).or_default() += split.amount.signum();
    }
    let mut full: HashMap<i64, String> = HashMap::new();
    let mut children: BTreeMap<Option<i64>, Vec<&Category>> = BTreeMap::new();
    for category in &data.categories {
        children
            .entry(category.parent_id)
            .or_default()
            .push(category);
    }
    let mut todo: Vec<&Category> = children.get(&None).cloned().unwrap_or_default();
    todo.reverse();
    while let Some(category) = todo.pop() {
        let parent = match category.parent_id {
            Some(id) => full[&id].clone(),
            None if leaning.get(&category.id).copied().unwrap_or(0) > 0 => INCOME.into(),
            None => EXPENSES.into(),
        };
        full.insert(category.id, names.unique(&parent, &category.name_de));
        if let Some(under) = children.get(&Some(category.id)) {
            todo.extend(under.iter().rev());
        }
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
    file: &mut File,
) -> anyhow::Result<()> {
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
        for split in &splits {
            postings.push(Posting::new(
                &category_name[&split.category_id],
                -split.amount,
                &split.currency,
            ));
        }
        for trade in &trades {
            postings.push(Posting::new(
                &account_name[&trade.depot_id],
                trade.amount,
                &trade.currency,
            ));
        }
        postings.retain(|posting| posting.amount != 0);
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
        file.transaction(date, flagged, payee, &texts.join(" / "), None, &postings);
    }
    Ok(())
}

/// Balances `postings` that are in two currencies, the one's against the
/// other's, by giving the one posting in one of them the other's amount as
/// its total price: as a transfer between currencies carries the amount
/// each statement printed, converting nothing. The posting of money
/// coming in takes the price, if both are alone in their currency.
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
                .position(|posting| posting.currency == this.0)?;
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
        use crate::history::{Account, Category, History, Leg, Split, Transaction};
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
