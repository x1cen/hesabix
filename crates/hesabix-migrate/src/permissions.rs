//! Fail-closed polymorphic legacy JSON permission normalizer (`S7 I2`).
//!
//! Legacy `hesabix/arc` stores `business_permissions` as a dict, a list of
//! 2-element `[key, bool]` pairs, or a list of single-key dicts `[{key: bool}]`.
//! Any malformed shape records an exception and **never** grants `join = true`.

use hesabix_core::rbac::{PermissionFlag, PermissionSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Exception emitted when legacy permission JSON cannot be safely parsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionIssue {
    /// Human-readable reason for rejection.
    pub reason: String,
    /// Truncated raw representation for audit review.
    pub sample: String,
}

/// Output of normalizing a legacy polymorphic permission JSON value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedPermissions {
    /// Canonical typed permission set (`join` is `false` on any failure).
    pub set: PermissionSet,
    /// Structured exception list (empty when cleanly parsed).
    pub issues: Vec<PermissionIssue>,
    /// True if parsing encountered a malformed shape and failed closed.
    pub failed_closed: bool,
}

fn map_flag(key: &str) -> Option<PermissionFlag> {
    match key.trim().to_ascii_lowercase().as_str() {
        "join" => Some(PermissionFlag::Join),
        "owner" | "manage_business" | "settings" => Some(PermissionFlag::ManageBusiness),
        "manage_members" | "users" => Some(PermissionFlag::ManageMembers),
        "read_accounting" | "accounting_read" | "accounting" => {
            Some(PermissionFlag::ReadAccounting)
        }
        "write_accounting" | "accounting_write" | "documents" => {
            Some(PermissionFlag::WriteAccounting)
        }
        "read_persons" | "persons_read" | "persons" => Some(PermissionFlag::ReadPersons),
        "write_persons" | "persons_write" => Some(PermissionFlag::WritePersons),
        "read_inventory" | "warehouse_read" | "warehouse" => Some(PermissionFlag::ReadInventory),
        "write_inventory" | "warehouse_write" => Some(PermissionFlag::WriteInventory),
        "read_invoices" | "sell_read" | "buy_read" | "invoices_read" => {
            Some(PermissionFlag::ReadInvoices)
        }
        "write_invoices" | "sell" | "buy" | "invoices" => Some(PermissionFlag::WriteInvoices),
        "read_treasury" | "bank_read" | "cash_read" => Some(PermissionFlag::ReadTreasury),
        "write_treasury" | "bank" | "cash" | "treasury" => Some(PermissionFlag::WriteTreasury),
        "read_reports" | "reports" => Some(PermissionFlag::ReadReports),
        "manage_sync" | "sync" => Some(PermissionFlag::ManageSync),
        _ => None,
    }
}

fn fail_closed(reason: impl Into<String>, sample: &str) -> NormalizedPermissions {
    NormalizedPermissions {
        set: PermissionSet::empty(),
        issues: vec![PermissionIssue {
            reason: reason.into(),
            sample: sample.chars().take(120).collect(),
        }],
        failed_closed: true,
    }
}

fn apply_kv(
    key: &str,
    val: &Value,
    set: &mut PermissionSet,
    issues: &mut Vec<PermissionIssue>,
) -> bool {
    let Some(granted) = val.as_bool() else {
        issues.push(PermissionIssue {
            reason: format!("non-boolean permission value for key '{key}'"),
            sample: val.to_string().chars().take(80).collect(),
        });
        return false;
    };
    if let Some(flag) = map_flag(key) {
        if granted {
            set.flags.insert(flag);
        }
    } else if granted {
        issues.push(PermissionIssue {
            reason: format!("unknown legacy permission key '{key}' ignored"),
            sample: key.chars().take(64).collect(),
        });
    }
    true
}

/// Normalizes a legacy `serde_json::Value` permission blob into `NormalizedPermissions`.
/// Fails closed (`set.can_join() == false`) on malformed shapes or corrupted JSON strings.
#[must_use]
pub fn normalize_legacy_permissions(raw: &Value) -> NormalizedPermissions {
    let mut set = PermissionSet::empty();
    let mut issues = Vec::new();
    let mut had_shape_error = false;

    match raw {
        Value::Object(map) => {
            for (k, v) in map {
                if !apply_kv(k, v, &mut set, &mut issues) {
                    had_shape_error = true;
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                match item {
                    Value::Array(pair) if pair.len() == 2 => {
                        let Some(k) = pair[0].as_str() else {
                            issues.push(PermissionIssue {
                                reason: "pair permission key must be a string".to_owned(),
                                sample: item.to_string().chars().take(80).collect(),
                            });
                            had_shape_error = true;
                            continue;
                        };
                        if !apply_kv(k, &pair[1], &mut set, &mut issues) {
                            had_shape_error = true;
                        }
                    }
                    Value::Object(obj) => {
                        for (k, v) in obj {
                            if !apply_kv(k, v, &mut set, &mut issues) {
                                had_shape_error = true;
                            }
                        }
                    }
                    _ => {
                        issues.push(PermissionIssue {
                            reason: "unsupported array item shape in legacy permissions".to_owned(),
                            sample: item.to_string().chars().take(80).collect(),
                        });
                        had_shape_error = true;
                    }
                }
            }
        }
        other => {
            return fail_closed(
                "legacy permissions must be an object or array",
                &other.to_string(),
            );
        }
    }

    if had_shape_error {
        // Fail closed strictly: never allow `join = true` on a corrupted permission record.
        set.flags.remove(&PermissionFlag::Join);
        return NormalizedPermissions {
            set: PermissionSet::empty(),
            issues,
            failed_closed: true,
        };
    }

    NormalizedPermissions {
        set,
        issues,
        failed_closed: false,
    }
}

/// Parses a raw JSON text string first and fails closed on invalid JSON.
#[must_use]
pub fn normalize_legacy_permissions_str(raw: &str) -> NormalizedPermissions {
    match serde_json::from_str::<Value>(raw) {
        Ok(val) => normalize_legacy_permissions(&val),
        Err(err) => fail_closed(format!("invalid permission JSON: {err}"), raw),
    }
}
