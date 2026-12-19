//! Tenant logical gzip backup generator (`flate2` + SHA-256) and host RAM/swap
//! telemetry reader (pure std `/proc/meminfo`, zero `unsafe`).

use flate2::Compression;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;

/// Host memory and swap snapshot returned by `/api/v2/admin/monitoring`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostMetrics {
    /// Total RAM in KiB (Linux `/proc/meminfo`).
    pub mem_total_kb: u64,
    /// Available RAM in KiB.
    pub mem_available_kb: u64,
    /// Total swap in KiB.
    pub swap_total_kb: u64,
    /// Free swap in KiB.
    pub swap_free_kb: u64,
    /// Computed swap usage percent (`0..=100`).
    pub swap_used_percent: u64,
    /// Operating system identifier.
    pub os: String,
    /// CPU architecture.
    pub arch: String,
}

fn parse_meminfo_kb(contents: &str, key: &str) -> u64 {
    contents
        .lines()
        .find_map(|line| line.strip_prefix(key))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|num| num.parse::<u64>().ok())
        .unwrap_or(0)
}

/// Collects host memory/swap telemetry without spawning shell commands or `unsafe`.
#[must_use]
pub fn collect_host_metrics() -> HostMetrics {
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mem_total_kb = parse_meminfo_kb(&meminfo, "MemTotal:");
    let mem_available_kb = parse_meminfo_kb(&meminfo, "MemAvailable:");
    let swap_total_kb = parse_meminfo_kb(&meminfo, "SwapTotal:");
    let swap_free_kb = parse_meminfo_kb(&meminfo, "SwapFree:");
    let swap_used_percent = swap_total_kb
        .saturating_sub(swap_free_kb)
        .saturating_mul(100)
        .checked_div(swap_total_kb)
        .unwrap_or(0);
    HostMetrics {
        mem_total_kb,
        mem_available_kb,
        swap_total_kb,
        swap_free_kb,
        swap_used_percent,
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
    }
}

/// Compresses a JSON snapshot with gzip (`flate2`) and returns `(gzip_bytes, sha256_hex)`.
pub fn compress_backup_snapshot(raw_json: &[u8]) -> Result<(Vec<u8>, String), String> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(raw_json)
        .map_err(|e| format!("gzip write failed: {e}"))?;
    let bytes = encoder
        .finish()
        .map_err(|e| format!("gzip finish failed: {e}"))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok((bytes, hex::encode(hasher.finalize())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_metrics_and_gzip_backup_succeed() -> Result<(), Box<dyn std::error::Error>> {
        let m = collect_host_metrics();
        assert!(!m.os.is_empty());
        assert!(m.swap_used_percent <= 100);
        let (gz, sha) = compress_backup_snapshot(br#"{"accounts":[]}"#)?;
        assert!(gz.starts_with(&[0x1f, 0x8b]));
        assert_eq!(sha.len(), 64);
        Ok(())
    }
}
