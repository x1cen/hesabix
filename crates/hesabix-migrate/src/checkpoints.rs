//! Resumable batch checkpoint storage backed by `migration_checkpoints` (`0015`).

use hesabix_db_pg::sqlx::{self, PgConnection, Row};

/// Saved progress for a single migrated table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TableCheckpoint {
    /// Highest committed legacy integer ID for the table.
    pub last_legacy_id: i64,
    /// Cumulative number of migrated rows.
    pub rows_migrated: i64,
}

/// Loads the saved checkpoint for `table_name`, defaulting to `(0, 0)`.
pub async fn load_checkpoint(
    conn: &mut PgConnection,
    table_name: &str,
) -> Result<TableCheckpoint, sqlx::Error> {
    let row = sqlx::query(
        "SELECT last_legacy_id, rows_migrated FROM migration_checkpoints WHERE table_name = $1",
    )
    .bind(table_name)
    .fetch_optional(conn)
    .await?;
    Ok(
        row.map_or_else(TableCheckpoint::default, |r| TableCheckpoint {
            last_legacy_id: r.try_get("last_legacy_id").unwrap_or(0),
            rows_migrated: r.try_get("rows_migrated").unwrap_or(0),
        }),
    )
}

/// Persists updated progress for `table_name` inside the active batch transaction.
pub async fn save_checkpoint(
    conn: &mut PgConnection,
    table_name: &str,
    last_legacy_id: i64,
    rows_delta: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO migration_checkpoints (table_name, last_legacy_id, rows_migrated, updated_at)
         VALUES ($1, $2, $3, NOW())
         ON CONFLICT (table_name) DO UPDATE
         SET last_legacy_id = GREATEST(migration_checkpoints.last_legacy_id, EXCLUDED.last_legacy_id),
             rows_migrated = migration_checkpoints.rows_migrated + EXCLUDED.rows_migrated,
             updated_at = NOW()",
    )
    .bind(table_name)
    .bind(last_legacy_id)
    .bind(rows_delta)
    .execute(conn)
    .await?;
    Ok(())
}
