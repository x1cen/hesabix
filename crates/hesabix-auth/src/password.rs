//! Pure Argon2id password hashing (zero legacy `bcrypt` per `ADR-009` & `ADR-015`).

use crate::error::AuthError;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::rngs::OsRng;
use secrecy::{ExposeSecret, SecretString};

/// OWASP-aligned Argon2id parameters (`m=19 MiB, t=2, p=1`).
fn hasher() -> Result<Argon2<'static>, AuthError> {
    let params = Params::new(19_456, 2, 1, None).map_err(|_| AuthError::HashingFailed)?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

/// Hashes a password with Argon2id using a CSPRNG salt.
pub fn hash_password(password: &SecretString) -> Result<String, AuthError> {
    let salt = SaltString::generate(&mut OsRng);
    let h = hasher()?;
    h.hash_password(password.expose_secret().as_bytes(), &salt)
        .map(|ph| ph.to_string())
        .map_err(|_| AuthError::HashingFailed)
}

/// Verifies a password strictly against an Argon2id PHC string.
pub fn verify_password(password: &SecretString, stored_hash: &str) -> Result<bool, AuthError> {
    let parsed = PasswordHash::new(stored_hash).map_err(|_| AuthError::InvalidCredentials)?;
    if parsed.algorithm != argon2::Algorithm::Argon2id.ident() {
        return Ok(false);
    }
    let h = hasher()?;
    Ok(
        h.verify_password(password.expose_secret().as_bytes(), &parsed)
            .is_ok(),
    )
}

/// Runs Argon2id password hashing on a blocking worker pool so Tokio workers never stall.
pub async fn hash_password_async(password: SecretString) -> Result<String, AuthError> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|_| AuthError::HashingFailed)?
}

/// Runs Argon2id password verification on a blocking worker pool.
pub async fn verify_password_async(
    password: SecretString,
    stored_hash: String,
) -> Result<bool, AuthError> {
    tokio::task::spawn_blocking(move || verify_password(&password, &stored_hash))
        .await
        .map_err(|_| AuthError::HashingFailed)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argon2id_roundtrip_and_rejection() -> Result<(), AuthError> {
        let pw = SecretString::from("Str0ng-P@ssw0rd-حسابیکس!");
        let wrong = SecretString::from("WrongPassword");
        let h = hash_password(&pw)?;
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password(&pw, &h)?);
        assert!(!verify_password(&wrong, &h)?);
        // Reject non-Argon2id hashes cleanly (zero bcrypt fallback per ADR-015).
        assert!(verify_password(&pw, "$2b$12$invalidhashhere").is_err());
        Ok(())
    }
}
