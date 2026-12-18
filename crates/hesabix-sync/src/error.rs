//! Sync engine error types.

use hesabix_local_db::LocalDbError;
use thiserror::Error;

/// Errors returned by `hesabix-sync`.
#[derive(Debug, Error)]
pub enum SyncError {
    /// Local SQLCipher database error.
    #[error(transparent)]
    LocalDb(#[from] LocalDbError),

    /// HTTP transport error.
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),

    /// Remote server returned `401 Unauthorized` (refresh token needed).
    #[error("authentication required")]
    AuthRequired,

    /// Remote server returned `403` membership revoked — client must lock/wipe vault (`R-19`).
    #[error("membership revoked")]
    MembershipRevoked,

    /// Unexpected non-2xx server status.
    #[error("server error {status}: {body}")]
    Server {
        /// HTTP status code.
        status: u16,
        /// Safe error body.
        body: String,
    },

    /// Serialization error.
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}
