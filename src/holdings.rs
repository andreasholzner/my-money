//! Holdings with their cost basis, worked out first in, first out (US-57):
//! each security in each depot apart, as German tax matches lots per depot.
//! A buy or an addition opens a lot of its units at the money paid with
//! its charges; a sale or a removal takes its units from the oldest lots
//! first, and realizes the money received, less its charges, minus the
//! cost of the units taken. Units added without a value cost nothing,
//! those removed without one bring nothing; both are marked as worked out.
//! A move of units that is no trade, as DNB's to its nominee account in
//! March 2025, is not booked, so the lots stay as they are.
//!
//! In a month of Minveo's that does not add up (US-82), a security's trades
//! without units and the month's correction of its units count as one:
//! the money paid less the money received is the cost of the units added,
//! or where units were removed or none added, a gain realized that month.
//!
//! Cost and gains are in the depot's currency, that of its cash account.
//! Worked out when asked for, from the trades.

use std::collections::BTreeMap;

use crate::import::depot_booking::BOOKED;
use crate::ledger::Ledger;
use crate::trade::UnitsFrom;

/// The category KMyMoney books a sale's charges in, the bank's fees, apart
/// from the taxes withheld.
const FEES: &str = "Bankgebühren";

/// One change to a security's units in a depot, in the order they
/// happened.
#[derive(Debug, Clone, PartialEq)]
struct Change {
    /// `YYYY-MM-DD`.
    day: String,
    /// Millionths of a unit: positive for units added, negative for units
    /// taken out.
    units: i64,
    /// Minor units of the depot's currency: the money paid for it with its
    /// charges, or, negative, the money received less its charges.
    money: i64,
    /// Whether its money was worked out rather than printed: units added or
    /// removed without a value, or a month of Minveo's that does not add
    /// up.
    worked_out: bool,
    /// The trade it is, if one alone.
    trade: Option<i64>,
}

/// What a depot holds of one security after its changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Position {
    /// The lots still held, oldest first.
    pub lots: Vec<Lot>,
    /// The gains and losses realized, in order.
    pub realized: Vec<Realized>,
    /// The units taken out beyond those held, which no lot paid for.
    pub oversold: i64,
}

/// Units bought, or added, together, and what is left of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Lot {
    /// The day it came in, `YYYY-MM-DD`.
    pub day: String,
    /// Millionths of a unit, those left.
    pub units: i64,
    /// Minor units of the depot's currency: the cost of the units left.
    pub cost: i64,
    /// Whether its cost was worked out ([`Change::worked_out`]).
    pub worked_out: bool,
}

/// A gain realized by taking units out: the money received less the
/// cost of the units taken; negative for a loss.
#[derive(Debug, Clone, PartialEq)]
pub struct Realized {
    /// `YYYY-MM-DD`.
    pub day: String,
    /// Minor units of the depot's currency.
    pub gain: i64,
    /// Whether its money was worked out ([`Change::worked_out`]).
    pub worked_out: bool,
    /// The trade that realized it, if one alone ([`Change::trade`]).
    pub trade: Option<i64>,
}

/// What `changes` leave a depot holding of one security, first in, first
/// out.
#[cfg(test)]
fn fifo(changes: &[Change]) -> Position {
    let mut position = Position::default();
    for change in changes {
        position.apply(change);
    }
    position
}

impl Position {
    /// Books `change`, the next one in order: units added open a lot,
    /// units taken out come from the oldest lots first.
    fn apply(&mut self, change: &Change) {
        if change.units > 0 {
            self.lots.push(Lot {
                day: change.day.clone(),
                units: change.units,
                cost: change.money,
                worked_out: change.worked_out,
            });
            return;
        }
        let cost = self.take(-change.units);
        self.realized.push(Realized {
            day: change.day.clone(),
            gain: -change.money - cost,
            worked_out: change.worked_out,
            trade: change.trade,
        });
    }

    /// Takes `units` from the oldest lots first: the cost of those taken.
    /// A lot taken in part keeps the rest of its cost, so no cost is lost
    /// to rounding.
    fn take(&mut self, mut units: i64) -> i64 {
        let mut cost = 0;
        while units > 0 {
            let Some(lot) = self.lots.first_mut() else {
                break;
            };
            if lot.units <= units {
                units -= lot.units;
                cost += lot.cost;
                self.lots.remove(0);
            } else {
                let part =
                    (i128::from(lot.cost) * i128::from(units) / i128::from(lot.units)) as i64;
                lot.units -= units;
                lot.cost -= part;
                cost += part;
                units = 0;
            }
        }
        self.oversold += units;
        cost
    }
}

