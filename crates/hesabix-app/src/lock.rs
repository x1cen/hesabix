//! Optional local PIN screen lock (Argon2id-hashed) protecting cached offline vaults (`S5 I5`).

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::rngs::OsRng;
use secrecy::{ExposeSecret, SecretString};

/// Hashes a user-chosen local lock PIN using Argon2id.
pub fn hash_local_pin(pin: &SecretString) -> Result<String, String> {
    if pin.expose_secret().chars().count() < 4 {
        return Err("PIN must be at least 4 characters".to_owned());
    }
    let salt = SaltString::generate(&mut OsRng);
    let params = Params::new(19_456, 2, 1, None).map_err(|e| e.to_string())?;
    let h = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    h.hash_password(pin.expose_secret().as_bytes(), &salt)
        .map(|p| p.to_string())
        .map_err(|e| e.to_string())
}

/// Verifies a local lock PIN against its stored Argon2id PHC string.
pub fn verify_local_pin(pin: &SecretString, stored_hash: &str) -> Result<bool, String> {
    let parsed = PasswordHash::new(stored_hash).map_err(|e| e.to_string())?;
    let params = Params::new(19_456, 2, 1, None).map_err(|e| e.to_string())?;
    let h = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    Ok(h.verify_password(pin.expose_secret().as_bytes(), &parsed)
        .is_ok())
}
