//! Pure Iranian Tax / VAT calculation and period netting engine (`R-01`, exact `Decimal`).

use crate::error::DomainError;
use crate::money::{BaseMoney, CurrencyRounding, Money, Quantity};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Default statutory Iranian Value-Added Tax percentage (`10%`).
pub const DEFAULT_IRAN_VAT_PERCENT: Decimal = Decimal::from_parts(10, 0, 0, false, 0);

/// How a line item's unit price interacts with VAT/tax.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TaxMode {
    /// Tax is added on top of `quantity * unit_price - discount`.
    #[default]
    Exclusive,
    /// Unit price already includes VAT; engine extracts taxable base and tax portion cleanly.
    Inclusive,
    /// Exempt from VAT (tax is zero).
    Exempt,
    /// Zero-rated export or statutory zero-percent supply (tax is zero).
    ZeroRated,
}

/// Input parameters for computing line-level tax/VAT with exact base-10 arithmetic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TaxCalculationInput {
    /// Positive item quantity.
    pub quantity: Quantity,
    /// Non-negative unit price in document currency.
    pub unit_price: Money,
    /// Non-negative line discount in document currency.
    pub discount: Money,
    /// Tax rate percentage in `[0, 100]`.
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    #[serde(with = "rust_decimal::serde::str")]
    pub tax_rate_percent: Decimal,
    /// Tax calculation mode.
    pub mode: TaxMode,
    /// Currency decimal places (`0` for IRR, `2` for USD/EUR).
    pub decimal_places: u32,
    /// Rounding policy applied when quantizing tax or extracted base.
    pub rounding: CurrencyRounding,
}

/// Exact output of line-level tax/VAT calculation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TaxCalculationOutput {
    /// Gross line amount (`quantity * unit_price`).
    pub gross_amount: Money,
    /// Discount applied (`<= gross_amount`).
    pub discount_amount: Money,
    /// Net taxable base excluding VAT.
    pub taxable_base: Money,
    /// Computed VAT/tax amount.
    pub tax_amount: Money,
    /// Final net payable amount (`taxable_base + tax_amount`).
    pub net_payable: Money,
}

/// Computes exact line-level gross, discount, taxable base, VAT, and net payable amounts.
pub fn compute_line_tax(input: &TaxCalculationInput) -> Result<TaxCalculationOutput, DomainError> {
    let hundred = Decimal::from(100);
    if input.quantity.value() <= Decimal::ZERO {
        return Err(DomainError::Validation(
            "quantity must be strictly positive".to_owned(),
        ));
    }
    if input.unit_price.value() < Decimal::ZERO {
        return Err(DomainError::InvalidAmount(
            "unit_price must be non-negative".to_owned(),
        ));
    }
    if input.discount.value() < Decimal::ZERO {
        return Err(DomainError::InvalidAmount(
            "discount must be non-negative".to_owned(),
        ));
    }
    if input.tax_rate_percent < Decimal::ZERO || input.tax_rate_percent > hundred {
        return Err(DomainError::Validation(
            "tax_rate_percent must be between 0 and 100".to_owned(),
        ));
    }

    let gross_raw = input
        .quantity
        .value()
        .checked_mul(input.unit_price.value())
        .ok_or(DomainError::ArithmeticOverflow)?;
    let gross_amount =
        Money::from_decimal(gross_raw).round_dp_with(input.decimal_places, input.rounding);
    let discount_amount = input
        .discount
        .round_dp_with(input.decimal_places, input.rounding);

    if discount_amount.value() > gross_amount.value() {
        return Err(DomainError::InvalidAmount(
            "discount cannot exceed line gross amount".to_owned(),
        ));
    }

    let after_discount = gross_amount.checked_sub(discount_amount)?;
    let (taxable_base, tax_amount, net_payable) = match input.mode {
        TaxMode::Exempt | TaxMode::ZeroRated => (after_discount, Money::ZERO, after_discount),
        TaxMode::Exclusive => {
            let tax_raw = after_discount
                .value()
                .checked_mul(input.tax_rate_percent)
                .ok_or(DomainError::ArithmeticOverflow)?
                .checked_div(hundred)
                .ok_or(DomainError::DivisionByZero)?;
            let tax =
                Money::from_decimal(tax_raw).round_dp_with(input.decimal_places, input.rounding);
            let net = after_discount.checked_add(tax)?;
            (after_discount, tax, net)
        }
        TaxMode::Inclusive => {
            let rate_frac = input
                .tax_rate_percent
                .checked_div(hundred)
                .ok_or(DomainError::DivisionByZero)?;
            let divisor = Decimal::ONE
                .checked_add(rate_frac)
                .ok_or(DomainError::ArithmeticOverflow)?;
            let base_raw = after_discount
                .value()
                .checked_div(divisor)
                .ok_or(DomainError::DivisionByZero)?;
            let taxable =
                Money::from_decimal(base_raw).round_dp_with(input.decimal_places, input.rounding);
            let tax = after_discount.checked_sub(taxable)?;
            (taxable, tax, after_discount)
        }
    };

    Ok(TaxCalculationOutput {
        gross_amount,
        discount_amount,
        taxable_base,
        tax_amount,
        net_payable,
    })
}

/// Aggregated seasonal or custom-range VAT summary report (`value-added tax` return).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct VatPeriodSummary {
    /// Inclusive period start date.
    pub from_date: NaiveDate,
    /// Inclusive period end date.
    pub to_date: NaiveDate,
    /// Total taxable sales base in base currency.
    pub taxable_sales_base: BaseMoney,
    /// Total output VAT collected on sales/sales-returns in base currency.
    pub output_vat_base: BaseMoney,
    /// Total taxable purchase base in base currency.
    pub taxable_purchases_base: BaseMoney,
    /// Total input VAT paid on purchases/purchase-returns in base currency.
    pub input_vat_base: BaseMoney,
    /// Net VAT payable (`output_vat - input_vat`; negative indicates refundable credit).
    pub net_vat_payable_base: BaseMoney,
    /// Number of posted invoices included in this period summary.
    pub invoice_count: i64,
}

/// Computes `net_vat_payable_base = output_vat_base - input_vat_base` cleanly.
#[must_use]
pub fn summarize_vat(
    from_date: NaiveDate,
    to_date: NaiveDate,
    taxable_sales_base: BaseMoney,
    output_vat_base: BaseMoney,
    taxable_purchases_base: BaseMoney,
    input_vat_base: BaseMoney,
    invoice_count: i64,
) -> VatPeriodSummary {
    let net_vat = output_vat_base
        .value()
        .checked_sub(input_vat_base.value())
        .unwrap_or(Decimal::ZERO);
    VatPeriodSummary {
        from_date,
        to_date,
        taxable_sales_base,
        output_vat_base,
        taxable_purchases_base,
        input_vat_base,
        net_vat_payable_base: BaseMoney::from_decimal(net_vat),
        invoice_count,
    }
}