/// What a depot holds of a security on a day, and the gains realized on
/// it so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Holding {
    pub held: Held,
    pub position: Position,
}

/// Each security of each depot as it stands at the end of `day`, by
/// depot and security name: as the [`timeline`] has it on the last day
/// of its trades on or before `day`. On a day within a month of Minveo's
/// that does not add up, its trades without units so far count without
/// the month's correction, which comes at its end.
pub async fn on(ledger: &Ledger, day: &str) -> anyhow::Result<Vec<Holding>> {
    Ok(timeline(ledger)
        .await?
        .into_iter()
        .filter_map(|(held, days)| {
            let last = days.into_iter().take_while(|of| *of.day <= *day).last()?;
            Some(Holding {
                held,
                position: last.position,
            })
        })
        .collect())
}

/// A security a depot held at some time.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub depot_id: i64,
    /// The depot's name.
    pub depot: String,
    pub security_id: i64,
    /// The security's name.
    pub security: String,
    /// The currency of its changes' money: the depot's.
    pub currency: String,
}

/// What a depot holds of a security at the end of a day one of its trades
/// is on.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    /// `YYYY-MM-DD`.
    pub day: String,
    /// What the depot holds of it then, and the gains realized so far.
    pub position: Position,
    /// The trades of the security on the depot that day, by id, each
    /// with its money as the holdings count it and its charges.
    pub trades: Vec<CountedTrade>,
    /// Whether a month of Minveo's that does not add up (US-82) is under
    /// way at the end of the day, some of its trades still to come: its
    /// trades so far count as one, and its money as gained or lost until
    /// its units come.
    pub month_open: bool,
}

/// A trade with its money as the holdings count it ([`Change::money`]),
/// and the charges that money includes.
#[derive(Debug, Clone, PartialEq)]
pub struct CountedTrade {
    pub trade: i64,
    /// Minor units of the depot's currency.
    pub money: i64,
    /// The ids of the splits beside the trade whose money is in its own,
    /// so they are not spending as well.
    pub charges: Vec<i64>,
}

/// Each security of each depot, by depot and security name, as it stands
/// at the end of each day one of its trades is on, in order: one walk over
/// its trades, first in, first out.
pub async fn timeline(ledger: &Ledger) -> anyhow::Result<Vec<(Held, Vec<Day>)>> {
    let (traded, splits, statements) = read(ledger).await?;
    let mut of_txn: BTreeMap<i64, Vec<&Split>> = BTreeMap::new();
    for split in &splits {
        of_txn.entry(split.txn_id).or_default().push(split);
    }
    Ok(of_each(&traded)
        .map(|of_one| {
            let of_depot: Vec<&Statement> = statements
                .iter()
                .filter(|statement| statement.depot == of_one[0].depot_id)
                .collect();
            let mut by_day: BTreeMap<&str, Vec<&Traded>> = BTreeMap::new();
            for trade in of_one {
                by_day.entry(&trade.day).or_default().push(trade);
            }
            // Each month that does not add up, from its first trade's day to
            // its last's.
            let mut spans: BTreeMap<String, (&str, &str)> = BTreeMap::new();
            for trade in of_one.iter().filter(|trade| trade.merged()) {
                let day = trade.day.as_str();
                let span = spans.entry(trade.month(&of_depot)).or_insert((day, day));
                span.0 = span.0.min(day);
                span.1 = span.1.max(day);
            }
            let mut walk = Walk::default();
            let days = by_day
                .into_iter()
                .map(|(day, mut trades)| {
                    trades.sort_by_key(|trade| trade.id);
                    let no_splits = Vec::new();
                    let counted: Vec<(&Traded, CountedTrade)> = trades
                        .iter()
                        .map(|&trade| {
                            let splits = of_txn.get(&trade.txn_id).unwrap_or(&no_splits);
                            (trade, trade.counted(splits))
                        })
                        .collect();
                    walk.day(&counted, &of_depot);
                    Day {
                        day: day.to_owned(),
                        position: walk.position.clone(),
                        trades: counted.into_iter().map(|(_, counted)| counted).collect(),
                        month_open: spans
                            .values()
                            .any(|&(first, last)| first <= day && day < last),
                    }
                })
                .collect();
            (held(of_one), days)
        })
        .collect())
}

/// The walk over one security's trades in one depot, a day at a time: the
/// changes booked so far, in order, and what they leave. In a month of
/// Minveo's that does not add up (US-82), its trades without units and
/// its correction count as one change, booked on the day of its last trade
/// so far: a day with another of them takes the month's change back out,
/// with what was booked after it, and books them again.
#[derive(Default)]
struct Walk {
    /// Each change booked, in order: the month it is of, if one that does
    /// not add up, with the position before it.
    booked: Vec<(Change, Option<(String, Position)>)>,
    position: Position,
    /// Each month that does not add up so far: the change it makes, and
    /// its last trade's id, which orders it among its day's.
    months: BTreeMap<String, (Change, i64)>,
}

