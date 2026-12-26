//! The units of the trades a depot's cash account statements print (US-82),
//! which print only the money: from the best source there is. A trade
//! notice gives a trade's units; failing it, the lots DAB lists as sold
//! that day; failing those, the units DAB's tax optimization prints with
//! its credit for the sale; failing all, the change in the security's units
//! between the month ends, if no other trade of it that month lacks units,
//! or that change shared among the month's trades of it by their amounts,
//! if all are buys or all sales.
//!
//! The trades of a month are those of a value day in it, as the depot
//! counts units by when they settle. They add up exactly to the change in
//! units between the month ends; where they do not, the month is
//! unreconciled for the security, and an adjustment makes up the
//! difference, so the depot holds what the statement says. A month after
//! a statement missing has no change of its own to share: its trades
//! without units from a document have none, and the adjustment makes up
//! the missing month's.

use std::collections::{BTreeSet, HashMap};

/// A statement's month end: what the depot held then, units by ISIN.
#[derive(Debug, Clone, Default)]
pub struct MonthEnd {
    pub end: String,
    /// Whether the statement before it is missing.
    pub after_gap: bool,
    pub holdings: HashMap<String, i64>,
}

/// A buy or a sale a statement prints.
#[derive(Debug, Clone)]
pub struct Trade {
    pub id: i64,
    pub isin: String,
    pub sale: bool,
    /// The money it cost or brought, unsigned.
    pub amount: i64,
    pub value_date: String,
    pub booking_date: String,
}

/// A trade notice's buy or sale.
#[derive(Debug, Clone)]
pub struct Notice {
    pub isin: String,
    pub sale: bool,
    pub units: i64,
    pub value_date: String,
    pub amount: i64,
}

/// Units sold of a security on a day, as a lot of "Abgeschlossene
/// Geschäfte" or a tax credit for the sale says.
#[derive(Debug, Clone)]
pub struct Sold {
    pub isin: String,
    pub units: i64,
    pub day: String,
}

/// What the depot's documents say of the trades.
#[derive(Debug, Clone, Default)]
pub struct Documents {
    pub notices: Vec<Notice>,
    pub lots: Vec<Sold>,
    pub tax_credits: Vec<Sold>,
}

/// Where a trade's units come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Notice,
    Lot,
    TaxCredit,
    Change,
    Shared,
    /// None that adds up: no units.
    Unknown,
}

impl Source {
    /// As the ledger records it.
    pub fn code(self) -> &'static str {
        match self {
            Source::Notice => "notice",
            Source::Lot => "lot",
            Source::TaxCredit => "tax_credit",
            Source::Change => "change",
            Source::Shared => "shared",
            Source::Unknown => "unknown",
        }
    }
}

/// The units the trades of a month leave unexplained for a security, made
/// up by an adjustment at the month end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unexplained {
    /// The index of the month end.
    pub month: usize,
    pub isin: String,
    /// Units, signed: more than the trades say are held.
    pub difference: i64,
    /// How many of its trades that month have no units.
    pub unknown: usize,
}

/// The units of every trade, and what the months leave unexplained.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Worked {
    /// By trade: its units, unsigned, and where they come from.
    pub units: HashMap<i64, (i64, Source)>,
    pub unexplained: Vec<Unexplained>,
}

