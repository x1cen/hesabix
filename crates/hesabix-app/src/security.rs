//! Hardened WebView external-URL allowlist, CSV formula escaping, and safe export filename helpers (`S5`).

use std::path::Path;

/// Validates that an external link uses strictly `https://` and has a non-empty host.
/// Rejects `javascript:`, `file:`, `data:`, `http://`, and loopback URLs (`S5 I1`).
#[must_use]
pub fn is_allowed_external_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return false;
    };
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    !host.is_empty() && host != "localhost" && host != "127.0.0.1" && host != "[::1]"
}

/// Sanitizes an export filename against path traversal (`..`, separators, Windows reserved names) (`S5 I4`).
#[must_use]
pub fn sanitize_export_filename(raw: &str, default_ext: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("export");
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
            _ => '_',
        })
        .collect();
    let trimmed = cleaned.trim_matches(['.', '_']);
    let stem = if trimmed.is_empty() {
        "hesabix_export"
    } else {
        trimmed
    };
    let upper = stem.to_ascii_uppercase();
    let safe = match upper.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "LPT1" => "hesabix_export",
        _ => stem,
    };
    if safe.contains('.') {
        safe.to_owned()
    } else {
        format!("{safe}.{default_ext}")
    }
}

/// Escapes a CSV cell value to neutralize spreadsheet formula injection (`=`, `+`, `-`, `@`, `\t`, `\r`) (`S5 I4`).
#[must_use]
pub fn escape_csv_cell(value: &str) -> String {
    let needs_prefix = matches!(
        value.chars().next(),
        Some('=' | '+' | '-' | '@' | '\t' | '\r')
    );
    let prefixed = if needs_prefix {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    let escaped = prefixed.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

/// Wraps codes, Sheba/IBAN numbers, phones, and signed amounts for safe RTL BiDi isolation.
#[must_use]
pub fn wrap_bdi_ltr(text: &str) -> String {
    format!("<bdi dir=\"ltr\">{text}</bdi>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_filename_and_csv_hardening() {
        assert!(is_allowed_external_url("https://hesabix.ir/docs"));
        assert!(!is_allowed_external_url("http://hesabix.ir"));
        assert!(!is_allowed_external_url("javascript:alert(1)"));
        assert!(!is_allowed_external_url("file:///etc/passwd"));
        assert!(!is_allowed_external_url("https://127.0.0.1:8080/admin"));

        assert_eq!(
            sanitize_export_filename("../../evil.csv", "csv"),
            "evil.csv"
        );
        assert_eq!(sanitize_export_filename("CON", "csv"), "hesabix_export.csv");
        assert_eq!(
            escape_csv_cell("=CMD|' /C calc'!A0"),
            "\"'=CMD|' /C calc'!A0\""
        );
        assert_eq!(
            escape_csv_cell("hello \"world\""),
            "\"hello \"\"world\"\"\""
        );
    }
}
