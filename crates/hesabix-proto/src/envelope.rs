//! Standard response envelopes and pagination DTOs for `/api/v2/*`.

use crate::i18n::MessageKey;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Uniform success response envelope.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApiSuccess<T> {
    /// Always `true` on success responses.
    pub success: bool,
    /// Endpoint payload.
    pub data: T,
    /// Correlation request identifier.
    pub request_id: String,
}

impl<T> ApiSuccess<T> {
    /// Wraps a payload into a standard success envelope.
    #[must_use]
    pub fn new(data: T, request_id: impl Into<String>) -> Self {
        Self {
            success: true,
            data,
            request_id: request_id.into(),
        }
    }
}

/// Uniform error response envelope.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApiError {
    /// Always `false` on error responses.
    pub success: bool,
    /// Machine-readable error code.
    pub error_code: String,
    /// Localized translation key.
    pub message_key: MessageKey,
    /// Localized human-readable message.
    pub message: String,
    /// Optional structured error details (never secrets or stack traces).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
    /// Correlation request identifier.
    pub request_id: String,
}

/// Cursor or offset pagination query parameters.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, ToSchema)]
pub struct PageRequest {
    /// Zero-based page offset.
    pub offset: Option<i64>,
    /// Maximum rows per page (clamped server-side to `1..=500`).
    pub limit: Option<i64>,
}

/// Paginated list response payload.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PageResponse<T> {
    /// Returned page items.
    pub items: Vec<T>,
    /// Total count when known.
    pub total: i64,
    /// Offset applied.
    pub offset: i64,
    /// Limit applied.
    pub limit: i64,
}
