//! Personal (`ak_live_`) and tenant-pinned MCP (`ak_mcp_`) API keys (`R-11`).

use crate::error::AuthError;
use crate::session::sha256_hex;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use hesabix_core::ids::{ApiKeyId, BusinessId, UserId};
use hesabix_db_pg::repos;
use hesabix_db_pg::sqlx::PgPool;
use rand::RngCore;
use rand::rngs::OsRng;
use subtle::ConstantTimeEq;

/// Verified API key identity.
#[derive(Debug, Clone)]
pub struct VerifiedApiKey {
    /// Key ID.
    pub id: ApiKeyId,
    /// Owning user.
    pub user_id: UserId,
    /// `personal` or `mcp`.
    pub key_type: String,
    /// Pinned tenant business ID (`Some` mandatory for `mcp` keys).
    pub pinned_business_id: Option<BusinessId>,
}

/// Generates a new API key with the appropriate prefix and returns `(plaintext_once, sha256_hash)`.
#[must_use]
pub fn generate_api_key(key_type: &str) -> (String, String) {
    let prefix = if key_type == "mcp" {
        "ak_mcp_"
    } else {
        "ak_live_"
    };
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let plaintext = format!("{prefix}{}", URL_SAFE_NO_PAD.encode(bytes));
    let hash = sha256_hex(&plaintext);
    (plaintext, hash)
}

/// Persists a newly generated API key (enforcing mandatory `business_id` for `mcp` keys).
pub async fn create_api_key(
    pool: &PgPool,
    user_id: UserId,
    name: &str,
    key_type: &str,
    business_id: Option<BusinessId>,
    expires_at: Option<DateTime<Utc>>,
) -> Result<(ApiKeyId, String), AuthError> {
    if key_type != "personal" && key_type != "mcp" {
        return Err(AuthError::KeyConfig(
            "key_type must be personal or mcp".to_owned(),
        ));
    }
    if key_type == "mcp" && business_id.is_none() {
        return Err(AuthError::KeyConfig(
            "mcp key requires business_id".to_owned(),
        ));
    }
    let id = ApiKeyId::new_v7();
    let (plaintext, hash) = generate_api_key(key_type);
    repos::insert_api_key(
        pool,
        repos::NewApiKey {
            id,
            user_id,
            key_hash: &hash,
            key_type,
            business_id,
            name,
            expires_at,
        },
    )
    .await?;
    Ok((id, plaintext))
}

/// Verifies a presented API key using constant-time hash comparison.
pub async fn verify_api_key(pool: &PgPool, raw_key: &str) -> Result<VerifiedApiKey, AuthError> {
    let hash = sha256_hex(raw_key.trim());
    let row = repos::find_api_key_by_hash(pool, &hash)
        .await?
        .ok_or(AuthError::InvalidToken)?;
    let matches: bool = row.key_hash.as_bytes().ct_eq(hash.as_bytes()).into();
    if !matches {
        return Err(AuthError::InvalidToken);
    }
    if row.revoked_at.is_some() {
        return Err(AuthError::InvalidToken);
    }
    if let Some(exp) = row.expires_at
        && exp <= Utc::now()
    {
        return Err(AuthError::InvalidToken);
    }
    if row.key_type == "mcp" && row.business_id.is_none() {
        return Err(AuthError::McpTenantMismatch);
    }
    Ok(VerifiedApiKey {
        id: row.id,
        user_id: row.user_id,
        key_type: row.key_type,
        pinned_business_id: row.business_id,
    })
}
