//! Database layer errors for `hesabix-db-pg`.

use crate::sqlx;
use hesabix_core::error::DomainError;
use thiserror::Error;

/// Error type returned by PostgreSQL repositories and RLS helpers.
#[derive(Debug, Error)]
pub enum DbError {
    /// Underlying SQLx database error.
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),

    /// Domain validation error.
    #[error(transparent)]
    Domain(#[from] DomainError),

    /// Requested record was not found inside the active tenant.
    #[error("record not found: {0}")]
    NotFound(String),

    /// Unique constraint or optimistic concurrency conflict.
    #[error("conflict: {0}")]
    Conflict(String),

    /// Disallowed filter/sort column.
    #[error("invalid query parameter: {0}")]
    InvalidQuery(String),

    /// JSON serialization error.
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl DbError {
    /// Maps a PostgreSQL unique-violation (`23505`) error to `DbError::Conflict`.
    #[must_use]
    pub fn is_unique_violation(err: &sqlx::Error) -> bool {
        matches!(err, sqlx::Error::Database(db) if db.code().as_deref() == Some("23505"))
    }

    /// Maps a PostgreSQL RLS check violation (`42501`) error.
    #[must_use]
    pub fn is_rls_violation(err: &sqlx::Error) -> bool {
        matches!(err, sqlx::Error::Database(db) if db.code().as_deref() == Some("42501"))
    }

    /// Maps a PostgreSQL foreign-key violation (`23503`) error.
    #[must_use]
    pub fn is_fk_violation(err: &sqlx::Error) -> bool {
        matches!(err, sqlx::Error::Database(db) if db.code().as_deref() == Some("23503"))
    }
}
