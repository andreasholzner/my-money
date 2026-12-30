//! Trades as the ledger records them, beside what the history and the
//! depot bookings (GLOSSARY.md) say of them.

use sqlx::encode::IsNull;
use sqlx::error::BoxDynError;
use sqlx::sqlite::{Sqlite, SqliteArgumentValue, SqliteTypeInfo, SqliteValueRef};

/// How a trade's units are known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnitsFrom {
    /// As a document prints them, or KMyMoney's history has them.
    Printed,
    /// Worked out, of a month of Minveo's (US-82): the units its lot
    /// report gives the sale,
    Lot,
    /// its credit for the sale,
    TaxCredit,
    /// the month's change in the security's units,
    Change,
    /// that change shared among the month's trades by their amounts,
    Shared,
    /// or none that adds up: no units.
    Unknown,
    /// The correction of a month of Minveo's that does not add up, with no
    /// money of its own, so the depot holds what the month's statement
    /// says at its end.
    Adjustment,
    /// A distribution: no units to have.
    None,
}

impl UnitsFrom {
    const ALL: [UnitsFrom; 8] = [
        UnitsFrom::Printed,
        UnitsFrom::Lot,
        UnitsFrom::TaxCredit,
        UnitsFrom::Change,
        UnitsFrom::Shared,
        UnitsFrom::Unknown,
        UnitsFrom::Adjustment,
        UnitsFrom::None,
    ];

    /// As the ledger records it: the only place its names are written.
    pub(crate) fn code(self) -> &'static str {
        match self {
            UnitsFrom::Printed => "printed",
            UnitsFrom::Lot => "lot",
            UnitsFrom::TaxCredit => "tax_credit",
            UnitsFrom::Change => "change",
            UnitsFrom::Shared => "shared",
            UnitsFrom::Unknown => "unknown",
            UnitsFrom::Adjustment => "adjustment",
            UnitsFrom::None => "none",
        }
    }
}

// Read and written as its code, as `trade.units_from` holds it.
impl sqlx::Type<Sqlite> for UnitsFrom {
    fn type_info() -> SqliteTypeInfo {
        <str as sqlx::Type<Sqlite>>::type_info()
    }

    fn compatible(ty: &SqliteTypeInfo) -> bool {
        <str as sqlx::Type<Sqlite>>::compatible(ty)
    }
}

impl<'q> sqlx::Encode<'q, Sqlite> for UnitsFrom {
    fn encode_by_ref(&self, buf: &mut Vec<SqliteArgumentValue<'q>>) -> Result<IsNull, BoxDynError> {
        <&str as sqlx::Encode<'q, Sqlite>>::encode(self.code(), buf)
    }
}

impl<'r> sqlx::Decode<'r, Sqlite> for UnitsFrom {
    fn decode(value: SqliteValueRef<'r>) -> Result<Self, BoxDynError> {
        let code = <&str as sqlx::Decode<'r, Sqlite>>::decode(value)?;
        UnitsFrom::ALL
            .into_iter()
            .find(|units_from| units_from.code() == code)
            .ok_or_else(|| format!("no units_from {code:?}").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Account, History, Security, Trade, TradeKind, Transaction};
    use crate::test_app;

    #[tokio::test]
    async fn every_way_a_trades_units_are_known_is_kept_and_read_back_as_itself() {
        let app = test_app::app(&History {
            accounts: vec![Account {
                depot: true,
                ..test_app::account("Depot", "Beispielbank", None)
            }],
            securities: vec![Security {
                name: "Beispielfonds".into(),
                symbol: None,
                currency: "EUR".into(),
            }],
            transactions: vec![Transaction {
                date: "2024-06-10".into(),
                payee: None,
                legs: vec![],
                splits: vec![],
                trades: vec![Trade {
                    depot: 0,
                    security: 0,
                    kind: TradeKind::Buy,
                    units: 1,
                    amount: 1,
                    currency: "EUR".into(),
                }],
                opening: false,
            }],
            ..History::default()
        })
        .await;
        let pool = app.ledger.pool();
        let kept: UnitsFrom = sqlx::query_scalar("SELECT units_from FROM trade")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(kept, UnitsFrom::Printed, "KMyMoney's");
        for units_from in UnitsFrom::ALL {
            sqlx::query("UPDATE trade SET units_from = ?")
                .bind(units_from)
                .execute(pool)
                .await
                .unwrap();
            let read: UnitsFrom = sqlx::query_scalar("SELECT units_from FROM trade")
                .fetch_one(pool)
                .await
                .unwrap();
            assert_eq!(read, units_from);
        }
        app.ledger.close().await.unwrap();
    }
}