/// Works out the units of `trades` from `documents` and the month ends
/// `months`, in their order: see the module's documentation.
pub fn work_out(months: &[MonthEnd], trades: &[Trade], documents: &Documents) -> Worked {
    let mut units: HashMap<i64, (i64, Source)> = HashMap::new();
    let mut used = vec![false; documents.notices.len()];
    for trade in trades {
        let notice = documents
            .notices
            .iter()
            .enumerate()
            .position(|(at, notice)| {
                !used[at]
                    && notice.isin == trade.isin
                    && notice.sale == trade.sale
                    && notice.amount == trade.amount
                    && notice.value_date == trade.value_date
            });
        if let Some(at) = notice {
            used[at] = true;
            units.insert(trade.id, (documents.notices[at].units, Source::Notice));
        }
    }
    // Units sold that day, given the one sale of the security then.
    let sold_on = |sold: &[Sold], source: Source, units: &mut HashMap<i64, (i64, Source)>| {
        let mut by_day: HashMap<(&str, &str), i64> = HashMap::new();
        for lot in sold {
            *by_day.entry((&lot.isin, &lot.day)).or_default() += lot.units;
        }
        let without: Vec<&Trade> = trades
            .iter()
            .filter(|t| t.sale && !units.contains_key(&t.id))
            .collect();
        for trade in without {
            let alone = trades
                .iter()
                .filter(|t| t.sale && t.isin == trade.isin && t.booking_date == trade.booking_date)
                .count()
                == 1;
            if let Some(&sold) = by_day.get(&(trade.isin.as_str(), trade.booking_date.as_str()))
                && alone
            {
                units.insert(trade.id, (sold, source));
            }
        }
    };
    sold_on(&documents.lots, Source::Lot, &mut units);
    sold_on(&documents.tax_credits, Source::TaxCredit, &mut units);

    let mut unexplained = Vec::new();
    let empty = HashMap::new();
    for (month, end) in months.iter().enumerate() {
        let before = month.checked_sub(1).map(|at| &months[at]);
        let held_before = before.map_or(&empty, |before| &before.holdings);
        let in_month: Vec<&Trade> = trades
            .iter()
            .filter(|t| {
                t.value_date.as_str() <= end.end.as_str()
                    && before.is_none_or(|before| t.value_date.as_str() > before.end.as_str())
            })
            .collect();
        let isins: BTreeSet<&str> = end
            .holdings
            .keys()
            .chain(held_before.keys())
            .map(String::as_str)
            .chain(in_month.iter().map(|t| t.isin.as_str()))
            .collect();
        for isin in isins {
            let change = end.holdings.get(isin).copied().unwrap_or(0)
                - held_before.get(isin).copied().unwrap_or(0);
            let of_it: Vec<&Trade> = in_month
                .iter()
                .copied()
                .filter(|t| t.isin == isin)
                .collect();
            let signed = |trade: &Trade, units: i64| if trade.sale { -units } else { units };
            let known: i64 = of_it
                .iter()
                .filter_map(|t| units.get(&t.id).map(|&(u, _)| signed(t, u)))
                .sum();
            let without: Vec<&Trade> = of_it
                .iter()
                .copied()
                .filter(|t| !units.contains_key(&t.id))
                .collect();
            let rest = change - known;
            let shared = if end.after_gap {
                None
            } else {
                share(rest, &without)
            };
            match shared {
                Some(shares) => units.extend(shares),
                None => {
                    for trade in &without {
                        units.insert(trade.id, (0, Source::Unknown));
                    }
                    if rest != 0 || !without.is_empty() {
                        unexplained.push(Unexplained {
                            month,
                            isin: isin.to_string(),
                            difference: rest,
                            unknown: without.len(),
                        });
                    }
                }
            }
        }
    }
    // Those of a month no statement shows yet.
    for trade in trades {
        units.entry(trade.id).or_insert((0, Source::Unknown));
    }
    Worked { units, unexplained }
}

/// The units `rest`, signed, shared among the trades `without` units:
/// all to one, or by their amounts among several, all buys or all sales.
/// `None` if there are none, or the units do not fit them.
fn share(rest: i64, without: &[&Trade]) -> Option<Vec<(i64, (i64, Source))>> {
    let first = without.first()?;
    if without.iter().any(|t| t.sale != first.sale) {
        return None;
    }
    let units = if first.sale { -rest } else { rest };
    if units <= 0 {
        return None;
    }
    if let [trade] = without {
        return Some(vec![(trade.id, (units, Source::Change))]);
    }
    let total: i64 = without.iter().map(|t| t.amount).sum();
    if total <= 0 {
        return None;
    }
    // In whole units, where the change is: DAB's funds trade in them.
    let step = if units % MILLIONTHS == 0 {
        MILLIONTHS
    } else {
        1
    };
    let steps = i128::from(units / step);
    let exact: Vec<(i128, i128)> = without
        .iter()
        .map(|t| {
            let share = steps * i128::from(t.amount);
            (share / i128::from(total), share % i128::from(total))
        })
        .collect();
    let mut shares: Vec<i128> = exact.iter().map(|&(whole, _)| whole).collect();
    // What rounding down leaves goes a step each to those it cut most, the
    // earlier first.
    let mut by_cut: Vec<usize> = (0..exact.len()).collect();
    by_cut.sort_by_key(|&at| std::cmp::Reverse(exact[at].1));
    let left = steps - shares.iter().sum::<i128>();
    for &at in by_cut.iter().take(left as usize) {
        shares[at] += 1;
    }
    if shares.contains(&0) {
        return None;
    }
    Some(
        without
            .iter()
            .zip(shares)
            .map(|(trade, share)| (trade.id, (share as i64 * step, Source::Shared)))
            .collect(),
    )
}

