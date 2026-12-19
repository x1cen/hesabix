//! Legacy `hesabix/arc` PostgreSQL migration CLI library (`Plan 009`, `S7`).
//!
//! Enforces strictly read-only legacy DB access, fail-closed polymorphic JSON
//! permission normalization, deterministic UUIDv7 mapping, cross-tenant FK
//! corruption checks, resumable batch checkpoints, and exact zero-diff trial
//! balance parity verification.

#![forbid(unsafe_code)]

pub mod checkpoints;
pub mod cli;
pub mod enums;
pub mod id_map;
pub mod loader;
pub mod parity;
pub mod permissions;
pub mod report;
pub mod validate;

/// Structured error type for migration runs.
#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    /// Invalid CLI arguments.
    #[error("cli error: {0}")]
    Cli(String),
    /// Database error from `hesabix-db-pg` / `sqlx`.
    #[error("database error: {0}")]
    Db(#[from] hesabix_db_pg::DbError),
    /// Raw SQLx error.
    #[error("sqlx error: {0}")]
    Sqlx(#[from] hesabix_db_pg::sqlx::Error),
    /// Validation failure (cross-tenant FK corruption or unbalanced document).
    #[error("validation failed with {0} blocking issue(s)")]
    ValidationFailed(usize),
    /// Mandatory zero-diff parity gate failed.
    #[error("parity check failed with {0} mismatch(es)")]
    ParityFailed(usize),
    /// Filesystem / report I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON serialization error.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}
