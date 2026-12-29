//! The securities a depot's documents name (US-94, US-55, US-93): found in
//! the ledger by their ISIN, as KMyMoney's are by their symbol, or by
//! their name; made where the ledger has none.

use sqlx::SqliteConnection;

/// [`find`], or a new security named `fund` with its ISIN, priced in
/// `currency`, if the ledger has none.
pub(super) async fn find_or_make(
    tx: &mut SqliteConnection,
    depot: i64,
    fund: &str,
    isin: Option<&str>,
    currency: &str,
) -> sqlx::Result<i64> {
    match find(tx, depot, fund, isin).await? {
        Some(id) => Ok(id),
        None => make(tx, fund, isin, currency).await,
    }
}

/// The security named `fund` on the depot `depot`: by its ISIN, as the
/// ledger has it or as its symbol, KMyMoney's being so; else by its name;
/// else one the depot holds whose name the printed one starts with, as
/// "Bouvet ASA" names KMyMoney's "Bouvet". One found gets the ISIN if it
/// has none.
pub(super) async fn find(
    tx: &mut SqliteConnection,
    depot: i64,
    fund: &str,
    isin: Option<&str>,
) -> sqlx::Result<Option<i64>> {
    let by_isin: Option<i64> = match isin {
        Some(isin) => {
            sqlx::query_scalar(
                "SELECT id FROM security WHERE isin = ?1 OR (isin IS NULL AND symbol = ?1) \
                 ORDER BY isin IS NULL, id LIMIT 1",
            )
            .bind(isin)
            .fetch_optional(&mut *tx)
            .await?
        }
        None => None,
    };
    let found = match by_isin {
        Some(id) => Some(id),
        None => {
            sqlx::query_scalar(
                "SELECT id FROM security WHERE name = ?1 \
                 OR (?1 LIKE name || ' %' AND id IN (SELECT security_id FROM trade \
                                                     WHERE depot_id = ?2)) \
                 ORDER BY name <> ?1, id LIMIT 1",
            )
            .bind(fund)
            .bind(depot)
            .fetch_optional(&mut *tx)
            .await?
        }
    };
    if let (Some(id), Some(isin)) = (found, isin) {
        sqlx::query(
            "UPDATE security SET isin = ? WHERE id = ? AND isin IS NULL \
             AND NOT EXISTS (SELECT 1 FROM security WHERE isin = ?)",
        )
        .bind(isin)
        .bind(id)
        .bind(isin)
        .execute(&mut *tx)
        .await?;
    }
    Ok(found)
}

/// A new security named `fund`, priced in `currency`.
async fn make(
    tx: &mut SqliteConnection,
    fund: &str,
    isin: Option<&str>,
    currency: &str,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO security (name, symbol, currency, isin) VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(fund)
    .bind(isin)
    .bind(currency)
    .bind(isin)
    .fetch_one(&mut *tx)
    .await
}
