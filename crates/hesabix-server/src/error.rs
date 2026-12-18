//! HTTP error mapping producing uniform localized `ApiError` JSON envelopes.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use hesabix_auth::AuthError;
use hesabix_core::error::DomainError;
use hesabix_db_pg::DbError;
use hesabix_proto::envelope::ApiError;
use hesabix_proto::i18n::{Locale, MessageKey};

/// Server error carrying HTTP status, code, localized key, and request ID.
#[derive(Debug)]
pub struct AppError {
    /// HTTP status code.
    pub status: StatusCode,
    /// Machine-readable error code.
    pub code: &'static str,
    /// Localized translation key.
    pub key: MessageKey,
    /// Safe message (zero secrets or SQL details).
    pub detail: String,
    /// Correlation request ID.
    pub request_id: String,
    /// Preferred locale.
    pub locale: Locale,
}

impl AppError {
    /// Constructs a new `AppError`.
    #[must_use]
    pub fn new(
        status: StatusCode,
        code: &'static str,
        key: MessageKey,
        detail: impl Into<String>,
        request_id: impl Into<String>,
        locale: Locale,
    ) -> Self {
        Self {
            status,
            code,
            key,
            detail: detail.into(),
            request_id: request_id.into(),
            locale,
        }
    }

    /// Maps an `AuthError` safely without leaking internals.
    #[must_use]
    pub fn from_auth(err: AuthError, request_id: &str, locale: Locale) -> Self {
        match err {
            AuthError::InvalidCredentials => Self::new(
                StatusCode::UNAUTHORIZED,
                "INVALID_CREDENTIALS",
                MessageKey::InvalidCredentials,
                MessageKey::InvalidCredentials.text(locale),
                request_id,
                locale,
            ),
            AuthError::InvalidToken | AuthError::TokenReuseDetected => Self::new(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                MessageKey::Unauthorized,
                MessageKey::Unauthorized.text(locale),
                request_id,
                locale,
            ),
            AuthError::McpTenantMismatch => Self::new(
                StatusCode::FORBIDDEN,
                "MCP_TENANT_MISMATCH",
                MessageKey::Forbidden,
                "mcp key is pinned to another business",
                request_id,
                locale,
            ),
            AuthError::Forbidden(reason) => Self::new(
                StatusCode::FORBIDDEN,
                "FORBIDDEN",
                MessageKey::Forbidden,
                reason,
                request_id,
                locale,
            ),
            AuthError::BusinessUnavailable => Self::new(
                StatusCode::NOT_FOUND,
                "BUSINESS_UNAVAILABLE",
                MessageKey::NotFound,
                MessageKey::NotFound.text(locale),
                request_id,
                locale,
            ),
            AuthError::EgressBlocked(r) => Self::new(
                StatusCode::BAD_REQUEST,
                "EGRESS_BLOCKED",
                MessageKey::ValidationError,
                r,
                request_id,
                locale,
            ),
            AuthError::Db(d) => Self::from_db(d, request_id, locale),
            AuthError::HashingFailed | AuthError::KeyConfig(_) => Self::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                MessageKey::InternalError,
                MessageKey::InternalError.text(locale),
                request_id,
                locale,
            ),
        }
    }

    /// Maps a `DbError` safely without leaking raw SQL errors.
    #[must_use]
    pub fn from_db(err: DbError, request_id: &str, locale: Locale) -> Self {
        match err {
            DbError::NotFound(m) => Self::new(
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                MessageKey::NotFound,
                m,
                request_id,
                locale,
            ),
            DbError::Conflict(m) => Self::new(
                StatusCode::CONFLICT,
                "CONFLICT",
                MessageKey::Conflict,
                m,
                request_id,
                locale,
            ),
            DbError::InvalidQuery(m) => Self::new(
                StatusCode::BAD_REQUEST,
                "INVALID_QUERY",
                MessageKey::ValidationError,
                m,
                request_id,
                locale,
            ),
            DbError::Domain(d) => Self::from_domain(d, request_id, locale),
            DbError::Sqlx(_) | DbError::Serialization(_) => {
                tracing::error!(request_id = %request_id, "database error: {err}");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INTERNAL_ERROR",
                    MessageKey::InternalError,
                    MessageKey::InternalError.text(locale),
                    request_id,
                    locale,
                )
            }
        }
    }

    /// Maps a `DomainError`.
    #[must_use]
    pub fn from_domain(err: DomainError, request_id: &str, locale: Locale) -> Self {
        let (status, code, key) = match err {
            DomainError::UnbalancedDocument { .. } | DomainError::UnbalancedBaseCurrency { .. } => {
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "UNBALANCED_DOCUMENT",
                    MessageKey::UnbalancedDocument,
                )
            }
            DomainError::FiscalYearClosed => (
                StatusCode::CONFLICT,
                "FISCAL_YEAR_CLOSED",
                MessageKey::FiscalYearClosed,
            ),
            DomainError::InsufficientStock { .. } => (
                StatusCode::CONFLICT,
                "INSUFFICIENT_STOCK",
                MessageKey::InsufficientStock,
            ),
            DomainError::PermissionDenied(_) => {
                (StatusCode::FORBIDDEN, "FORBIDDEN", MessageKey::Forbidden)
            }
            _ => (
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
                MessageKey::ValidationError,
            ),
        };
        Self::new(status, code, key, err.to_string(), request_id, locale)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = ApiError {
            success: false,
            error_code: self.code.to_owned(),
            message_key: self.key,
            message: self.detail,
            details: None,
            request_id: self.request_id,
        };
        (self.status, Json(body)).into_response()
    }
}
