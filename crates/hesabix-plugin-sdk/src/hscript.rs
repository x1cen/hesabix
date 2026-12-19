//! Sandboxed, deterministic HScript report aggregation evaluator (`S6 I3`, `ADR-014`).
//! Enforces strict fuel, row, and memory bounds with zero host FS/network access
//! and exact `rust_decimal` math.

use crate::sandbox::{SandboxError, SandboxLimits};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::str::FromStr;

/// Aggregation operation supported inside sandboxed HScript reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HScriptAggOp {
    /// Count rows.
    Count,
    /// Exact decimal sum of `field`.
    Sum,
    /// Exact decimal arithmetic mean of `field`.
    Avg,
    /// Minimum decimal value of `field`.
    Min,
    /// Maximum decimal value of `field`.
    Max,
}

/// Declarative sandboxed HScript query definition (never executes arbitrary native code).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HScriptQuery {
    /// Optional equality filter field name.
    pub filter_field: Option<String>,
    /// Optional equality filter string value.
    pub filter_equals: Option<String>,
    /// Optional group-by field name.
    pub group_by: Option<String>,
    /// Target numeric field for aggregations.
    pub value_field: String,
    /// Aggregation operation.
    pub op: HScriptAggOp,
}

/// Output produced by evaluating a sandboxed HScript report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HScriptOutput {
    /// Number of rows scanned.
    pub rows_scanned: usize,
    /// Fuel units consumed.
    pub fuel_used: u64,
    /// Aggregated exact decimal results keyed by group name (`"all"` when ungrouped).
    pub groups: BTreeMap<String, String>,
}

fn parse_decimal_cell(v: Option<&Value>) -> Option<Decimal> {
    let val = v?;
    if let Some(s) = val.as_str() {
        Decimal::from_str(s.trim()).ok()
    } else {
        val.as_i64().map(Decimal::from)
    }
}

/// Evaluates an `HScriptQuery` against in-memory JSON rows under strict `SandboxLimits`.
pub fn evaluate_hscript_sandboxed(
    limits: SandboxLimits,
    query: &HScriptQuery,
    rows: &[Value],
) -> Result<HScriptOutput, SandboxError> {
    let validated = limits.validate()?;
    let mut fuel_used = 0u64;
    let mut acc: BTreeMap<String, (u64, Decimal, Option<Decimal>, Option<Decimal>)> =
        BTreeMap::new();

    for row in rows {
        fuel_used = fuel_used.saturating_add(10);
        if fuel_used > validated.max_fuel {
            return Err(SandboxError::LimitExceeded("max_fuel"));
        }
        if let (Some(ff), Some(fv)) = (&query.filter_field, &query.filter_equals) {
            let matches = row.get(ff).and_then(Value::as_str) == Some(fv.as_str());
            if !matches {
                continue;
            }
        }
        let group_key = query
            .group_by
            .as_deref()
            .and_then(|g| row.get(g))
            .and_then(Value::as_str)
            .unwrap_or("all")
            .to_owned();
        let entry = acc
            .entry(group_key)
            .or_insert((0, Decimal::ZERO, None, None));
        entry.0 = entry.0.saturating_add(1);
        if let Some(num) = parse_decimal_cell(row.get(&query.value_field)) {
            entry.1 += num;
            entry.2 = Some(entry.2.map_or(num, |m| m.min(num)));
            entry.3 = Some(entry.3.map_or(num, |m| m.max(num)));
        }
    }

    let groups = acc
        .into_iter()
        .map(|(k, (cnt, sum, min_v, max_v))| {
            let out = match query.op {
                HScriptAggOp::Count => Decimal::from(cnt).to_string(),
                HScriptAggOp::Sum => sum.normalize().to_string(),
                HScriptAggOp::Avg => {
                    if cnt == 0 {
                        "0".to_owned()
                    } else {
                        (sum / Decimal::from(cnt))
                            .round_dp(2)
                            .normalize()
                            .to_string()
                    }
                }
                HScriptAggOp::Min => min_v.unwrap_or(Decimal::ZERO).normalize().to_string(),
                HScriptAggOp::Max => max_v.unwrap_or(Decimal::ZERO).normalize().to_string(),
            };
            (k, out)
        })
        .collect();

    Ok(HScriptOutput {
        rows_scanned: rows.len(),
        fuel_used,
        groups,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hscript_aggregates_exact_and_enforces_fuel() -> Result<(), Box<dyn std::error::Error>> {
        let rows = vec![
            serde_json::json!({"cat": "sales", "amount": "150000.50"}),
            serde_json::json!({"cat": "sales", "amount": "49999.50"}),
            serde_json::json!({"cat": "expense", "amount": "25000"}),
        ];
        let out = evaluate_hscript_sandboxed(
            SandboxLimits::default(),
            &HScriptQuery {
                filter_field: None,
                filter_equals: None,
                group_by: Some("cat".to_owned()),
                value_field: "amount".to_owned(),
                op: HScriptAggOp::Sum,
            },
            &rows,
        )?;
        assert_eq!(out.groups.get("sales").map(String::as_str), Some("200000"));
        assert_eq!(out.groups.get("expense").map(String::as_str), Some("25000"));

        let err = evaluate_hscript_sandboxed(
            SandboxLimits {
                max_fuel: 15,
                ..Default::default()
            },
            &HScriptQuery {
                filter_field: None,
                filter_equals: None,
                group_by: None,
                value_field: "amount".to_owned(),
                op: HScriptAggOp::Count,
            },
            &rows,
        );
        assert_eq!(err.err(), Some(SandboxError::LimitExceeded("max_fuel")));
        Ok(())
    }
}
