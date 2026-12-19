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

fn is_rfc1918_or_local_host(host: &str) -> bool {
    if matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "10.0.2.2") {
        return true;
    }
    let mut parts = host.split('.');
    let (Some(a), Some(b), Some(c), Some(d), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return false;
    };
    let (Ok(o1), Ok(o2), Ok(_o3), Ok(_o4)) = (
        a.parse::<u8>(),
        b.parse::<u8>(),
        c.parse::<u8>(),
        d.parse::<u8>(),
    ) else {
        return false;
    };
    o1 == 10 || (o1 == 192 && o2 == 168) || (o1 == 172 && (16..=31).contains(&o2))
}

/// Validates and normalizes a user-configured custom Hesabix server URL for app sync/branding.
///
/// Allows any valid `https://` endpoint (including custom ports and subpaths like `/hesabix`),
/// and permits `http://` strictly for loopback (`localhost`, `127.0.0.1`, `[::1]`, `10.0.2.2`)
/// or RFC1918 private LAN IPv4 addresses. Rejects embedded credentials, queries, fragments,
/// control characters, and public cleartext `http://` URLs.
pub fn normalize_custom_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("server URL must not be empty".to_owned());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("server URL must not contain whitespace or control characters".to_owned());
    }
    if trimmed.contains('?') || trimmed.contains('#') {
        return Err("server URL must not contain query parameters or fragments".to_owned());
    }

    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        ("http", r)
    } else {
        return Err(
            "server URL must start with https:// (or http:// for localhost/LAN)".to_owned(),
        );
    };

    let (authority, path_suffix) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].trim_end_matches('/')),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return Err("server URL must include a host".to_owned());
    }
    if authority.contains('@') {
        return Err("server URL must not contain embedded credentials".to_owned());
    }

    let (host, port_opt) = if authority.starts_with('[') {
        let Some(end_bracket) = authority.find(']') else {
            return Err("malformed IPv6 host in server URL".to_owned());
        };
        let ipv6_host = &authority[..=end_bracket];
        let after = &authority[end_bracket + 1..];
        if after.is_empty() {
            (ipv6_host, None)
        } else if let Some(p) = after.strip_prefix(':') {
            (ipv6_host, Some(p))
        } else {
            return Err("invalid authority after IPv6 host".to_owned());
        }
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return Err("IPv6 hosts must be enclosed in brackets".to_owned());
        }
        (h, Some(p))
    } else {
        (authority, None)
    };

    let host_lower = host.to_ascii_lowercase();
    if host_lower.is_empty()
        || !host_lower
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':'))
    {
        return Err("invalid host in server URL".to_owned());
    }

    let port_part = match port_opt {
        Some(p) => {
            let parsed = p
                .parse::<u16>()
                .map_err(|_| format!("invalid port '{p}' in server URL"))?;
            if parsed == 0 {
                return Err("server URL port must be between 1 and 65535".to_owned());
            }
            format!(":{parsed}")
        }
        None => String::new(),
    };

    if scheme == "http" && !is_rfc1918_or_local_host(&host_lower) {
        return Err(
            "cleartext http:// is only allowed for localhost or private LAN addresses; use https://"
                .to_owned(),
        );
    }

    Ok(format!("{scheme}://{host_lower}{port_part}{path_suffix}"))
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

    #[test]
    fn custom_server_url_normalization_rules() {
        assert_eq!(
            normalize_custom_server_url(" https://ERP.Company.ir/ "),
            Ok("https://erp.company.ir".to_owned())
        );
        assert_eq!(
            normalize_custom_server_url("https://erp.company.ir:8443/hesabix/"),
            Ok("https://erp.company.ir:8443/hesabix".to_owned())
        );
        assert_eq!(
            normalize_custom_server_url("http://localhost:8080/"),
            Ok("http://localhost:8080".to_owned())
        );
        assert_eq!(
            normalize_custom_server_url("http://192.168.1.25:8080"),
            Ok("http://192.168.1.25:8080".to_owned())
        );
        assert_eq!(
            normalize_custom_server_url("http://10.0.2.2:8080"),
            Ok("http://10.0.2.2:8080".to_owned())
        );
        assert!(normalize_custom_server_url("http://erp.company.ir").is_err());
        assert!(normalize_custom_server_url("javascript:alert(1)").is_err());
        assert!(normalize_custom_server_url("https://user:pass@erp.company.ir").is_err());
        assert!(normalize_custom_server_url("https://erp.company.ir?a=1").is_err());
        assert!(normalize_custom_server_url("https://erp.company.ir:0").is_err());
    }
}
