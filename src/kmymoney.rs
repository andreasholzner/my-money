//! Reads a KMyMoney file (US-13): XML, usually gzipped, as KMyMoney saves
//! it. Only what the conversion needs: accounts, categories, payees,
//! securities, prices and transactions, as KMyMoney has them.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, anyhow, bail};

/// A KMyMoney file, read.
#[derive(Debug)]
pub struct File {
    /// Every account, category included, in the file's order.
    pub accounts: Vec<Account>,
    pub securities: Vec<Security>,
    pub prices: Vec<Price>,
    pub transactions: Vec<Transaction>,
}

#[derive(Debug)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub kind: AccountKind,
    /// A currency's code, or for a security's account the security's id.
    pub currency: String,
    pub parent: Option<String>,
    pub institution: Option<String>,
    pub closed: bool,
    /// KMyMoney's loan: money owed, such as the house loan.
    pub loan: bool,
    /// The account's number, and its IBAN.
    pub number: Option<String>,
    pub iban: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountKind {
    /// One of KMyMoney's five top accounts (assets, liabilities, income,
    /// expenses, equity).
    Top,
    /// An account with money: current, savings, cash, credit card, loan,
    /// asset or liability.
    Money,
    /// An investment account: a depot.
    Investment,
    /// A security's account in a depot.
    Stock,
    Income,
    Expense,
    Equity,
}

#[derive(Debug)]
pub struct Security {
    pub id: String,
    pub name: String,
    pub symbol: Option<String>,
    pub currency: String,
}

#[derive(Debug)]
pub struct Price {
    /// A security's id or a currency's code.
    pub from: String,
    pub to: String,
    pub date: String,
    pub price: Ratio,
}

#[derive(Debug)]
pub struct Transaction {
    pub id: String,
    pub date: String,
    /// The currency the transaction was made in: every split's value is in it.
    pub commodity: String,
    pub memo: String,
    pub splits: Vec<Split>,
}

#[derive(Debug)]
pub struct Split {
    pub account: String,
    /// The payee's name.
    pub payee: Option<String>,
    pub memo: String,
    pub action: String,
    /// In the transaction's currency.
    pub value: Ratio,
    /// In the account's currency, or units of its security.
    pub shares: Ratio,
}

/// An exact fraction, as KMyMoney writes amounts: `numerator/denominator`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ratio {
    pub numerator: i128,
    pub denominator: i128,
}

impl Ratio {
    fn parse(text: &str) -> anyhow::Result<Ratio> {
        let (numerator, denominator) = text.split_once('/').unwrap_or((text, "1"));
        let numerator: i128 = numerator.trim().parse()?;
        let denominator: i128 = denominator.trim().parse()?;
        if denominator == 0 {
            bail!("{text:?} divides by zero");
        }
        let (numerator, denominator) = if denominator < 0 {
            (-numerator, -denominator)
        } else {
            (numerator, denominator)
        };
        let divisor = gcd(numerator.abs(), denominator);
        Ok(Ratio {
            numerator: numerator / divisor,
            denominator: denominator / divisor,
        })
    }

    /// The fraction in whole `1/scale`ths, if it is exactly that.
    pub fn scaled(self, scale: i128) -> Option<i64> {
        let scaled = self.numerator.checked_mul(scale)?;
        if scaled % self.denominator != 0 {
            return None;
        }
        i64::try_from(scaled / self.denominator).ok()
    }
}

fn gcd(a: i128, b: i128) -> i128 {
    if b == 0 { a.max(1) } else { gcd(b, a % b) }
}

impl File {
    /// Reads the file at `path`, gzipped or not.
    pub fn read(path: &Path) -> anyhow::Result<File> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        File::parse(&bytes).with_context(|| format!("reading {}", path.display()))
    }

    pub fn parse(bytes: &[u8]) -> anyhow::Result<File> {
        let xml = if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut xml = String::new();
            flate2::read::GzDecoder::new(bytes).read_to_string(&mut xml)?;
            xml
        } else {
            String::from_utf8(bytes.to_vec())?
        };
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let document = roxmltree::Document::parse_with_options(&xml, options)?;
        let root = document.root_element();
        if root.tag_name().name() != "KMYMONEY-FILE" {
            bail!("not a KMyMoney file");
        }

        let institutions: HashMap<&str, &str> = elements(root, "INSTITUTIONS", "INSTITUTION")
            .map(|i| Ok((attribute(i, "id")?, attribute(i, "name")?)))
            .collect::<anyhow::Result<_>>()?;
        let payees: HashMap<&str, &str> = elements(root, "PAYEES", "PAYEE")
            .map(|p| Ok((attribute(p, "id")?, attribute(p, "name")?)))
            .collect::<anyhow::Result<_>>()?;

        let accounts = elements(root, "ACCOUNTS", "ACCOUNT")
            .map(|a| account(a, &institutions))
            .collect::<anyhow::Result<_>>()?;
        let securities = elements(root, "SECURITIES", "SECURITY")
            .map(|s| {
                Ok(Security {
                    id: attribute(s, "id")?.to_string(),
                    name: attribute(s, "name")?.to_string(),
                    symbol: non_empty(s.attribute("symbol")),
                    currency: attribute(s, "trading-currency")?.to_string(),
                })
            })
            .collect::<anyhow::Result<_>>()?;
        let mut prices = Vec::new();
        for pair in elements(root, "PRICES", "PRICEPAIR") {
            for price in pair.children().filter(|c| c.has_tag_name("PRICE")) {
                prices.push(Price {
                    from: attribute(pair, "from")?.to_string(),
                    to: attribute(pair, "to")?.to_string(),
                    date: attribute(price, "date")?.to_string(),
                    price: Ratio::parse(attribute(price, "price")?)?,
                });
            }
        }
        let transactions = elements(root, "TRANSACTIONS", "TRANSACTION")
            .map(|t| transaction(t, &payees))
            .collect::<anyhow::Result<_>>()?;
        Ok(File {
            accounts,
            securities,
            prices,
            transactions,
        })
    }
}

