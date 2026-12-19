//! PostgreSQL 16 storage layer with forced Row-Level Security (RLS) for Hesabix v2.

#![forbid(unsafe_code)]

/// Minimal PostgreSQL-only SQLx facade (avoids pulling optional `sqlx-sqlite` and `sqlx-mysql`/`rsa`).
pub mod sqlx {
    pub use sqlx_core::error::{self, Error, Result};
    pub use sqlx_core::query::query;
    pub use sqlx_core::query_scalar::query_scalar;
    pub use sqlx_core::raw_sql::raw_sql;
    pub use sqlx_core::row::Row;
    pub use sqlx_core::transaction::Transaction;
    pub use sqlx_postgres::{self as postgres, PgConnection, PgPool, PgTransaction, Postgres};
}

pub mod error;
pub mod idempotency;
pub mod numbering;
pub mod pool;
pub mod query_builder;
pub mod repos;
pub mod repos_plugins;
pub mod repos_wave1;
pub mod sync_changelog;
pub mod tenant_tx;

pub use error::DbError;
pub use pool::{create_pg_pool, run_migrations};
pub use tenant_tx::TenantTx;
