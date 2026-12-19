//! Non-secret client configuration (custom server URL + white-label brand name & logo)
//! persisted as JSON in the client data directory (never stores tokens, PINs, or passphrases).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use hesabix_proto::branding::{
    DEFAULT_BRAND_NAME, MAX_LOGO_BYTES, validate_brand_name, validate_logo_bytes,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const CLIENT_CONFIG_FILE: &str = "client_config.json";

/// Non-secret desktop client configuration for custom server URL and white-label branding.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClientConfig {
    /// Optional custom Hesabix server URL (normalized without trailing slash).
    #[serde(default)]
    pub server_url: String,
    /// Custom or default brand display name.
    #[serde(default = "default_brand_name")]
    pub brand_name: String,
    /// Optional validated raster logo MIME type (`image/png`, `image/jpeg`, `image/webp`).
    #[serde(default)]
    pub logo_mime: Option<String>,
    /// Optional standard Base64-encoded logo bytes.
    #[serde(default)]
    pub logo_base64: Option<String>,
}

fn default_brand_name() -> String {
    DEFAULT_BRAND_NAME.to_owned()
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            server_url: String::new(),
            brand_name: DEFAULT_BRAND_NAME.to_owned(),
            logo_mime: None,
            logo_base64: None,
        }
    }
}

/// Returns the path to `client_config.json` inside `base_dir`.
#[must_use]
pub fn client_config_path(base_dir: &Path) -> PathBuf {
    base_dir.join(CLIENT_CONFIG_FILE)
}

/// Loads `client_config.json`, returning defaults when absent or unreadable.
#[must_use]
pub fn load_client_config(base_dir: &Path) -> ClientConfig {
    let path = client_config_path(base_dir);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return ClientConfig::default();
    };
    let Ok(mut cfg) = serde_json::from_str::<ClientConfig>(&raw) else {
        return ClientConfig::default();
    };
    cfg.brand_name =
        validate_brand_name(&cfg.brand_name).unwrap_or_else(|_| DEFAULT_BRAND_NAME.to_owned());
    cfg.server_url = cfg.server_url.trim().trim_end_matches('/').to_owned();
    if let (Some(mime), Some(b64)) = (cfg.logo_mime.as_deref(), cfg.logo_base64.as_deref()) {
        if decode_logo_bytes(mime, b64).is_err() {
            cfg.logo_mime = None;
            cfg.logo_base64 = None;
        }
    } else {
        cfg.logo_mime = None;
        cfg.logo_base64 = None;
    }
    cfg
}

/// Atomically writes `client_config.json` (never stores credentials).
pub fn save_client_config(base_dir: &Path, cfg: &ClientConfig) -> Result<(), String> {
    std::fs::create_dir_all(base_dir).map_err(|e| format!("failed to create config dir: {e}"))?;
    let path = client_config_path(base_dir);
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("failed to serialize client config: {e}"))?;
    let tmp = base_dir.join(format!("{CLIENT_CONFIG_FILE}.tmp"));
    std::fs::write(&tmp, json).map_err(|e| format!("failed to write client config: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("failed to commit client config: {e}"))?;
    Ok(())
}

/// Reads and strictly validates a raster logo file (`PNG`/`JPEG`/`WebP`, `<= 256 KiB`).
///
/// Returns `(canonical_mime, standard_base64)`.
pub fn load_logo_file(path: &Path) -> Result<(String, String), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read logo file: {e}"))?;
    if meta.len() > MAX_LOGO_BYTES as u64 {
        return Err("logo file exceeds maximum allowed size of 256 KiB".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("failed to read logo file: {e}"))?;
    let mime = validate_logo_bytes(None, &bytes).map_err(str::to_owned)?;
    Ok((mime.to_owned(), BASE64_STANDARD.encode(&bytes)))
}

/// Decodes and validates a stored `(mime, base64)` logo pair.
pub fn decode_logo_bytes(mime: &str, b64: &str) -> Result<(String, Vec<u8>), String> {
    let bytes = BASE64_STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("invalid base64 logo: {e}"))?;
    let canonical = validate_logo_bytes(Some(mime), &bytes).map_err(str::to_owned)?;
    Ok((canonical.to_owned(), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY_PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R',
    ];

    #[test]
    fn client_config_roundtrip_and_logo_file_validation() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = std::env::temp_dir().join(format!("hbx-brand-cfg-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir)?;

        let png_path = dir.join("logo.png");
        let svg_path = dir.join("logo.svg");
        std::fs::write(&png_path, TINY_PNG)?;
        std::fs::write(&svg_path, b"<svg xmlns='http://www.w3.org/2000/svg'/>")?;

        let (mime, b64) = load_logo_file(&png_path)?;
        assert_eq!(mime, "image/png");
        assert!(load_logo_file(&svg_path).is_err());

        let cfg = ClientConfig {
            server_url: "https://erp.company.ir".to_owned(),
            brand_name: "آریا حساب".to_owned(),
            logo_mime: Some(mime.clone()),
            logo_base64: Some(b64.clone()),
        };
        save_client_config(&dir, &cfg)?;
        let loaded = load_client_config(&dir);
        assert_eq!(loaded, cfg);

        let (dmime, dbytes) = decode_logo_bytes(&mime, &b64)?;
        assert_eq!(dmime, "image/png");
        assert_eq!(dbytes, TINY_PNG);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