impl Walk {
    /// Books `trades`, those of the next day, each with its money as
    /// counted, in the order they were booked; of a depot whose cash
    /// account has `statements`.
    fn day(&mut self, trades: &[(&Traded, CountedTrade)], statements: &[&Statement]) {
        let mut today: Vec<(i64, Change, Option<String>)> = Vec::new();
        let mut touched: Vec<String> = Vec::new();
        for (trade, counted) in trades {
            let change = trade.change(counted.money);
            if !trade.merged() {
                today.push((trade.id, change, None));
                continue;
            }
            let month = trade.month(statements);
            let (merged, id) = self.months.entry(month.clone()).or_insert_with(|| {
                (
                    Change {
                        units: 0,
                        money: 0,
                        worked_out: true,
                        trade: None,
                        ..change.clone()
                    },
                    trade.id,
                )
            });
            *id = (*id).max(trade.id);
            merged.day = merged.day.clone().max(change.day);
            merged.units += change.units;
            merged.money += change.money;
            if !touched.contains(&month) {
                touched.push(month);
            }
        }
        // The months booked before, taken back out with what came after.
        let again = match self.booked.iter().position(|(_, month)| {
            month
                .as_ref()
                .is_some_and(|(month, _)| touched.contains(month))
        }) {
            Some(at) => {
                let after = self.booked.split_off(at);
                self.position = after[0]
                    .1
                    .as_ref()
                    .map(|(_, before)| before.clone())
                    .unwrap_or_default();
                after
                    .into_iter()
                    .filter(|(_, month)| {
                        !month
                            .as_ref()
                            .is_some_and(|(month, _)| touched.contains(month))
                    })
                    .map(|(change, month)| (change, month.map(|(month, _)| month)))
                    .collect()
            }
            None => Vec::new(),
        };
        for month in touched {
            let (change, id) = self.months[&month].clone();
            today.push((id, change, Some(month)));
        }
        today.sort_by_key(|(id, change, _)| (change.units < 0, *id));
        for (change, month) in again
            .into_iter()
            .chain(today.into_iter().map(|(_, change, month)| (change, month)))
        {
            let month = month.map(|month| (month, self.position.clone()));
            self.position.apply(&change);
            self.booked.push((change, month));
        }
    }
}

/// Every trade moving units, by depot and security name; the splits of
/// their transactions; and the statements of the depots' cash accounts.
async fn read(ledger: &Ledger) -> anyhow::Result<(Vec<Traded>, Vec<Split>, Vec<Statement>)> {
    let traded: Vec<Traded> = sqlx::query_as(&format!(
        "SELECT trade.id, txn.id AS txn_id, txn.date AS day, depot.id AS depot_id, \
                depot.name AS depot, depot.currency AS depot_currency, \
                security.id AS security_id, security.name AS security, trade.kind, trade.units, trade.amount, \
                trade.currency, trade.units_from, NOT {BOOKED} AS history, \
                (SELECT sum(leg.amount) FROM leg JOIN account ON account.id = leg.account_id \
                 WHERE leg.txn_id = txn.id AND account.currency = depot.currency) AS legs, \
                (SELECT max(leg.value_date) FROM leg WHERE leg.txn_id = txn.id) AS value_date, \
                (SELECT count(*) FROM trade AS other \
                 WHERE other.txn_id = txn.id AND other.kind <> 'dividend') AS trades \
         FROM trade JOIN txn ON txn.id = trade.txn_id \
         JOIN account AS depot ON depot.id = trade.depot_id \
         JOIN security ON security.id = trade.security_id \
         WHERE trade.kind <> 'dividend' \
         ORDER BY depot.name, depot.id, security.name, security.id",
    ))
    .fetch_all(ledger.pool())
    .await?;
    let splits: Vec<Split> = sqlx::query_as(
        "SELECT split.id, split.txn_id, split.amount, split.currency, \
                category.name_de = ? AS fee \
         FROM split JOIN category ON category.id = split.category_id \
         WHERE split.txn_id IN (SELECT txn_id FROM trade WHERE kind <> 'dividend') \
         ORDER BY split.txn_id, split.id",
    )
    .bind(FEES)
    .fetch_all(ledger.pool())
    .await?;
    let statements: Vec<Statement> = sqlx::query_as(
        "SELECT depot.id AS depot, document.id AS document, document.period_end AS end \
         FROM account AS depot \
         JOIN statement_import ON statement_import.account_id = depot.cash_account_id \
         JOIN document ON document.id = statement_import.document_id \
         WHERE depot.depot AND document.period_end IS NOT NULL",
    )
    .fetch_all(ledger.pool())
    .await?;
    Ok((traded, splits, statements))
}

