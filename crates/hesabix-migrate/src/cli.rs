//! Zero-dependency CLI argument parser and database URL password redactor (`R-13`).

use crate::MigrateError;
use std::path::PathBuf;

/// Parsed CLI options for `hesabix-migrate`.
#[derive(Debug, Clone)]
pub struct MigrateArgs {
    /// Read-only PostgreSQL URL of the legacy `hesabix/arc` database.
    pub legacy_url: String,
    /// Target PostgreSQL URL of the Hesabix v2 database.
    pub v2_url: String,
    /// Validate and generate report without mutating target v2 tables.
    pub dry_run: bool,
    /// Run only the mandatory zero-diff parity verifier.
    pub verify_only: bool,
    /// Optional legacy integer `business_id` filter.
    pub business_id: Option<i64>,
    /// Batch size per checkpointed commit (`1..=5000`, default `500`).
    pub batch_size: usize,
    /// Optional path to write the JSON migration & parity report.
    pub report_path: Option<PathBuf>,
}

impl MigrateArgs {
    /// Parses arguments from an iterator (excluding binary name).
    pub fn parse_from<I, S>(iter: I) -> Result<Self, MigrateError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut legacy_url: Option<String> = None;
        let mut v2_url: Option<String> = None;
        let mut dry_run = false;
        let mut verify_only = false;
        let mut business_id: Option<i64> = None;
        let mut batch_size: usize = 500;
        let mut report_path: Option<PathBuf> = None;

        let mut it = iter.into_iter().map(|s| s.as_ref().to_owned());
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--legacy-url" => {
                    legacy_url = Some(it.next().ok_or_else(|| {
                        MigrateError::Cli("--legacy-url requires a value".to_owned())
                    })?);
                }
                "--v2-url" => {
                    v2_url = Some(it.next().ok_or_else(|| {
                        MigrateError::Cli("--v2-url requires a value".to_owned())
                    })?);
                }
                "--dry-run" => dry_run = true,
                "--verify-only" => verify_only = true,
                "--business-id" => {
                    let raw = it.next().ok_or_else(|| {
                        MigrateError::Cli("--business-id requires an integer".to_owned())
                    })?;
                    business_id =
                        Some(raw.parse::<i64>().map_err(|_| {
                            MigrateError::Cli(format!("invalid --business-id: {raw}"))
                        })?);
                }
                "--batch-size" => {
                    let raw = it.next().ok_or_else(|| {
                        MigrateError::Cli("--batch-size requires an integer".to_owned())
                    })?;
                    let parsed = raw
                        .parse::<usize>()
                        .map_err(|_| MigrateError::Cli(format!("invalid --batch-size: {raw}")))?;
                    batch_size = parsed.clamp(1, 5000);
                }
                "--report" => {
                    let raw = it.next().ok_or_else(|| {
                        MigrateError::Cli("--report requires a file path".to_owned())
                    })?;
                    report_path = Some(PathBuf::from(raw));
                }
                other => {
                    return Err(MigrateError::Cli(format!("unknown flag: {other}")));
                }
            }
        }

        let legacy_url = legacy_url
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| MigrateError::Cli("--legacy-url is required".to_owned()))?;
        let v2_url = v2_url
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| MigrateError::Cli("--v2-url is required".to_owned()))?;

        Ok(Self {
            legacy_url,
            v2_url,
            dry_run,
            verify_only,
            business_id,
            batch_size,
            report_path,
        })
    }
}

/// Redacts credentials (`user:password@`) from a PostgreSQL connection URL before logging (`R-13`).
#[must_use]
pub fn redact_database_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((scheme, rest)) = trimmed.split_once("://")
        && let Some((authority, tail)) = rest.rsplit_once('@')
    {
        let user = authority.split_once(':').map_or(authority, |(u, _pass)| u);
        return format!("{scheme}://{user}:***@{tail}");
    }
    trimmed.to_owned()
}
