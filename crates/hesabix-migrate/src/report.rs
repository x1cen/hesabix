//! Redacted JSON migration & parity audit report generator (`R-13`).

use crate::MigrateError;
use crate::cli::redact_database_url;
use crate::parity::ParityReport;
use crate::permissions::PermissionIssue;
use crate::validate::ValidationIssue;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Full structured audit report emitted by `hesabix-migrate`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationReport {
    /// Timestamp when the run completed (UTC).
    pub completed_at: DateTime<Utc>,
    /// Redacted legacy PostgreSQL URL (password masked).
    pub legacy_url: String,
    /// Redacted v2 PostgreSQL URL (password masked).
    pub v2_url: String,
    /// True if `--dry-run` was active.
    pub dry_run: bool,
    /// True if `--verify-only` was active.
    pub verify_only: bool,
    /// Migrated row counts keyed by table name.
    pub rows_migrated: BTreeMap<String, u64>,
    /// Permission normalization exceptions (failed closed with `join = false`).
    pub permission_issues: Vec<PermissionIssue>,
    /// Structural / cross-tenant FK / balance validation issues.
    pub validation_issues: Vec<ValidationIssue>,
    /// Exact zero-diff parity verifier results.
    pub parity: ParityReport,
}

impl MigrationReport {
    /// Constructs a new empty report with redacted URLs.
    #[must_use]
    pub fn new(legacy_url: &str, v2_url: &str, dry_run: bool, verify_only: bool) -> Self {
        Self {
            completed_at: Utc::now(),
            legacy_url: redact_database_url(legacy_url),
            v2_url: redact_database_url(v2_url),
            dry_run,
            verify_only,
            rows_migrated: BTreeMap::new(),
            permission_issues: Vec::new(),
            validation_issues: Vec::new(),
            parity: ParityReport::default(),
        }
    }

    /// Writes the pretty-printed JSON report to `path`.
    pub fn write_to(&self, path: &Path) -> Result<(), MigrateError> {
        let json = serde_json::to_string_pretty(self)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, json)?;
        Ok(())
    }
}