/// `traded`, of each security of each depot apart.
fn of_each(traded: &[Traded]) -> impl Iterator<Item = &[Traded]> {
    traded.chunk_by(|a, b| (a.depot_id, a.security_id) == (b.depot_id, b.security_id))
}

/// The security and depot of `of_one`, trades of one security in one
/// depot.
fn held(of_one: &[Traded]) -> Held {
    let first = &of_one[0];
    Held {
        depot_id: first.depot_id,
        depot: first.depot.clone(),
        security_id: first.security_id,
        security: first.security.clone(),
        currency: first.depot_currency.clone(),
    }
}

/// A trade as the holdings need it: with the money on accounts in the
/// depot's currency of its transaction, and how many trades moving units
/// the transaction has.
#[derive(sqlx::FromRow)]
struct Traded {
    id: i64,
    txn_id: i64,
    day: String,
    depot_id: i64,
    depot: String,
    depot_currency: String,
    security_id: i64,
    security: String,
    kind: String,
    units: i64,
    amount: i64,
    currency: String,
    units_from: UnitsFrom,
    /// KMyMoney's: no depot import booked it.
    history: bool,
    legs: Option<i64>,
    value_date: Option<String>,
    trades: i64,
}

/// A split of a trade's transaction.
#[derive(sqlx::FromRow)]
struct Split {
    id: i64,
    txn_id: i64,
    amount: i64,
    currency: String,
    /// In the category of the bank's fees.
    fee: bool,
}

/// A statement of a depot's cash account: the end of its period.
#[derive(sqlx::FromRow)]
struct Statement {
    depot: i64,
    document: i64,
    end: String,
}

impl Traded {
    /// Whether it counts as one with the other trades of its month, a
    /// month of Minveo's that does not add up: a trade without units, or
    /// the month's correction (US-82).
    fn merged(&self) -> bool {
        matches!(self.units_from, UnitsFrom::Unknown | UnitsFrom::Adjustment)
    }

    /// The month of Minveo's that does not add up that it is of, if it is
    /// a trade without units or a correction (US-82), as Minveo's import
    /// counts it: the first statement ending on or after its value day,
    /// which for a correction is its own day, the statement's end or, after
    /// a statement missing, the day before the next one starts. Else its
    /// calendar month.
    fn month(&self, statements: &[&Statement]) -> String {
        let day = self.value_date.as_deref().unwrap_or(&self.day);
        statements
            .iter()
            .filter(|statement| statement.end.as_str() >= day)
            .min_by(|a, b| a.end.cmp(&b.end))
            .map_or_else(
                || day[..7].to_string(),
                |statement| format!("statement {}", statement.document),
            )
    }

    /// Its money and the charges in it, of `splits`, those of its
    /// transaction. A trade read from a document has its money with the
    /// charges in it. KMyMoney's books a buy's charges as spending beside
    /// its value; where its value is in another currency than the depot's,
    /// a trade's money is that on the account that paid or received it, in
    /// the depot's, every split in it. A sale whose money reached an
    /// account brings its value less the bank's fees booked beside it, the
    /// taxes withheld aside; one whose money reached none paid the fee
    /// booked beside it, as UniGlobal's yearly fee, and brings its value.
    fn counted(&self, splits: &[&Split]) -> CountedTrade {
        let charges = |counts: &dyn Fn(&Split) -> bool| -> Vec<&Split> {
            splits
                .iter()
                .copied()
                .filter(|split| counts(split))
                .collect()
        };
        let spent = |split: &Split| split.amount < 0 && split.currency == self.currency;
        let (money, charges) = match (self.history, self.units > 0) {
            (true, _) if self.currency != self.depot_currency => match self.legs {
                Some(legs) => (-legs, charges(&|_| true)),
                None => (self.amount, Vec::new()),
            },
            (true, true) if self.trades == 1 => {
                let charges = charges(&spent);
                (
                    self.amount - charges.iter().map(|split| split.amount).sum::<i64>(),
                    charges,
                )
            }
            (true, false) if self.trades == 1 && self.legs.is_some_and(|legs| legs != 0) => {
                let charges = charges(&|split| split.fee && spent(split));
                (
                    self.amount - charges.iter().map(|split| split.amount).sum::<i64>(),
                    charges,
                )
            }
            _ => (self.amount, Vec::new()),
        };
        CountedTrade {
            trade: self.id,
            money,
            charges: charges.iter().map(|split| split.id).collect(),
        }
    }

