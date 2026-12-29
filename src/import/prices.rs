//! The prices the bank documents print (US-58): each kept as the price of
//! its security that day, with the document it came from. A price from the
//! history (KMyMoney's, with no document) is kept over a document's for
//! the same day; of two documents printing one for the same day, that of
//! the document filed first.
//!
//! The documents' prices are worked out anew at each change: [`clear`]
//! takes them all out before the depots' steps keep them again.

use sqlx::SqliteConnection;

use crate::ledger::Ledger;

/// Takes out every price kept from a document, before the depots' steps
/// keep them anew.
pub(super) async fn clear(ledger: &Ledger) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM price WHERE document_id IS NOT NULL")
        .execute(ledger.pool())
        .await?;
    Ok(())
}

/// A price as a document prints it.
pub(super) struct Printed<'a> {
    pub security: i64,
    /// `YYYY-MM-DD`.
    pub day: &'a str,
    pub currency: &'a str,
    /// One unit's price, as an exact fraction: numerator and denominator.
    pub price: (i64, i64),
    pub document: i64,
}

/// Keeps the price `printed`, unless the history has one for its security
/// that day in its currency, or a document filed before it has. A price of
/// nothing or less is no price.
pub(super) async fn keep(tx: &mut SqliteConnection, printed: Printed<'_>) -> sqlx::Result<()> {
    let (numerator, denominator) = printed.price;
    if numerator <= 0 || denominator <= 0 {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO price (security_id, date, currency, numerator, denominator, document_id) \
         VALUES (?, ?, ?, ?, ?, ?) \
         ON CONFLICT (security_id, date, currency) DO UPDATE \
         SET numerator = excluded.numerator, denominator = excluded.denominator, \
             document_id = excluded.document_id \
         WHERE price.document_id > excluded.document_id",
    )
    .bind(printed.security)
    .bind(printed.day)
    .bind(printed.currency)
    .bind(numerator)
    .bind(denominator)
    .bind(printed.document)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// One unit's price as a document prints it: "EUR 31,2400".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Price {
    pub currency: String,
    /// As an exact fraction: numerator and denominator.
    pub fraction: (i64, i64),
}

impl Price {
    /// The price "EUR 31,2400", its currency first.
    pub fn read(text: &str) -> Option<Price> {
        let [currency, number] = text.split_whitespace().collect::<Vec<_>>()[..] else {
            return None;
        };
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return None;
        }
        Some(Price {
            currency: currency.to_string(),
            fraction: decimal(number)?,
        })
    }
}

/// A number printed with a decimal comma, "1.091,000" or "24,9840", as an
/// exact fraction.
pub(super) fn decimal(text: &str) -> Option<(i64, i64)> {
    let (whole, fraction) = text.split_once(',')?;
    let whole: String = whole.chars().filter(|c| *c != '.').collect();
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let denominator = 10_i64.checked_pow(fraction.len() as u32)?;
    let numerator =
        whole.parse::<i64>().ok()?.checked_mul(denominator)? + fraction.parse::<i64>().ok()?;
    Some((numerator, denominator))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::{self, App};

    /// The app, a security of its ledger and two documents, filed in order.
    async fn setup() -> (App, i64, i64, i64) {
        let app = test_app::app(&test_app::history(test_app::accounts())).await;
        let security: i64 = sqlx::query_scalar(
            "INSERT INTO security (name, currency) VALUES ('Beispiel Fonds', 'EUR') RETURNING id",
        )
        .fetch_one(app.ledger.pool())
        .await
        .unwrap();
        let (first, second) = (
            test_app::another_bank_document(1),
            test_app::another_bank_document(2),
        );
        test_app::upload(&app, &[("first.pdf", &first)]).await;
        test_app::upload(&app, &[("second.pdf", &second)]).await;
        let first = test_app::id_of(&app, &first).await;
        let second = test_app::id_of(&app, &second).await;
        assert!(first < second);
        (app, security, first, second)
    }

    async fn history_price(ledger: &Ledger, security: i64) {
        sqlx::query(
            "INSERT INTO price (security_id, date, currency, numerator, denominator) \
             VALUES (?, '2025-03-31', 'EUR', 17950, 100)",
        )
        .bind(security)
        .execute(ledger.pool())
        .await
        .unwrap();
    }

    async fn kept(ledger: &Ledger, security: i64) -> Vec<(i64, i64, Option<i64>)> {
        sqlx::query_as(
            "SELECT numerator, denominator, document_id FROM price WHERE security_id = ? \
             ORDER BY date",
        )
        .bind(security)
        .fetch_all(ledger.pool())
        .await
        .unwrap()
    }

    async fn keep_one(ledger: &Ledger, security: i64, document: i64, price: (i64, i64)) {
        let mut tx = ledger.pool().begin().await.unwrap();
        keep(
            &mut tx,
            Printed {
                security,
                day: "2025-03-31",
                currency: "EUR",
                price,
                document,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn a_printed_price_is_kept_with_its_document() {
        let (app, security, document, _) = setup().await;
        keep_one(&app.ledger, security, document, (18_000, 100)).await;
        assert_eq!(
            kept(&app.ledger, security).await,
            [(18_000, 100, Some(document))]
        );
    }

    #[tokio::test]
    async fn the_historys_price_is_kept_over_a_documents() {
        let (app, security, document, _) = setup().await;
        history_price(&app.ledger, security).await;
        keep_one(&app.ledger, security, document, (18_000, 100)).await;
        assert_eq!(kept(&app.ledger, security).await, [(17_950, 100, None)]);
    }

    #[tokio::test]
    async fn of_two_documents_the_one_filed_first_is_kept_whichever_is_read_first() {
        let (app, security, first, second) = setup().await;
        keep_one(&app.ledger, security, second, (18_100, 100)).await;
        keep_one(&app.ledger, security, first, (18_000, 100)).await;
        keep_one(&app.ledger, security, second, (18_100, 100)).await;
        assert_eq!(
            kept(&app.ledger, security).await,
            [(18_000, 100, Some(first))]
        );
    }

    #[tokio::test]
    async fn a_price_of_nothing_is_not_kept() {
        let (app, security, document, _) = setup().await;
        keep_one(&app.ledger, security, document, (0, 100)).await;
        assert_eq!(kept(&app.ledger, security).await, []);
    }

    #[tokio::test]
    async fn the_documents_prices_are_cleared_and_the_historys_stay() {
        let (app, security, document, _) = setup().await;
        history_price(&app.ledger, security).await;
        let mut tx = app.ledger.pool().begin().await.unwrap();
        keep(
            &mut tx,
            Printed {
                security,
                day: "2025-04-30",
                currency: "EUR",
                price: (18_000, 100),
                document,
            },
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        clear(&app.ledger).await.unwrap();
        assert_eq!(kept(&app.ledger, security).await, [(17_950, 100, None)]);
    }

    #[test]
    fn a_price_is_read_with_its_currency_before_it() {
        let price = Some(Price {
            currency: "EUR".into(),
            fraction: (312_400, 10_000),
        });
        assert_eq!(Price::read("EUR 31,2400"), price);
        assert_eq!(Price::read("31,2400 EUR"), None);
        assert_eq!(Price::read("EUR"), None);
    }

    #[test]
    fn a_decimal_comma_is_read_as_an_exact_fraction() {
        assert_eq!(decimal("1.091,000"), Some((1_091_000, 1_000)));
        assert_eq!(decimal("31,2400"), Some((312_400, 10_000)));
        assert_eq!(decimal("66"), None);
        assert_eq!(decimal("-1,00"), None);
    }
}
