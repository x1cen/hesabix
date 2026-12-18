//! Ed25519 (EdDSA) JWT access token signing and verification with `kid` rotation (`ADR-009`).

use crate::error::AuthError;
use chrono::{Duration, Utc};
use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::{EncodePrivateKey, EncodePublicKey};
use hesabix_core::ids::{DeviceId, SessionFamilyId, UserId};
use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, decode_header, encode,
};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// Access token lifetime (15 minutes).
pub const ACCESS_TOKEN_TTL_SECS: i64 = 900;

/// Ed25519 JWT claims.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccessClaims {
    /// Subject user UUIDv7.
    pub sub: UserId,
    /// Unique token ID.
    pub jti: Uuid,
    /// Session family ID.
    pub sid: SessionFamilyId,
    /// Bound client device ID.
    pub dev: DeviceId,
    /// Issued-at Unix seconds.
    pub iat: i64,
    /// Expiration Unix seconds.
    pub exp: i64,
}

/// Ed25519 key ring supporting seamless `kid` rotation.
pub struct JwtKeyRing {
    active_kid: String,
    encoding: EncodingKey,
    verifiers: HashMap<String, DecodingKey>,
}

impl JwtKeyRing {
    /// Builds a key ring from PKCS#8 Ed25519 private key PEM and optional previous public keys.
    pub fn from_pem(
        active_kid: impl Into<String>,
        private_pem: &str,
        extra_public_pems: &[(String, String)],
    ) -> Result<Self, AuthError> {
        let kid = active_kid.into();
        let encoding = EncodingKey::from_ed_pem(private_pem.as_bytes())
            .map_err(|e| AuthError::KeyConfig(e.to_string()))?;

        // Derive matching public key from private PEM via ed25519-dalek.
        use ed25519_dalek::pkcs8::DecodePrivateKey;
        let sk = SigningKey::from_pkcs8_pem(private_pem)
            .map_err(|e| AuthError::KeyConfig(e.to_string()))?;
        let pub_pem = sk
            .verifying_key()
            .to_public_key_pem(Default::default())
            .map_err(|e| AuthError::KeyConfig(e.to_string()))?;
        let active_dec = DecodingKey::from_ed_pem(pub_pem.as_bytes())
            .map_err(|e| AuthError::KeyConfig(e.to_string()))?;

        let mut verifiers = HashMap::new();
        verifiers.insert(kid.clone(), active_dec);
        for (k, pem) in extra_public_pems {
            let dec = DecodingKey::from_ed_pem(pem.as_bytes())
                .map_err(|e| AuthError::KeyConfig(e.to_string()))?;
            verifiers.insert(k.clone(), dec);
        }

        Ok(Self {
            active_kid: kid,
            encoding,
            verifiers,
        })
    }

    /// Generates an ephemeral Ed25519 key ring for development or automated testing.
    pub fn generate_ephemeral(kid: impl Into<String>) -> Result<Self, AuthError> {
        use rand::RngCore;
        use zeroize::Zeroize;
        let mut raw = [0u8; 32];
        OsRng.fill_bytes(&mut raw);
        let sk = SigningKey::from_bytes(&raw);
        raw.zeroize();
        let priv_pem = sk
            .to_pkcs8_pem(Default::default())
            .map_err(|e| AuthError::KeyConfig(e.to_string()))?;
        Self::from_pem(kid, &priv_pem, &[])
    }

    /// Signs a short-lived EdDSA access token.
    pub fn sign_access_token(
        &self,
        user_id: UserId,
        family_id: SessionFamilyId,
        device_id: DeviceId,
    ) -> Result<String, AuthError> {
        let now = Utc::now();
        let exp = now + Duration::seconds(ACCESS_TOKEN_TTL_SECS);
        let claims = AccessClaims {
            sub: user_id,
            jti: Uuid::now_v7(),
            sid: family_id,
            dev: device_id,
            iat: now.timestamp(),
            exp: exp.timestamp(),
        };
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.active_kid.clone());
        encode(&header, &claims, &self.encoding).map_err(|_| AuthError::InvalidToken)
    }

    /// Verifies a bearer JWT strictly requiring `alg == EdDSA` and a known `kid`.
    pub fn verify_access_token(&self, token: &str) -> Result<AccessClaims, AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
        if header.alg != Algorithm::EdDSA {
            return Err(AuthError::InvalidToken);
        }
        let kid = header.kid.ok_or(AuthError::InvalidToken)?;
        let key = self.verifiers.get(&kid).ok_or(AuthError::InvalidToken)?;
        let mut validation = Validation::new(Algorithm::EdDSA);
        validation.validate_exp = true;
        validation.leeway = 10;
        let data =
            decode::<AccessClaims>(token, key, &validation).map_err(|_| AuthError::InvalidToken)?;
        Ok(data.claims)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eddsa_roundtrip_and_alg_confusion_rejected() -> Result<(), AuthError> {
        let ring = JwtKeyRing::generate_ephemeral("k1")?;
        let token = ring.sign_access_token(
            UserId::new_v7(),
            SessionFamilyId::new_v7(),
            DeviceId::new_v7(),
        )?;
        let claims = ring.verify_access_token(&token)?;
        assert!(claims.exp > claims.iat);

        // Reject unsigned `alg: none` token.
        let fake = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIiwia2lkIjoiazEifQ.e30.";
        assert!(ring.verify_access_token(fake).is_err());

        // Reject unknown `kid`.
        let other = JwtKeyRing::generate_ephemeral("k2")?;
        let other_tok = other.sign_access_token(
            UserId::new_v7(),
            SessionFamilyId::new_v7(),
            DeviceId::new_v7(),
        )?;
        assert!(ring.verify_access_token(&other_tok).is_err());
        Ok(())
    }
}
