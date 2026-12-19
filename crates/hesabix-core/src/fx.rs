//! Exact `rust_decimal` period-end unrealized FX revaluation engine (`Wave 3`).

use crate::ids::AccountId;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Open foreign-currency monetary balance awaiting period-end revaluation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FxOpenBalance {
    /// GL account holding the foreign-currency balance.
    pub account_id: AccountId,
    /// ISO currency code (e.g., `USD`, `EUR`).
    pub currency_code: String,
    /// Net balance in foreign currency (positive = asset/debit, negative = liability/credit).
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub foreign_amount: Decimal,
    /// Current carrying amount in base currency (Rial).
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub book_value_base: Decimal,
    /// Closing exchange rate (`1 foreign unit = closing_rate * base unit`).
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub closing_rate: Decimal,
}

/// Revaluation adjustment computed for a single open foreign-currency balance.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FxRevaluationLine {
    /// GL account ID.
    pub account_id: AccountId,
    /// Currency code.
    pub currency_code: String,
    /// Revalued carrying value at `closing_rate`.
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub revalued_base: Decimal,
    /// Unrealized FX gain (`> 0`) or loss (`< 0`) in base currency.
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub gain_loss_base: Decimal,
}

/// Summary of a period-end FX revaluation run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FxRevaluationResult {
    /// Per-account adjustment lines (excluding zero-delta items).
    pub lines: Vec<FxRevaluationLine>,
    /// Net unrealized gain (`> 0`) or loss (`< 0`) across all accounts.
    pub net_gain_loss_base: Decimal,
}

/// Computes exact unrealized FX revaluation gain/loss lines with zero floating-point math.
#[must_use]
pub fn compute_fx_revaluation(balances: &[FxOpenBalance]) -> FxRevaluationResult {
    let mut lines = Vec::new();
    let mut net = Decimal::ZERO;
    for b in balances {
        let revalued = (b.foreign_amount * b.closing_rate).round_dp(2);
        let delta = revalued - b.book_value_base;
        if delta != Decimal::ZERO {
            net += delta;
            lines.push(FxRevaluationLine {
                account_id: b.account_id,
                currency_code: b.currency_code.clone(),
                revalued_base: revalued,
                gain_loss_base: delta,
            });
        }
    }
    FxRevaluationResult {
        lines,
        net_gain_loss_base: net,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fx_revaluation_computes_exact_unrealized_gain_and_loss() {
        let res = compute_fx_revaluation(&[
            FxOpenBalance {
                account_id: AccountId::new_v7(),
                currency_code: "USD".to_owned(),
                foreign_amount: Decimal::from(1000),
                book_value_base: Decimal::from(600_000_000),
                closing_rate: Decimal::from(650_000),
            },
            FxOpenBalance {
                account_id: AccountId::new_v7(),
                currency_code: "EUR".to_owned(),
                foreign_amount: Decimal::from(-500),
                book_value_base: Decimal::from(-350_000_000),
                closing_rate: Decimal::from(720_000),
            },
        ]);
        assert_eq!(res.lines.len(), 2);
        assert_eq!(res.lines[0].gain_loss_base, Decimal::from(50_000_000));
        assert_eq!(res.lines[1].gain_loss_base, Decimal::from(-10_000_000));
        assert_eq!(res.net_gain_loss_base, Decimal::from(40_000_000));
    }
}