    /// The change it makes, of `money` as counted.
    fn change(&self, money: i64) -> Change {
        Change {
            day: self.day.clone(),
            units: self.units,
            money,
            worked_out: matches!(self.kind.as_str(), "add" | "remove"),
            trade: Some(self.id),
        }
    }
}

impl Position {
    /// The units held.
    pub fn units(&self) -> i64 {
        self.lots.iter().map(|lot| lot.units).sum()
    }

    /// The cost of the units held.
    pub fn cost(&self) -> i64 {
        self.lots.iter().map(|lot| lot.cost).sum()
    }

    /// The gains realized, less the losses.
    pub fn gains(&self) -> i64 {
        self.realized.iter().map(|realized| realized.gain).sum()
    }
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)] // amounts as units and hundredths, units in millionths
mod tests {
    use super::*;

    const UNIT: i64 = 1_000_000;

    fn change(day: &str, units: i64, money: i64) -> Change {
        Change {
            day: day.to_string(),
            units,
            money,
            worked_out: false,
            trade: None,
        }
    }

    fn worked_out(day: &str, units: i64, money: i64) -> Change {
        Change {
            worked_out: true,
            ..change(day, units, money)
        }
    }

    #[test]
    fn a_sale_takes_its_units_from_the_oldest_lot_first() {
        let position = fifo(&[
            change("2020-01-10", 10 * UNIT, 100_00),
            change("2021-01-10", 10 * UNIT, 200_00),
            change("2022-01-10", -15 * UNIT, -450_00),
        ]);

        assert_eq!(
            position.lots,
            vec![Lot {
                day: "2021-01-10".to_string(),
                units: 5 * UNIT,
                cost: 100_00,
                worked_out: false,
            }]
        );
        assert_eq!(
            position.realized,
            vec![Realized {
                day: "2022-01-10".to_string(),
                gain: 450_00 - 100_00 - 100_00,
                worked_out: false,
                trade: None,
            }]
        );
    }

    #[test]
    fn units_added_without_a_value_cost_nothing_and_those_removed_without_one_bring_nothing() {
        let position = fifo(&[
            change("2020-01-10", 10 * UNIT, 100_00),
            worked_out("2020-06-30", 2 * UNIT, 0),
            worked_out("2021-06-30", -11 * UNIT, 0),
        ]);

        assert_eq!(
            position.lots,
            vec![Lot {
                day: "2020-06-30".to_string(),
                units: UNIT,
                cost: 0,
                worked_out: true,
            }]
        );
        assert_eq!(
            position.realized,
            vec![Realized {
                day: "2021-06-30".to_string(),
                gain: -100_00,
                worked_out: true,
                trade: None,
            }]
        );
    }

    #[test]
    fn units_taken_beyond_those_held_are_counted_as_oversold() {
        let position = fifo(&[
            change("2020-01-10", 10 * UNIT, 100_00),
            change("2021-01-10", -12 * UNIT, -150_00),
        ]);

        assert_eq!(position.lots, vec![]);
        assert_eq!(position.realized[0].gain, 50_00);
        assert_eq!(position.oversold, 2 * UNIT);
    }
}

#[cfg(test)]
#[allow(clippy::inconsistent_digit_grouping)] // amounts as units and hundredths, units in millionths
mod from_the_ledger {
    use super::*;
    use crate::history::{
        Account, Category, History, Leg, Security, Split, Trade, TradeKind, Transaction,
    };

    const UNIT: i64 = 1_000_000;
    // The positions in the history's lists.
    const GIRO: usize = 0;
    const DEPOT: usize = 1;
    const LOAD: usize = 0;
    const TAX: usize = 1;
    const FEES: usize = 2;
    const FUND_EUR: usize = 0;
    const FUND_USD: usize = 1;

    fn account(name: &str, depot: bool) -> Account {
        Account {
            name: name.into(),
            currency: "EUR".into(),
            bank: Some("ING".into()),
            closed: false,
            depot,
            loan: false,
            number: None,
            iban: None,
        }
    }

    fn category(name: &str) -> Category {
        Category {
            name_de: name.into(),
            name_no: name.into(),
            parent: None,
        }
    }

    fn security(name: &str, currency: &str) -> Security {
        Security {
            name: name.into(),
            symbol: None,
            currency: currency.into(),
        }
    }

