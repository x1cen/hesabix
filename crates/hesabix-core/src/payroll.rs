//! Exact `rust_decimal` Iranian Payroll calculation engine (`Wave 4`).
//! Computes gross salary, employee/employer SSO (تأمین اجتماعی), unemployment
//! insurance, progressive monthly salary income tax, and net payable.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Input earnings and deductions for a single monthly Iranian payslip.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayrollInput {
    /// Monthly base salary in Rials.
    pub base_salary_rial: Decimal,
    /// Housing allowance (`حق مسکن`).
    pub housing_allowance_rial: Decimal,
    /// Grocery/consumables allowance (`بن کارگری`).
    pub grocery_allowance_rial: Decimal,
    /// Child allowance (`حق اولاد`).
    pub child_allowance_rial: Decimal,
    /// Overtime pay.
    pub overtime_rial: Decimal,
    /// Bonus / mission pay.
    pub bonus_rial: Decimal,
    /// Other non-taxable / misc deductions.
    pub other_deductions_rial: Decimal,
    /// Override monthly tax-free threshold (defaults to `240_000_000` Rials if `None`).
    pub monthly_tax_exempt_rial: Option<Decimal>,
}

/// Exact calculated monthly Iranian payroll slip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayrollSlipCalculation {
    /// Total gross earnings.
    pub gross_rial: Decimal,
    /// Employee social security share (7%).
    pub employee_sso_rial: Decimal,
    /// Employer social security share (20%).
    pub employer_sso_rial: Decimal,
    /// Employer unemployment insurance share (3%).
    pub unemployment_insurance_rial: Decimal,
    /// Taxable base after 2/7 employee SSO exemption rule.
    pub taxable_base_rial: Decimal,
    /// Monthly progressive income tax.
    pub income_tax_rial: Decimal,
    /// Net salary payable to employee.
    pub net_payable_rial: Decimal,
    /// Total cost to employer (`gross + employer_sso + unemployment`).
    pub total_employer_cost_rial: Decimal,
}

fn progressive_monthly_tax(taxable: Decimal, exempt: Decimal) -> Decimal {
    if taxable <= exempt {
        return Decimal::ZERO;
    }
    // Progressive 10% / 15% / 20% / 30% monthly brackets relative to `exempt`.
    let b1 = exempt + Decimal::from(100_000_000);
    let b2 = exempt + Decimal::from(200_000_000);
    let b3 = exempt + Decimal::from(400_000_000);
    let mut tax = Decimal::ZERO;

    let s1 = taxable.min(b1) - exempt;
    if s1 > Decimal::ZERO {
        tax += s1 * Decimal::new(10, 2);
    }
    if taxable > b1 {
        let s2 = taxable.min(b2) - b1;
        tax += s2 * Decimal::new(15, 2);
    }
    if taxable > b2 {
        let s3 = taxable.min(b3) - b2;
        tax += s3 * Decimal::new(20, 2);
    }
    if taxable > b3 {
        let s4 = taxable - b3;
        tax += s4 * Decimal::new(30, 2);
    }
    tax.round_dp(0)
}

/// Calculates a complete Iranian monthly payroll slip using exact decimal math.
#[must_use]
pub fn calculate_iranian_payroll(input: &PayrollInput) -> PayrollSlipCalculation {
    let gross = (input.base_salary_rial
        + input.housing_allowance_rial
        + input.grocery_allowance_rial
        + input.child_allowance_rial
        + input.overtime_rial
        + input.bonus_rial)
        .max(Decimal::ZERO)
        .round_dp(0);

    // Child allowance is exempt from Social Security Organization (SSO) premium.
    let sso_insurable = (gross - input.child_allowance_rial).max(Decimal::ZERO);
    let employee_sso = (sso_insurable * Decimal::new(7, 2)).round_dp(0);
    let employer_sso = (sso_insurable * Decimal::new(20, 2)).round_dp(0);
    let unemployment = (sso_insurable * Decimal::new(3, 2)).round_dp(0);

    // Iranian tax law allows deducting 2/7 of employee SSO contribution before income tax.
    let sso_tax_deduction = (employee_sso * Decimal::from(2) / Decimal::from(7)).round_dp(0);
    let taxable = (gross - sso_tax_deduction).max(Decimal::ZERO);
    let exempt = input
        .monthly_tax_exempt_rial
        .unwrap_or_else(|| Decimal::from(240_000_000));
    let tax = progressive_monthly_tax(taxable, exempt);

    let net = (gross - employee_sso - tax - input.other_deductions_rial)
        .max(Decimal::ZERO)
        .round_dp(0);
    let total_employer_cost = gross + employer_sso + unemployment;

    PayrollSlipCalculation {
        gross_rial: gross,
        employee_sso_rial: employee_sso,
        employer_sso_rial: employer_sso,
        unemployment_insurance_rial: unemployment,
        taxable_base_rial: taxable,
        income_tax_rial: tax,
        net_payable_rial: net,
        total_employer_cost_rial: total_employer_cost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iranian_payroll_calculates_sso_tax_and_net_exact() {
        let slip = calculate_iranian_payroll(&PayrollInput {
            base_salary_rial: Decimal::from(250_000_000),
            housing_allowance_rial: Decimal::from(9_000_000),
            grocery_allowance_rial: Decimal::from(14_000_000),
            child_allowance_rial: Decimal::from(7_000_000),
            overtime_rial: Decimal::from(20_000_000),
            bonus_rial: Decimal::ZERO,
            other_deductions_rial: Decimal::ZERO,
            monthly_tax_exempt_rial: Some(Decimal::from(240_000_000)),
        });
        assert_eq!(slip.gross_rial, Decimal::from(300_000_000));
        // Insurable = 300M - 7M child = 293M
        assert_eq!(slip.employee_sso_rial, Decimal::from(20_510_000));
        assert_eq!(slip.employer_sso_rial, Decimal::from(58_600_000));
        assert_eq!(slip.unemployment_insurance_rial, Decimal::from(8_790_000));
        assert!(slip.income_tax_rial > Decimal::ZERO);
        assert_eq!(
            slip.net_payable_rial,
            slip.gross_rial - slip.employee_sso_rial - slip.income_tax_rial
        );
    }
}
