//! Authentication, authorization, firewall, and egress errors for `hesabix-auth`.

use hesabix_db_pg::DbError;
use thiserror::Error;

/// Error type returned across `hesabix-auth`.
#[derive(Debug, Error)]
pub enum AuthError {
    /// Invalid username/password or malformed credential.
    #[error("invalid credentials")]
    InvalidCredentials,

    /// Token expired, malformed, or wrong algorithm/signature.
    #[error("invalid or expired token")]
    InvalidToken,

    /// Refresh token reuse detected — entire token family revoked.
    #[error("refresh token reuse detected")]
    TokenReuseDetected,

    /// User lacks access to the requested business or membership expired.
    #[error("forbidden: {0}")]
    Forbidden(String),

    /// MCP key attempted to access a different business than its pinned tenant (`R-11`).
    #[error("mcp key is pinned to another business")]
    McpTenantMismatch,

    /// Requested business does not exist or is soft-deleted.
    #[error("business not found or deleted")]
    BusinessUnavailable,

    /// Outbound host blocked by connect-time SSRF egress policy (`R-12`).
    #[error("egress blocked: {0}")]
    EgressBlocked(String),

    /// Password hashing failure.
    #[error("password hashing failed")]
    HashingFailed,

    /// Cryptographic key configuration error.
    #[error("key configuration error: {0}")]
    KeyConfig(String),

    /// Underlying database error.
    #[error(transparent)]
    Db(#[from] DbError),
}