    /// A trade of KMyMoney's: its value, the money on the giro account and
    /// the spending booked with it.
    fn traded(
        date: &str,
        security: usize,
        kind: TradeKind,
        units: i64,
        (amount, currency): (i64, &str),
        giro: i64,
        spending: &[(usize, i64)],
    ) -> Transaction {
        Transaction {
            date: date.into(),
            payee: None,
            legs: vec![Leg {
                account: GIRO,
                amount: giro,
                statement_text: None,
            }],
            splits: spending
                .iter()
                .map(|&(category, amount)| Split {
                    category,
                    amount,
                    currency: currency.into(),
                })
                .collect(),
            trades: vec![Trade {
                depot: DEPOT,
                security,
                kind,
                units,
                amount,
                currency: currency.into(),
            }],
            opening: false,
        }
    }

    fn history() -> History {
        History {
            accounts: vec![account("Diba Giro", false), account("DiBa Depot", true)],
            categories: vec![
                category("Ausgabeaufschlag"),
                category("Abgeltungssteuer"),
                category("Bankgebühren"),
            ],
            securities: vec![security("Fonds A", "EUR"), security("Fonds B", "USD")],
            prices: vec![],
            transactions: vec![
                traded(
                    "2020-01-10",
                    FUND_EUR,
                    TradeKind::Buy,
                    10 * UNIT,
                    (100_00, "EUR"),
                    -105_00,
                    &[(LOAD, -5_00)],
                ),
                traded(
                    "2021-01-10",
                    FUND_USD,
                    TradeKind::Buy,
                    5 * UNIT,
                    (120_00, "USD"),
                    -100_00,
                    &[(LOAD, -3_00)],
                ),
                traded(
                    "2022-01-10",
                    FUND_EUR,
                    TradeKind::Sell,
                    -4 * UNIT,
                    (-60_00, "EUR"),
                    45_10,
                    &[(TAX, -10_00), (FEES, -4_90)],
                ),
            ],
        }
    }