/// Millionths of a unit, as the ledger counts a security's units.
const MILLIONTHS: i64 = 1_000_000;

#[cfg(test)]
// Amounts in cents, written as whole units and hundredths: 1_234_50.
#[allow(clippy::inconsistent_digit_grouping)]
mod tests {
    use super::*;

    const UNIT: i64 = 1_000_000;

    fn month(end: &str, holdings: &[(&str, i64)]) -> MonthEnd {
        MonthEnd {
            end: end.into(),
            after_gap: false,
            holdings: holdings
                .iter()
                .map(|&(isin, units)| (isin.to_string(), units * UNIT))
                .collect(),
        }
    }

    fn trade(id: i64, isin: &str, sale: bool, amount: i64, value_date: &str) -> Trade {
        Trade {
            id,
            isin: isin.into(),
            sale,
            amount,
            value_date: value_date.into(),
            booking_date: value_date.into(),
        }
    }

    fn buy(id: i64, isin: &str, amount: i64, value_date: &str) -> Trade {
        trade(id, isin, false, amount, value_date)
    }

    fn sale(id: i64, isin: &str, amount: i64, value_date: &str) -> Trade {
        trade(id, isin, true, amount, value_date)
    }

    fn units_of(worked: &Worked, id: i64) -> (i64, Source) {
        worked.units[&id]
    }

    /// What the months after the first leave unexplained: the first holds
    /// what the depot held before them, from nothing.
    fn later(worked: &Worked) -> Vec<Unexplained> {
        worked
            .unexplained
            .iter()
            .filter(|unexplained| unexplained.month > 0)
            .cloned()
            .collect()
    }

    #[test]
    fn the_depot_starts_empty_so_what_the_first_month_end_holds_comes_from_its_trades() {
        let months = [month("2020-07-31", &[("A", 10), ("B", 3)])];
        let worked = work_out(
            &months,
            &[buy(1, "A", 500, "2020-07-12")],
            &Documents::default(),
        );
        assert_eq!(units_of(&worked, 1), (10 * UNIT, Source::Change));
        assert_eq!(
            worked.unexplained,
            [Unexplained {
                month: 0,
                isin: "B".into(),
                difference: 3 * UNIT,
                unknown: 0,
            }]
        );
    }

    #[test]
    fn the_only_trade_of_a_security_in_a_month_takes_the_change_in_its_units() {
        let months = [
            month("2021-01-31", &[("A", 10)]),
            month("2021-02-28", &[("A", 16)]),
        ];
        let worked = work_out(
            &months,
            &[buy(1, "A", 500, "2021-02-12")],
            &Documents::default(),
        );
        assert_eq!(units_of(&worked, 1), (6 * UNIT, Source::Change));
        assert_eq!(later(&worked), []);
    }

    #[test]
    fn a_trade_counts_in_the_month_of_its_value_day() {
        let months = [
            month("2021-01-31", &[]),
            month("2021-02-28", &[]),
            month("2021-03-31", &[("A", 4)]),
        ];
        // Booked in February, settled in March.
        let mut bought = buy(1, "A", 500, "2021-03-02");
        bought.booking_date = "2021-02-26".into();
        let worked = work_out(&months, &[bought], &Documents::default());
        assert_eq!(units_of(&worked, 1), (4 * UNIT, Source::Change));
        assert_eq!(later(&worked), []);
    }