/// The `child` elements in the top-level `list` element.
fn elements<'a, 'input>(
    root: roxmltree::Node<'a, 'input>,
    list: &'static str,
    child: &'static str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> {
    root.children()
        .filter(move |c| c.has_tag_name(list))
        .flat_map(|l| l.children())
        .filter(move |c| c.has_tag_name(child))
}

fn attribute<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> anyhow::Result<&'a str> {
    node.attribute(name).ok_or_else(|| {
        anyhow!(
            "a {} {} has no {name}",
            node.tag_name().name(),
            node.attribute("id").unwrap_or("")
        )
    })
}

fn non_empty(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

fn account(node: roxmltree::Node, institutions: &HashMap<&str, &str>) -> anyhow::Result<Account> {
    let id = attribute(node, "id")?;
    let kind = if id.starts_with("AStd::") {
        AccountKind::Top
    } else {
        match attribute(node, "type")? {
            "1" | "2" | "3" | "4" | "5" | "6" | "8" | "9" | "10" | "11" | "14" => {
                AccountKind::Money
            }
            "7" => AccountKind::Investment,
            "15" => AccountKind::Stock,
            "12" => AccountKind::Income,
            "13" => AccountKind::Expense,
            "16" => AccountKind::Equity,
            other => bail!("the account {id} is of a type unknown here, {other}"),
        }
    };
    let pair = |key: &str| {
        node.descendants()
            .filter(|d| d.has_tag_name("PAIR"))
            .find(|p| p.attribute("key") == Some(key))
            .and_then(|p| p.attribute("value"))
    };
    let closed = pair("mm-closed") == Some("yes");
    let number = non_empty(node.attribute("number"));
    let iban = non_empty(pair("iban"));
    let institution = match non_empty(node.attribute("institution")) {
        None => None,
        Some(institution) => Some(
            institutions
                .get(institution.as_str())
                .ok_or_else(|| anyhow!("the account {id} is at an unknown bank, {institution}"))?
                .to_string(),
        ),
    };
    Ok(Account {
        id: id.to_string(),
        name: attribute(node, "name")?.to_string(),
        kind,
        currency: attribute(node, "currency")?.to_string(),
        parent: non_empty(node.attribute("parentaccount")),
        institution,
        closed,
        loan: !id.starts_with("AStd::") && attribute(node, "type")? == "5",
        number,
        iban,
    })
}

fn transaction(node: roxmltree::Node, payees: &HashMap<&str, &str>) -> anyhow::Result<Transaction> {
    let id = attribute(node, "id")?;
    let splits = node
        .descendants()
        .filter(|d| d.has_tag_name("SPLIT"))
        .map(|s| {
            let payee = match non_empty(s.attribute("payee")) {
                None => None,
                Some(payee) => Some(
                    payees
                        .get(payee.as_str())
                        .ok_or_else(|| anyhow!("the transaction {id} has an unknown payee"))?
                        .to_string(),
                ),
            };
            Ok(Split {
                account: attribute(s, "account")?.to_string(),
                payee,
                memo: s.attribute("memo").unwrap_or("").trim().to_string(),
                action: s.attribute("action").unwrap_or("").to_string(),
                value: Ratio::parse(attribute(s, "value")?)
                    .with_context(|| format!("in the transaction {id}"))?,
                shares: Ratio::parse(attribute(s, "shares")?)
                    .with_context(|| format!("in the transaction {id}"))?,
            })
        })
        .collect::<anyhow::Result<_>>()?;
    Ok(Transaction {
        id: id.to_string(),
        date: attribute(node, "postdate")?.to_string(),
        commodity: attribute(node, "commodity")?.to_string(),
        memo: node.attribute("memo").unwrap_or("").trim().to_string(),
        splits,
    })
}
