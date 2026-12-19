//! Pre-migration integrity validator detecting cross-tenant FK corruption,
//! orphan FKs, unbalanced documents, and missing fiscal years (`Plan 009`, `S7`).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Severity of a validation finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    /// Non-blocking informational or remediable warning.
    Warning,
    /// Blocking corruption requiring human remediation before cutover.
    Error,
}

/// Structured integrity finding recorded during `--dry-run` or pre-load checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    /// Severity level.
    pub severity: IssueSeverity,
    /// Machine-readable issue code.
    pub code: String,
    /// Legacy table name.
    pub table: String,
    /// Legacy primary key when applicable.
    pub legacy_id: Option<i64>,
    /// Human-readable description.
    pub message: String,
}

/// Minimal legacy document line record for cross-tenant & balance verification.
#[derive(Debug, Clone)]
pub struct LegacyDocLineCheck {
    /// Legacy line ID.
    pub id: i64,
    /// Parent document ID.
    pub document_id: i64,
    /// Parent document business ID.
    pub document_business_id: i64,
    /// Referenced nullable account ID.
    pub account_id: Option<i64>,
    /// Debit amount (exact decimal).
    pub debit: Decimal,
    /// Credit amount (exact decimal).
    pub credit: Decimal,
}

/// Detects nullable/orphan account FKs, cross-tenant `account_id` links, and unbalanced documents.
#[must_use]
pub fn validate_legacy_doc_lines(
    account_owners: &BTreeMap<i64, i64>,
    lines: &[LegacyDocLineCheck],
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let mut totals: BTreeMap<i64, (Decimal, Decimal)> = BTreeMap::new();

    for line in lines {
        let entry = totals
            .entry(line.document_id)
            .or_insert((Decimal::ZERO, Decimal::ZERO));
        entry.0 += line.debit;
        entry.1 += line.credit;

        match line.account_id {
            None => issues.push(ValidationIssue {
                severity: IssueSeverity::Error,
                code: "NULL_ACCOUNT_ID".to_owned(),
                table: "document_line".to_owned(),
                legacy_id: Some(line.id),
                message: format!(
                    "document_line {} on document {} has NULL account_id",
                    line.id, line.document_id
                ),
            }),
            Some(acc_id) => match account_owners.get(&acc_id) {
                None => issues.push(ValidationIssue {
                    severity: IssueSeverity::Error,
                    code: "ORPHAN_ACCOUNT_FK".to_owned(),
                    table: "document_line".to_owned(),
                    legacy_id: Some(line.id),
                    message: format!(
                        "document_line {} references missing account_id {}",
                        line.id, acc_id
                    ),
                }),
                Some(&owner_biz) if owner_biz != line.document_business_id => {
                    issues.push(ValidationIssue {
                        severity: IssueSeverity::Error,
                        code: "CROSS_TENANT_FK_CORRUPTION".to_owned(),
                        table: "document_line".to_owned(),
                        legacy_id: Some(line.id),
                        message: format!(
                            "document_line {} (business {}) references account {} owned by business {}",
                            line.id, line.document_business_id, acc_id, owner_biz
                        ),
                    });
                }
                Some(_) => {}
            },
        }
    }

    for (doc_id, (dr, cr)) in totals {
        if dr != cr {
            issues.push(ValidationIssue {
                severity: IssueSeverity::Error,
                code: "UNBALANCED_LEGACY_DOCUMENT".to_owned(),
                table: "document".to_owned(),
                legacy_id: Some(doc_id),
                message: format!(
                    "document {doc_id} is unbalanced: debit={} credit={}",
                    dr.normalize(),
                    cr.normalize()
                ),
            });
        }
    }

    issues
}

/// Checks for duplicate business-scoped entity codes.
#[must_use]
pub fn validate_unique_codes(table: &str, entries: &[(i64, i64, String)]) -> Vec<ValidationIssue> {
    let mut seen: BTreeSet<(i64, String)> = BTreeSet::new();
    let mut issues = Vec::new();
    for (legacy_id, biz_id, code) in entries {
        let key = (*biz_id, code.trim().to_owned());
        if !seen.insert(key) {
            issues.push(ValidationIssue {
                severity: IssueSeverity::Warning,
                code: "DUPLICATE_CODE".to_owned(),
                table: table.to_owned(),
                legacy_id: Some(*legacy_id),
                message: format!(
                    "duplicate code '{}' in business {} on {table} row {legacy_id}",
                    code.trim(),
                    biz_id
                ),
            });
        }
    }
    issues
}
