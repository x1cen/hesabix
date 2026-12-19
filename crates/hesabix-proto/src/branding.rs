//! White-label branding DTOs and strict image/name validation shared across
//! server, web portal, Android, and desktop clients.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Default product brand name when no custom brand is configured.
pub const DEFAULT_BRAND_NAME: &str = "Hesabix";

/// Maximum allowed brand display name length in Unicode scalar values.
pub const MAX_BRAND_NAME_LEN: usize = 80;

/// Maximum allowed decoded logo file size in bytes (256 KiB).
pub const MAX_LOGO_BYTES: usize = 262_144;

/// Effective branding payload returned by server APIs and consumed by clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct BrandingDto {
    /// Custom or default brand display name.
    pub brand_name: String,
    /// Validated raster image MIME type (`image/png`, `image/jpeg`, or `image/webp`).
    pub logo_mime: Option<String>,
    /// Standard Base64-encoded logo bytes when present.
    pub logo_base64: Option<String>,
    /// Convenience relative URL to stream the binary logo (e.g., `/api/v2/branding/logo`).
    pub logo_url: Option<String>,
    /// Last update timestamp (UTC) when stored in PostgreSQL.
    pub updated_at: Option<DateTime<Utc>>,
}

impl Default for BrandingDto {
    fn default() -> Self {
        Self {
            brand_name: DEFAULT_BRAND_NAME.to_owned(),
            logo_mime: None,
            logo_base64: None,
            logo_url: None,
            updated_at: None,
        }
    }
}

/// Request payload to update instance-wide or per-business branding.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateBrandingRequest {
    /// Custom brand display name (1..=80 characters after trimming).
    pub brand_name: String,
    /// Optional declared raster MIME type (`image/png`, `image/jpeg`, or `image/webp`).
    pub logo_mime: Option<String>,
    /// Optional standard Base64-encoded PNG/JPEG/WebP logo bytes (`<= 256 KiB` decoded).
    pub logo_base64: Option<String>,
    /// When `true`, removes any stored custom logo.
    #[serde(default)]
    pub clear_logo: bool,
}

/// Validates and normalizes a brand display name.
///
/// Strips control characters, trims surrounding whitespace, and enforces `1..=MAX_BRAND_NAME_LEN`.
pub fn validate_brand_name(raw: &str) -> Result<String, &'static str> {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Err("brand name must not be empty");
    }
    if trimmed.chars().count() > MAX_BRAND_NAME_LEN {
        return Err("brand name must be at most 80 characters");
    }
    Ok(trimmed.to_owned())
}

/// Validates raster logo bytes using strict magic-byte inspection (PNG, JPEG, WebP only).
///
/// SVG and other active document formats are explicitly rejected to prevent stored XSS.
pub fn validate_logo_bytes(
    declared_mime: Option<&str>,
    bytes: &[u8],
) -> Result<&'static str, &'static str> {
    if bytes.is_empty() {
        return Err("logo file must not be empty");
    }
    if bytes.len() > MAX_LOGO_BYTES {
        return Err("logo file exceeds maximum allowed size of 256 KiB");
    }
    let detected = if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return Err("logo must be a valid PNG, JPEG, or WebP image (SVG is not allowed)");
    };

    if let Some(raw_mime) = declared_mime {
        let normalized = raw_mime.trim().to_ascii_lowercase();
        if !normalized.is_empty() {
            let canonical = if normalized == "image/jpg" {
                "image/jpeg"
            } else {
                normalized.as_str()
            };
            if canonical != detected {
                return Err("declared logo MIME type does not match image magic bytes");
            }
        }
    }
    Ok(detected)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY_PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R',
    ];

    #[test]
    fn brand_name_validation_trims_and_enforces_bounds() {
        assert_eq!(
            validate_brand_name("  حسابداری\tآریا \n"),
            Ok("حسابداریآریا".to_owned())
        );
        assert_eq!(
            validate_brand_name("  Hesabix ERP  "),
            Ok("Hesabix ERP".to_owned())
        );
        assert!(validate_brand_name("   \n\t ").is_err());
        let too_long = "ا".repeat(MAX_BRAND_NAME_LEN + 1);
        assert!(validate_brand_name(&too_long).is_err());
    }

    #[test]
    fn logo_validation_accepts_raster_and_rejects_svg_or_oversize() {
        assert_eq!(validate_logo_bytes(None, TINY_PNG), Ok("image/png"));
        assert_eq!(
            validate_logo_bytes(Some("image/png"), TINY_PNG),
            Ok("image/png")
        );
        assert!(validate_logo_bytes(Some("image/jpeg"), TINY_PNG).is_err());

        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        assert_eq!(
            validate_logo_bytes(Some("image/jpg"), &jpeg),
            Ok("image/jpeg")
        );

        let webp = b"RIFF\x18\x00\x00\x00WEBPVP8 ";
        assert_eq!(
            validate_logo_bytes(Some("image/webp"), webp),
            Ok("image/webp")
        );

        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
        assert!(validate_logo_bytes(Some("image/svg+xml"), svg).is_err());
        assert!(validate_logo_bytes(None, b"<html>hi</html>").is_err());
        assert!(validate_logo_bytes(None, &[]).is_err());

        let oversized = vec![0x89u8; MAX_LOGO_BYTES + 1];
        assert!(validate_logo_bytes(None, &oversized).is_err());
    }
}
