//! Mandatory exact zero-diff trial balance, stock, and document counter verifier (`S7 I3`).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Single account trial-balance total keyed by `(business_code_key, account_code)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AccountBalanceTotals {
    /// Exact debit sum in document currency.
    pub debit: Decimal,
    /// Exact credit sum in document currency.
    pub credit: Decimal,
    /// Exact debit sum in base currency.
    pub debit_base: Decimal,
    /// Exact credit sum in base currency.
    pub credit_base: Decimal,
}

/// Structured mismatch emitted when legacy and v2 totals differ by any non-zero amount.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParityMismatch {
    /// Check kind (`trial_balance`, `stock_qty`, `document_counter`).
    pub kind: String,
    /// Business/entity key identifying the row.
    pub key: String,
    /// Legacy expected value.
    pub legacy_value: String,
    /// Migrated v2 actual value.
    pub v2_value: String,
}

/// Output of the zero-diff parity verifier.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParityReport {
    /// True iff zero mismatches exist across all checked invariants.
    pub passed: bool,
    /// Detailed list of discrepancies (empty on pass).
    pub mismatches: Vec<ParityMismatch>,
}

/// Compares legacy and v2 per-account trial balance sums with exact zero tolerance.
#[must_use]
pub fn compare_trial_balances(
    legacy: &BTreeMap<String, AccountBalanceTotals>,
    v2: &BTreeMap<String, AccountBalanceTotals>,
) -> Vec<ParityMismatch> {
    let mut keys: BTreeSet<&String> = legacy.keys().collect();
    keys.extend(v2.keys());
    let mut out = Vec::new();
    for key in keys {
        let l = legacy.get(key).cloned().unwrap_or_default();
        let r = v2.get(key).cloned().unwrap_or_default();
        if l.debit != r.debit
            || l.credit != r.credit
            || l.debit_base != r.debit_base
            || l.credit_base != r.credit_base
        {
            out.push(ParityMismatch {
                kind: "trial_balance".to_owned(),
                key: key.clone(),
                legacy_value: format!(
                    "dr={} cr={} dr_base={} cr_base={}",
                    l.debit.normalize(),
                    l.credit.normalize(),
                    l.debit_base.normalize(),
                    l.credit_base.normalize()
                ),
                v2_value: format!(
                    "dr={} cr={} dr_base={} cr_base={}",
                    r.debit.normalize(),
                    r.credit.normalize(),
                    r.debit_base.normalize(),
                    r.credit_base.normalize()
                ),
            });
        }
    }
    out
}

/// Compares legacy and v2 net warehouse stock quantities with exact zero tolerance.
#[must_use]
pub fn compare_stock_quantities(
    legacy: &BTreeMap<String, Decimal>,
    v2: &BTreeMap<String, Decimal>,
) -> Vec<ParityMismatch> {
    let mut keys: BTreeSet<&String> = legacy.keys().collect();
    keys.extend(v2.keys());
    let mut out = Vec::new();
    for key in keys {
        let l = legacy.get(key).copied().unwrap_or(Decimal::ZERO);
        let r = v2.get(key).copied().unwrap_or(Decimal::ZERO);
        if l != r {
            out.push(ParityMismatch {
                kind: "stock_qty".to_owned(),
                key: key.clone(),
                legacy_value: l.normalize().to_string(),
                v2_value: r.normalize().to_string(),
            });
        }
    }
    out
}

/// Checks that every v2 document counter sits strictly above the highest legacy sequence number.
#[must_use]
pub fn check_document_counters(
    legacy_max: &BTreeMap<String, i64>,
    v2_next: &BTreeMap<String, i64>,
) -> Vec<ParityMismatch> {
    let mut out = Vec::new();
    for (key, &max_seq) in legacy_max {
        let next_val = v2_next.get(key).copied().unwrap_or(0);
        if next_val <= max_seq {
            out.push(ParityMismatch {
                kind: "document_counter".to_owned(),
                key: key.clone(),
                legacy_value: format!("max_seq={max_seq}"),
                v2_value: format!("next_val={next_val}"),
            });
        }
    }
    out
}
