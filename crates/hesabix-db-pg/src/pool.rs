//! PostgreSQL connection pool construction and schema migration runner.

use crate::error::DbError;
use crate::sqlx;
use crate::sqlx::PgPool;
use crate::sqlx::postgres::PgPoolOptions;
use std::time::Duration;

/// Creates a tuned PostgreSQL connection pool.
pub async fn create_pg_pool(database_url: &str, max_connections: u32) -> Result<PgPool, DbError> {
    let pool = PgPoolOptions::new()
        .max_connections(max_connections.clamp(1, 100))
        .acquire_timeout(Duration::from_secs(10))
        .idle_timeout(Duration::from_secs(300))
        .connect(database_url)
        .await?;
    Ok(pool)
}

const MIGRATIONS: [(&str, &str); 9] = [
    (
        "0001_identity_and_tenants",
        include_str!("../migrations/0001_identity_and_tenants.sql"),
    ),
    (
        "0002_accounting_core",
        include_str!("../migrations/0002_accounting_core.sql"),
    ),
    (
        "0003_catalog_warehouse_treasury",
        include_str!("../migrations/0003_catalog_warehouse_treasury.sql"),
    ),
    (
        "0004_sync_engine",
        include_str!("../migrations/0004_sync_engine.sql"),
    ),
    (
        "0005_rls_and_triggers",
        include_str!("../migrations/0005_rls_and_triggers.sql"),
    ),
    (
        "0006_payments_and_tax",
        include_str!("../migrations/0006_payments_and_tax.sql"),
    ),
    (
        "0007_branding",
        include_str!("../migrations/0007_branding.sql"),
    ),
    (
        "0008_sync_clients",
        include_str!("../migrations/0008_sync_clients.sql"),
    ),
    (
        "0009_irandargah_gateway",
        include_str!("../migrations/0009_irandargah_gateway.sql"),
    ),
];

/// Applies embedded greenfield v2 SQL migrations transactionally (run with owner role `hesabix_owner`).
pub async fn run_migrations(pool: &PgPool) -> Result<(), DbError> {
    let mut lock_tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(7421901234)")
        .execute(&mut *lock_tx)
        .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _hesabix_migrations (
             version TEXT PRIMARY KEY,
             applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
         )",
    )
    .execute(&mut *lock_tx)
    .await?;
    for (version, sql) in MIGRATIONS {
        let already: Option<i32> =
            sqlx::query_scalar("SELECT 1 FROM _hesabix_migrations WHERE version = $1")
                .bind(version)
                .fetch_optional(&mut *lock_tx)
                .await?;
        if already.is_none() {
            sqlx::raw_sql(sql).execute(&mut *lock_tx).await?;
            sqlx::query("INSERT INTO _hesabix_migrations (version) VALUES ($1)")
                .bind(version)
                .execute(&mut *lock_tx)
                .await?;
        }
    }
    lock_tx.commit().await?;
    Ok(())
}
