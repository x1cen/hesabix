//! Error types for encrypted local SQLCipher storage.

use thiserror::Error;

/// Errors returned by `hesabix-local-db`.
#[derive(Debug, Error)]
pub enum LocalDbError {
    /// Underlying SQLite / SQLCipher error.
    #[error("local database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// Filesystem I/O error.
    #[error("vault I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// OS keystore or passphrase unlock error (never falls back to plaintext!).
    #[error("encryption key unavailable: {0}")]
    KeyUnavailable(String),

    /// Serialization error.
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// Core domain validation error.
    #[error(transparent)]
    Domain(#[from] hesabix_core::error::DomainError),

    /// Requested local record not found.
    #[error("local record not found: {0}")]
    NotFound(String),
}
