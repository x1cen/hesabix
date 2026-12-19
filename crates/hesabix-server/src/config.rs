//! Fail-fast server configuration loaded from environment variables.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use hesabix_proto::branding::{DEFAULT_BRAND_NAME, validate_brand_name, validate_logo_bytes};
use ipnet::IpNet;
use std::net::SocketAddr;
use std::str::FromStr;

/// Runtime configuration for `hesabix-server`.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// PostgreSQL connection URL (`hesabix_app` `NOBYPASSRLS` role in production).
    pub database_url: String,
    /// Socket address to bind HTTP server on.
    pub bind_addr: SocketAddr,
    /// Optional PKCS#8 Ed25519 private key PEM (if omitted in dev mode, ephemeral key generated).
    pub ed25519_private_key_pem: Option<String>,
    /// Active JWT key ID (`kid`).
    pub ed25519_kid: String,
    /// Trusted reverse-proxy CIDRs allowed to supply `X-Forwarded-For`.
    pub trusted_proxy_cidrs: Vec<IpNet>,
    /// Max request body bytes (`1 MiB` default).
    pub max_body_bytes: usize,
    /// Max PostgreSQL pool connections.
    pub max_db_connections: u32,
    /// Default white-label brand name loaded from `BRAND_NAME`.
    pub brand_name: String,
    /// Optional default brand logo MIME type (`image/png`, `image/jpeg`, `image/webp`).
    pub brand_logo_mime: Option<String>,
    /// Optional default brand logo raw bytes loaded from `BRAND_LOGO_PATH` or `BRAND_LOGO_BASE64`.
    pub brand_logo_bytes: Option<Vec<u8>>,
}

impl ServerConfig {
    /// Reads configuration from environment variables, failing closed on missing `DATABASE_URL`
    /// or malformed values.
    pub fn from_env() -> Result<Self, String> {
        let database_url =
            std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL is required".to_owned())?;
        let bind_raw = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());
        let bind_addr = SocketAddr::from_str(&bind_raw)
            .map_err(|e| format!("invalid BIND_ADDR '{bind_raw}': {e}"))?;
        let ed25519_private_key_pem = std::env::var("ED25519_PRIVATE_KEY_PEM").ok();
        let ed25519_kid = std::env::var("ED25519_KID").unwrap_or_else(|_| "k1".to_owned());
        let trusted_proxy_cidrs = std::env::var("TRUSTED_PROXY_CIDRS")
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .map(|s| IpNet::from_str(s.trim()).map_err(|e| format!("bad CIDR '{s}': {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        let max_body_bytes = std::env::var("MAX_BODY_BYTES")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1_048_576);
        let max_db_connections = std::env::var("MAX_DB_CONNECTIONS")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(16);

        let brand_name = match std::env::var("BRAND_NAME") {
            Ok(raw) if !raw.trim().is_empty() => {
                validate_brand_name(&raw).map_err(|e| format!("invalid BRAND_NAME: {e}"))?
            }
            _ => DEFAULT_BRAND_NAME.to_owned(),
        };

        let declared_mime = std::env::var("BRAND_LOGO_MIME")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let logo_path = std::env::var("BRAND_LOGO_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let logo_b64 = std::env::var("BRAND_LOGO_BASE64")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let (brand_logo_mime, brand_logo_bytes) = if let Some(path) = logo_path {
            let bytes = std::fs::read(&path)
                .map_err(|e| format!("failed to read BRAND_LOGO_PATH '{path}': {e}"))?;
            let mime = validate_logo_bytes(declared_mime.as_deref(), &bytes)
                .map_err(|e| format!("invalid BRAND_LOGO_PATH '{path}': {e}"))?;
            (Some(mime.to_owned()), Some(bytes))
        } else if let Some(b64) = logo_b64 {
            let bytes = BASE64_STANDARD
                .decode(b64.trim())
                .map_err(|e| format!("invalid BRAND_LOGO_BASE64: {e}"))?;
            let mime = validate_logo_bytes(declared_mime.as_deref(), &bytes)
                .map_err(|e| format!("invalid BRAND_LOGO_BASE64: {e}"))?;
            (Some(mime.to_owned()), Some(bytes))
        } else {
            (None, None)
        };

        Ok(Self {
            database_url,
            bind_addr,
            ed25519_private_key_pem,
            ed25519_kid,
            trusted_proxy_cidrs,
            max_body_bytes,
            max_db_connections,
            brand_name,
            brand_logo_mime,
            brand_logo_bytes,
        })
    }
}
