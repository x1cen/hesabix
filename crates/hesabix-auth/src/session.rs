//! Opaque rotating refresh tokens with automatic token-family reuse revocation (`ADR-009`).

use crate::error::AuthError;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Duration, Utc};
use hesabix_core::ids::{DeviceId, SessionFamilyId, UserId};
use hesabix_db_pg::repos;
use hesabix_db_pg::sqlx::PgPool;
use rand::RngCore;
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};

/// Refresh token lifetime (30 days).
pub const REFRESH_TOKEN_TTL_DAYS: i64 = 30;

/// Computes the SHA-256 hex digest of an opaque secret token.
#[must_use]
pub fn sha256_hex(raw: &str) -> String {
    let digest = Sha256::digest(raw.as_bytes());
    hex::encode(digest)
}

/// Generates a new 32-byte CSPRNG refresh token and its SHA-256 hash.
#[must_use]
pub fn generate_refresh_token() -> (String, String) {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let plaintext = URL_SAFE_NO_PAD.encode(bytes);
    let hash = sha256_hex(&plaintext);
    (plaintext, hash)
}

/// Issues a brand-new session family and returns the opaque refresh token (shown once).
pub async fn create_session(
    pool: &PgPool,
    user_id: UserId,
    device_id: DeviceId,
) -> Result<(SessionFamilyId, String), AuthError> {
    let family_id = SessionFamilyId::new_v7();
    let (plaintext, hash) = generate_refresh_token();
    let expires_at = Utc::now() + Duration::days(REFRESH_TOKEN_TTL_DAYS);
    repos::insert_refresh_session(pool, user_id, family_id, device_id, &hash, expires_at).await?;
    Ok((family_id, plaintext))
}

/// Rotates a refresh token bound to `device_id`.
///
/// If an already-rotated token is presented again, the **entire token family** is revoked
/// immediately (`AuthError::TokenReuseDetected`).
pub async fn rotate_session(
    pool: &PgPool,
    presented_token: &str,
    device_id: DeviceId,
) -> Result<(UserId, SessionFamilyId, String), AuthError> {
    let hash = sha256_hex(presented_token);
    let session = repos::find_refresh_session(pool, &hash)
        .await?
        .ok_or(AuthError::InvalidToken)?;

    if session.revoked_at.is_some() || session.expires_at <= Utc::now() {
        return Err(AuthError::InvalidToken);
    }
    if session.device_id != device_id {
        repos::revoke_refresh_family(pool, session.family_id).await?;
        return Err(AuthError::TokenReuseDetected);
    }
    if session.rotated_at.is_some() {
        // Reuse of an already-rotated refresh token -> revoke entire family!
        repos::revoke_refresh_family(pool, session.family_id).await?;
        return Err(AuthError::TokenReuseDetected);
    }

    repos::mark_refresh_rotated(pool, session.id).await?;
    let (new_plain, new_hash) = generate_refresh_token();
    let expires_at = Utc::now() + Duration::days(REFRESH_TOKEN_TTL_DAYS);
    repos::insert_refresh_session(
        pool,
        session.user_id,
        session.family_id,
        device_id,
        &new_hash,
        expires_at,
    )
    .await?;
    Ok((session.user_id, session.family_id, new_plain))
}