    #[test]
    fn a_notice_gives_the_units_of_the_trade_of_its_security_amount_and_value_day() {
        let months = [month("2021-01-31", &[]), month("2021-02-28", &[("A", 16)])];
        let trades = [
            buy(1, "A", 300, "2021-02-05"),
            buy(2, "A", 200, "2021-02-12"),
        ];
        let documents = Documents {
            notices: vec![Notice {
                isin: "A".into(),
                sale: false,
                units: 10 * UNIT,
                value_date: "2021-02-05".into(),
                amount: 300,
            }],
            ..Documents::default()
        };
        let worked = work_out(&months, &trades, &documents);
        assert_eq!(units_of(&worked, 1), (10 * UNIT, Source::Notice));
        // The rest of the change goes to the other.
        assert_eq!(units_of(&worked, 2), (6 * UNIT, Source::Change));
    }

    #[test]
    fn a_sale_takes_the_lots_sold_that_day_or_else_the_units_of_its_tax_credit() {
        let months = [
            month("2023-12-31", &[("A", 20), ("B", 10)]),
            month("2024-01-31", &[("A", 5), ("B", 2)]),
        ];
        let trades = [
            sale(1, "A", 300, "2024-01-10"),
            sale(2, "A", 100, "2024-01-20"),
            sale(3, "B", 80, "2024-01-10"),
            sale(4, "B", 20, "2024-01-20"),
        ];
        let sold = |isin: &str, units: i64, day: &str| Sold {
            isin: isin.into(),
            units: units * UNIT,
            day: day.into(),
        };
        let documents = Documents {
            lots: vec![sold("A", 7, "2024-01-10"), sold("A", 4, "2024-01-10")],
            tax_credits: vec![sold("B", 6, "2024-01-10")],
            ..Documents::default()
        };
        let worked = work_out(&months, &trades, &documents);
        assert_eq!(units_of(&worked, 1), (11 * UNIT, Source::Lot));
        assert_eq!(units_of(&worked, 2), (4 * UNIT, Source::Change));
        assert_eq!(units_of(&worked, 3), (6 * UNIT, Source::TaxCredit));
        assert_eq!(units_of(&worked, 4), (2 * UNIT, Source::Change));
        assert_eq!(later(&worked), []);
    }

    #[test]
    fn lots_of_a_day_with_two_sales_of_the_security_give_neither_its_units() {
        let months = [
            month("2023-12-31", &[("A", 20)]),
            month("2024-01-31", &[("A", 10)]),
        ];
        let trades = [
            sale(1, "A", 300, "2024-01-10"),
            sale(2, "A", 100, "2024-01-10"),
        ];
        let documents = Documents {
            lots: vec![Sold {
                isin: "A".into(),
                units: 10 * UNIT,
                day: "2024-01-10".into(),
            }],
            ..Documents::default()
        };
        let worked = work_out(&months, &trades, &documents);
        assert_eq!(units_of(&worked, 1), (8 * UNIT, Source::Shared));
        assert_eq!(units_of(&worked, 2), (2 * UNIT, Source::Shared));
    }

    #[test]
    fn the_change_is_shared_among_several_buys_by_their_amounts_adding_up_exactly() {
        let months = [month("2021-01-31", &[]), month("2021-02-28", &[("A", 10)])];
        let trades = [
            buy(1, "A", 100, "2021-02-01"),
            buy(2, "A", 100, "2021-02-02"),
            buy(3, "A", 100, "2021-02-03"),
        ];
        let worked = work_out(&months, &trades, &Documents::default());
        let shares: Vec<(i64, Source)> = (1..=3).map(|id| units_of(&worked, id)).collect();
        // In whole units, as the change is.
        assert_eq!(
            shares,
            [
                (4 * UNIT, Source::Shared),
                (3 * UNIT, Source::Shared),
                (3 * UNIT, Source::Shared)
            ]
        );
        assert_eq!(later(&worked), []);
    }

    #[test]
    fn whole_units_go_to_the_trades_rounding_cut_most_and_a_part_of_one_is_shared_exactly() {
        let months = [month("2021-09-30", &[]), month("2021-10-31", &[("A", 89)])];
        let trades = [
            buy(1, "A", 579_464, "2021-10-22"),
            buy(2, "A", 27_198, "2021-10-27"),
        ];
        let worked = work_out(&months, &trades, &Documents::default());
        assert_eq!(units_of(&worked, 1), (85 * UNIT, Source::Shared));
        assert_eq!(units_of(&worked, 2), (4 * UNIT, Source::Shared));

        let mut months = months;
        months[1].holdings.insert("A".into(), 2_500_000);
        let trades = [
            buy(1, "A", 100, "2021-10-22"),
            buy(2, "A", 300, "2021-10-27"),
        ];
        let worked = work_out(&months, &trades, &Documents::default());
        assert_eq!(units_of(&worked, 1), (625_000, Source::Shared));
        assert_eq!(units_of(&worked, 2), (1_875_000, Source::Shared));
    }