    /// Each holding as (security, units, cost, realized).
    fn figures(holdings: &[Holding]) -> Vec<(&str, i64, i64, i64)> {
        holdings
            .iter()
            .map(|holding| {
                assert_eq!(holding.held.depot, "DiBa Depot");
                assert_eq!(holding.held.currency, "EUR");
                (
                    holding.held.security.as_str(),
                    holding.position.units(),
                    holding.position.cost(),
                    holding.position.gains(),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn the_historys_buys_cost_their_money_with_charges_in_the_depots_currency() {
        let app = crate::test_app::app(&history()).await;

        let holdings = on(&app.ledger, "2021-12-31").await.unwrap();

        assert_eq!(
            figures(&holdings),
            vec![
                ("Fonds A", 10 * UNIT, 105_00, 0),
                ("Fonds B", 5 * UNIT, 100_00, 0)
            ]
        );
    }

    #[tokio::test]
    async fn a_sale_of_the_history_realizes_its_value_less_its_fees_and_the_cost_of_its_units_taxes_aside()
     {
        let app = crate::test_app::app(&history()).await;

        let holdings = on(&app.ledger, "2022-12-31").await.unwrap();

        assert_eq!(
            figures(&holdings),
            vec![
                ("Fonds A", 6 * UNIT, 63_00, 60_00 - 4_90 - 42_00),
                ("Fonds B", 5 * UNIT, 100_00, 0)
            ]
        );
    }

    #[tokio::test]
    async fn units_of_the_history_sold_to_pay_a_fee_bring_the_fee() {
        let mut history = history();
        // No money reaches an account: the sale pays the depot's fee.
        history.transactions.push(traded(
            "2023-12-24",
            FUND_EUR,
            TradeKind::Sell,
            -UNIT,
            (-9_00, "EUR"),
            0,
            &[(FEES, -9_00)],
        ));
        let app = crate::test_app::app(&history).await;

        let holdings = on(&app.ledger, "2023-12-31").await.unwrap();

        assert_eq!(
            figures(&holdings)[0],
            (
                "Fonds A",
                5 * UNIT,
                52_50,
                60_00 - 4_90 - 42_00 + 9_00 - 10_50
            )
        );
    }

    #[tokio::test]
    async fn a_sale_of_the_history_in_another_currency_brings_the_money_its_account_received() {
        let mut history = history();
        history.transactions.push(traded(
            "2023-01-10",
            FUND_USD,
            TradeKind::Sell,
            -5 * UNIT,
            (-130_00, "USD"),
            110_00,
            &[],
        ));
        let app = crate::test_app::app(&history).await;

        let holdings = on(&app.ledger, "2023-12-31").await.unwrap();

        assert_eq!(figures(&holdings)[1], ("Fonds B", 0, 0, 110_00 - 100_00));
    }

    /// The id of the split of category `name` beside the trade of `day`.
    async fn split(app: &crate::test_app::App, day: &str, name: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT split.id FROM split JOIN txn ON txn.id = split.txn_id \
             JOIN category ON category.id = split.category_id \
             WHERE txn.date = ? AND category.name_de = ?",
        )
        .bind(day)
        .bind(name)
        .fetch_one(app.ledger.pool())
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn each_trade_names_the_charges_its_money_counts() {
        let mut history = history();
        // A buy with another in its transaction counts none.
        let mut two = traded(
            "2023-02-01",
            FUND_EUR,
            TradeKind::Buy,
            UNIT,
            (10_00, "EUR"),
            -21_00,
            &[(LOAD, -1_00)],
        );
        let other = two.trades[0].clone();
        two.trades.push(other);
        history.transactions.push(two);
        let app = crate::test_app::app(&history).await;

        let timeline = timeline(&app.ledger).await.unwrap();

        let charges: Vec<(&str, Vec<i64>)> = timeline
            .iter()
            .flat_map(|(_, days)| days)
            .flat_map(|day| day.trades.iter().map(|counted| (day.day.as_str(), counted)))
            .map(|(day, counted)| (day, counted.charges.clone()))
            .collect();
        assert_eq!(
            charges,
            vec![
                // The buy: its load.
                (
                    "2020-01-10",
                    vec![split(&app, "2020-01-10", "Ausgabeaufschlag").await]
                ),
                // The sale: its fees, not its taxes.
                (
                    "2022-01-10",
                    vec![split(&app, "2022-01-10", "Bankgebühren").await]
                ),
                ("2023-02-01", vec![]),
                ("2023-02-01", vec![]),
                // In another currency: the money its account paid holds
                // every split.
                (
                    "2021-01-10",
                    vec![split(&app, "2021-01-10", "Ausgabeaufschlag").await]
                ),
            ]
        );
    }

    /// Books a trade of Minveo's import on the depot, its units from
    /// `units_from`.
    async fn minveo(
        app: &crate::test_app::App,
        day: &str,
        kind: &str,
        units: i64,
        amount: i64,
        from: &str,
    ) {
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
    async fn a_month_that_does_not_add_up_counts_its_trades_without_units_and_its_correction_as_one()
     {
        let app = crate::test_app::app(&History {
            transactions: vec![],
            ..history()
        })
        .await;
        minveo(&app, "2025-01-10", "buy", 10 * UNIT, 100_00, "printed").await;
        // March: units added.
        minveo(&app, "2025-03-10", "buy", 0, 50_00, "unknown").await;
        minveo(&app, "2025-03-20", "sell", 0, -20_00, "unknown").await;
        minveo(&app, "2025-03-31", "add", 3 * UNIT, 0, "adjustment").await;
        // April: units removed.
        minveo(&app, "2025-04-15", "sell", 0, -80_00, "unknown").await;
        minveo(&app, "2025-04-30", "remove", -5 * UNIT, 0, "adjustment").await;

        let march = on(&app.ledger, "2025-03-31").await.unwrap();
        let april = on(&app.ledger, "2025-04-30").await.unwrap();

        assert_eq!(
            march[0].position.lots[1],
            Lot {
                day: "2025-03-31".to_string(),
                units: 3 * UNIT,
                cost: 50_00 - 20_00,
                worked_out: true,
            }
        );
        assert_eq!(march[0].position.gains(), 0);
        assert_eq!(
            figures(&april),
            vec![("Fonds A", 8 * UNIT, 50_00 + 30_00, 80_00 - 50_00)]
        );
        assert_eq!(
            april[0].position.realized,
            vec![Realized {
                day: "2025-04-30".to_string(),
                gain: 80_00 - 50_00,
                worked_out: true,
                trade: None,
            }]
        );
    }

    /// Imports a statement of `start` to `end` of the depot's cash account,
    /// Diba Giro, as Minveo's import does.
    async fn statement(app: &crate::test_app::App, start: &str, end: &str) {
        let pool = app.ledger.pool();
        let document: i64 = sqlx::query_scalar(
            "INSERT INTO document (path, sha256, uploaded_name, uploaded_at, period_start, \
                                   period_end) \
             VALUES (?, ?, 'a.pdf', '2025-12-01', ?, ?) RETURNING id",
        )
        .bind(format!("{end}.pdf"))
        .bind(end.as_bytes())
        .bind(start)
        .bind(end)
        .fetch_one(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO statement_import (document_id, account_id, importer, currency, opening, \
                                           closing) \
             SELECT ?, id, 'minveo-1', 'EUR', 0, 0 FROM account WHERE name = 'Diba Giro'",
        )
        .bind(document)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE account SET cash_account_id = (SELECT id FROM account WHERE name = 'Diba Giro') \
             WHERE name = 'DiBa Depot'",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn after_a_missing_statement_the_correction_at_the_end_of_the_missing_month_is_the_next_ones()
     {
        let app = crate::test_app::app(&History {
            transactions: vec![],
            ..history()
        })
        .await;
        statement(&app, "2025-04-01", "2025-04-30").await;
        // May's statement is missing: June's correction is made at its end.
        statement(&app, "2025-06-01", "2025-06-30").await;
        minveo(&app, "2025-04-10", "buy", 10 * UNIT, 100_00, "printed").await;
        minveo(&app, "2025-05-31", "add", 2 * UNIT, 0, "adjustment").await;
        minveo(&app, "2025-06-10", "buy", 0, 40_00, "unknown").await;

        let june = on(&app.ledger, "2025-06-30").await.unwrap();

        assert_eq!(figures(&june), vec![("Fonds A", 12 * UNIT, 140_00, 0)]);
    }

    #[tokio::test]
    async fn day_by_day_each_security_is_as_it_stands_at_the_end_of_each_day_of_its_trades() {
        let app = crate::test_app::app(&History {
            transactions: vec![],
            ..history()
        })
        .await;
        statement(&app, "2025-04-01", "2025-04-30").await;
        statement(&app, "2025-06-01", "2025-06-30").await;
        minveo(&app, "2025-04-10", "buy", 10 * UNIT, 100_00, "printed").await;
        minveo(&app, "2025-04-10", "buy", 0, 5_00, "unknown").await;
        minveo(&app, "2025-05-31", "add", 2 * UNIT, 0, "adjustment").await;
        minveo(&app, "2025-06-10", "buy", 0, 40_00, "unknown").await;

        let days = timeline(&app.ledger).await.unwrap();

        assert_eq!(days.len(), 1);
        assert_eq!(days[0].0.security, "Fonds A");
        let seen: Vec<_> = days[0]
            .1
            .iter()
            .map(|day| {
                (
                    day.day.as_str(),
                    day.trades
                        .iter()
                        .map(|counted| counted.money)
                        .collect::<Vec<_>>(),
                    day.month_open,
                    day.position
                        .lots
                        .iter()
                        .map(|lot| (lot.day.as_str(), lot.units, lot.cost))
                        .collect::<Vec<_>>(),
                    day.position.gains(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            vec![
                // April's trade without units, a loss until its units come.
                (
                    "2025-04-10",
                    vec![100_00, 5_00],
                    false,
                    vec![("2025-04-10", 10 * UNIT, 100_00)],
                    -5_00
                ),
                // June's correction, made at the end of the missing May.
                (
                    "2025-05-31",
                    vec![0],
                    true,
                    vec![
                        ("2025-04-10", 10 * UNIT, 100_00),
                        ("2025-05-31", 2 * UNIT, 0)
                    ],
                    -5_00
                ),
                // June's trade without units: the month's units cost its
                // money, counted as one on its last day.
                (
                    "2025-06-10",
                    vec![40_00],
                    false,
                    vec![
                        ("2025-04-10", 10 * UNIT, 100_00),
                        ("2025-06-10", 2 * UNIT, 40_00)
                    ],
                    -5_00
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_trade_without_units_is_of_the_statement_its_value_day_is_in() {
        let app = crate::test_app::app(&History {
            transactions: vec![],
            ..history()
        })
        .await;
        statement(&app, "2025-04-01", "2025-04-30").await;
        statement(&app, "2025-05-01", "2025-05-31").await;
        minveo(&app, "2025-04-10", "buy", 10 * UNIT, 100_00, "printed").await;
        // Booked on 30 April, its money valued on 2 May.
        minveo(&app, "2025-04-30", "buy", 0, 30_00, "unknown").await;
        sqlx::query(
            "INSERT INTO leg (txn_id, account_id, amount, value_date, source) \
             SELECT max(txn.id), account.id, -30_00, '2025-05-02', 'gap' FROM txn, account \
             WHERE account.name = 'Diba Giro'",
        )
        .execute(app.ledger.pool())
        .await
        .unwrap();
        minveo(&app, "2025-05-31", "add", 3 * UNIT, 0, "adjustment").await;

        let may = on(&app.ledger, "2025-05-31").await.unwrap();

        assert_eq!(figures(&may), vec![("Fonds A", 13 * UNIT, 130_00, 0)]);
    }
}
