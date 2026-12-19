//! Exact `rust_decimal` fixed-asset depreciation calculator (`Wave 4`).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Supported fixed-asset depreciation methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DepreciationMethod {
    /// Equal periodic expense over useful life (`(cost - salvage) / useful_months`).
    StraightLine,
    /// Declining balance (`book_value * (annual_rate_percent / 100 / 12)`).
    DecliningBalance,
}

/// Computes a single monthly depreciation charge, strictly capped at `book_value - salvage_value`.
#[must_use]
pub fn compute_monthly_depreciation(
    method: DepreciationMethod,
    cost: Decimal,
    salvage_value: Decimal,
    accumulated_depreciation: Decimal,
    useful_months: u32,
    annual_rate_percent: Decimal,
) -> Decimal {
    let book_value = (cost - accumulated_depreciation).max(Decimal::ZERO);
    let max_depreciable = (book_value - salvage_value.max(Decimal::ZERO)).max(Decimal::ZERO);
    if max_depreciable <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    let raw = match method {
        DepreciationMethod::StraightLine => {
            if useful_months == 0 {
                return Decimal::ZERO;
            }
            ((cost - salvage_value.max(Decimal::ZERO)).max(Decimal::ZERO)
                / Decimal::from(useful_months))
            .round_dp(2)
        }
        DepreciationMethod::DecliningBalance => {
            let monthly_rate = annual_rate_percent.max(Decimal::ZERO) / Decimal::from(1200);
            (book_value * monthly_rate).round_dp(2)
        }
    };
    raw.min(max_depreciable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depreciation_caps_at_salvage_value() {
        let sl = compute_monthly_depreciation(
            DepreciationMethod::StraightLine,
            Decimal::from(120_000_000),
            Decimal::from(20_000_000),
            Decimal::ZERO,
            20,
            Decimal::ZERO,
        );
        assert_eq!(sl, Decimal::from(5_000_000));

        let capped = compute_monthly_depreciation(
            DepreciationMethod::DecliningBalance,
            Decimal::from(100_000_000),
            Decimal::from(20_000_000),
            Decimal::from(79_000_000),
            0,
            Decimal::from(120),
        );
        assert_eq!(capped, Decimal::from(1_000_000));
    }
}
