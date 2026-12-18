//! Transaction-local PostgreSQL Row-Level Security (RLS) handle (`R-10`, `G2`).

use crate::error::DbError;
use crate::sqlx;
use crate::sqlx::{PgConnection, PgPool, Postgres, Transaction};
use hesabix_core::ids::BusinessId;

/// Active PostgreSQL transaction scoped to a single verified `BusinessId`.
///
/// Every tenant-owned repository function accepts `&mut TenantTx` — never a raw `&PgPool` —
/// ensuring `app.current_business_id` is always set transaction-locally (`is_local = true`).
pub struct TenantTx<'a> {
    tx: Transaction<'a, Postgres>,
    business_id: BusinessId,
}

impl<'a> TenantTx<'a> {
    /// Opens a transaction and binds `app.current_business_id` strictly for this transaction.
    pub async fn begin(pool: &'a PgPool, business_id: BusinessId) -> Result<Self, DbError> {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT set_config('app.current_business_id', $1, true)")
            .bind(business_id.to_string())
            .execute(&mut *tx)
            .await?;
        Ok(Self { tx, business_id })
    }

    /// Returns the bound tenant business ID.
    #[must_use]
    pub const fn business_id(&self) -> BusinessId {
        self.business_id
    }

    /// Provides mutable access to the underlying SQLx connection.
    pub fn conn(&mut self) -> &mut PgConnection {
        &mut self.tx
    }

    /// Commits the tenant transaction (triggers deferred balance constraints).
    pub async fn commit(self) -> Result<(), DbError> {
        self.tx.commit().await?;
        Ok(())
    }

    /// Rolls back the tenant transaction explicitly.
    pub async fn rollback(self) -> Result<(), DbError> {
        self.tx.rollback().await?;
        Ok(())
    }
}