    #[test]
    fn a_buy_and_a_sale_of_a_security_in_a_month_without_documents_are_unexplained() {
        // Bought and sold again, as Minveo did in 2022.
        let months = [month("2022-01-31", &[]), month("2022-02-28", &[])];
        let trades = [
            buy(1, "A", 500, "2022-02-03"),
            sale(2, "A", 480, "2022-02-20"),
        ];
        let worked = work_out(&months, &trades, &Documents::default());
        assert_eq!(units_of(&worked, 1), (0, Source::Unknown));
        assert_eq!(units_of(&worked, 2), (0, Source::Unknown));
        assert_eq!(
            later(&worked),
            [Unexplained {
                month: 1,
                isin: "A".into(),
                difference: 0,
                unknown: 2,
            }]
        );
    }

    #[test]
    fn units_held_with_no_trade_or_trades_that_miss_the_change_are_unexplained() {
        let months = [
            month("2021-01-31", &[("A", 2)]),
            month("2021-02-28", &[("A", 2), ("B", 5)]),
        ];
        let documents = Documents {
            notices: vec![Notice {
                isin: "A".into(),
                sale: false,
                units: 3 * UNIT,
                value_date: "2021-02-05".into(),
                amount: 300,
            }],
            ..Documents::default()
        };
        let worked = work_out(&months, &[buy(1, "A", 300, "2021-02-05")], &documents);
        assert_eq!(
            later(&worked),
            [
                Unexplained {
                    month: 1,
                    isin: "A".into(),
                    difference: -3 * UNIT,
                    unknown: 0,
                },
                Unexplained {
                    month: 1,
                    isin: "B".into(),
                    difference: 5 * UNIT,
                    unknown: 0,
                },
            ]
        );
    }

    #[test]
    fn a_sale_the_change_cannot_be_of_has_no_units() {
        // Sold, yet more held than before.
        let months = [
            month("2021-01-31", &[("A", 2)]),
            month("2021-02-28", &[("A", 3)]),
        ];
        let worked = work_out(
            &months,
            &[sale(1, "A", 100, "2021-02-05")],
            &Documents::default(),
        );
        assert_eq!(units_of(&worked, 1), (0, Source::Unknown));
        assert_eq!(later(&worked)[0].difference, UNIT);
        assert_eq!(later(&worked)[0].unknown, 1);
    }

    #[test]
    fn after_a_missing_statement_only_documents_give_units() {
        let mut july = month("2021-07-31", &[("A", 30), ("B", 1)]);
        july.after_gap = true;
        let months = [month("2021-05-31", &[("A", 10)]), july];
        let documents = Documents {
            notices: vec![Notice {
                isin: "B".into(),
                sale: false,
                units: UNIT,
                value_date: "2021-07-05".into(),
                amount: 50,
            }],
            ..Documents::default()
        };
        let trades = [
            buy(1, "A", 500, "2021-07-12"),
            buy(2, "B", 50, "2021-07-05"),
        ];
        let worked = work_out(&months, &trades, &documents);
        assert_eq!(units_of(&worked, 1), (0, Source::Unknown));
        assert_eq!(units_of(&worked, 2), (UNIT, Source::Notice));
        assert_eq!(
            later(&worked),
            [Unexplained {
                month: 1,
                isin: "A".into(),
                difference: 20 * UNIT,
                unknown: 1,
            }]
        );
    }

    #[test]
    fn a_trade_after_the_last_month_end_has_no_units_yet_and_is_not_unexplained() {
        let months = [month("2021-01-31", &[])];
        let worked = work_out(
            &months,
            &[buy(1, "A", 500, "2021-02-03")],
            &Documents::default(),
        );
        assert_eq!(units_of(&worked, 1), (0, Source::Unknown));
        assert_eq!(later(&worked), []);
    }
}
