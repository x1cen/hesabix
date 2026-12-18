//! Auth, session, and API/MCP key wire DTOs.

use chrono::{DateTime, Utc};
use hesabix_core::ids::{ApiKeyId, BusinessId, DeviceId, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// User registration request.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RegisterRequest {
    /// Email address (optional if mobile is supplied).
    pub email: Option<String>,
    /// Mobile phone number (optional if email is supplied).
    pub mobile: Option<String>,
    /// Plaintext password (never logged).
    pub password: String,
    /// First name.
    pub first_name: Option<String>,
    /// Last name.
    pub last_name: Option<String>,
    /// Client device identifier.
    pub device_id: DeviceId,
}

/// User login request.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LoginRequest {
    /// Email or mobile identifier.
    pub identifier: String,
    /// Plaintext password (never logged).
    pub password: String,
    /// Client device identifier.
    pub device_id: DeviceId,
}

/// Token refresh request.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RefreshRequest {
    /// Opaque refresh token.
    pub refresh_token: String,
    /// Bound client device identifier.
    pub device_id: DeviceId,
}

/// Issued token pair response.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TokenPairResponse {
    /// Short-lived Ed25519 bearer access token.
    pub access_token: String,
    /// Rotating opaque refresh token.
    pub refresh_token: String,
    /// Token type (`Bearer`).
    pub token_type: String,
    /// Access token TTL in seconds.
    pub expires_in_secs: i64,
    /// Authenticated user profile summary.
    pub user: UserSummaryDto,
}

/// Safe public user profile summary (never includes password hash).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UserSummaryDto {
    /// User UUIDv7.
    pub id: UserId,
    /// Email address.
    pub email: Option<String>,
    /// Mobile phone.
    pub mobile: Option<String>,
    /// First name.
    pub first_name: Option<String>,
    /// Last name.
    pub last_name: Option<String>,
    /// Account creation timestamp (UTC).
    pub created_at: DateTime<Utc>,
}

/// Request to create a personal or tenant-pinned MCP API key.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateApiKeyRequest {
    /// Key label.
    pub name: String,
    /// `personal` or `mcp`.
    pub key_type: String,
    /// Required when `key_type == "mcp"`; locks key to one tenant forever.
    pub business_id: Option<BusinessId>,
    /// Optional expiration timestamp (UTC).
    pub expires_at: Option<DateTime<Utc>>,
}

/// API key creation response (plaintext secret shown exactly once).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateApiKeyResponse {
    /// Key identifier.
    pub id: ApiKeyId,
    /// Plaintext secret (`ak_live_...` or `ak_mcp_...`).
    pub api_key: String,
    /// Key type.
    pub key_type: String,
    /// Pinned tenant for MCP keys.
    pub business_id: Option<BusinessId>,
}

/// Health check response payload.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HealthResponse {
    /// Service status (`ok`).
    pub status: String,
    /// Service version.
    pub version: String,
}
