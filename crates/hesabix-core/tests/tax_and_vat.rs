//! Exact tests for Iranian Tax / VAT calculations and seasonal period netting.

use chrono::NaiveDate;
use hesabix_core::money::{BaseMoney, CurrencyRounding, Money, Quantity};
use hesabix_core::tax::{
    DEFAULT_IRAN_VAT_PERCENT, TaxCalculationInput, TaxMode, compute_line_tax, summarize_vat,
};
use rust_decimal_macros::dec;

#[test]
fn exclusive_and_inclusive_iran_vat_are_exact() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(DEFAULT_IRAN_VAT_PERCENT, dec!(10));

    // Exclusive: 2 * 100,000 - 20,000 = 180,000 base, +10% = 18,000 VAT, net = 198,000
    let ex = compute_line_tax(&TaxCalculationInput {
        quantity: Quantity::from_decimal(dec!(2)),
        unit_price: Money::from_decimal(dec!(100000)),
        discount: Money::from_decimal(dec!(20000)),
        tax_rate_percent: DEFAULT_IRAN_VAT_PERCENT,
        mode: TaxMode::Exclusive,
        decimal_places: 0,
        rounding: CurrencyRounding::HalfAwayFromZero,
    })?;
    assert_eq!(ex.gross_amount.value(), dec!(200000));
    assert_eq!(ex.taxable_base.value(), dec!(180000));
    assert_eq!(ex.tax_amount.value(), dec!(18000));
    assert_eq!(ex.net_payable.value(), dec!(198000));

    // Inclusive: 110,000 already includes 10% VAT => base = 100,000, tax = 10,000
    let inc = compute_line_tax(&TaxCalculationInput {
        quantity: Quantity::from_decimal(dec!(1)),
        unit_price: Money::from_decimal(dec!(110000)),
        discount: Money::ZERO,
        tax_rate_percent: DEFAULT_IRAN_VAT_PERCENT,
        mode: TaxMode::Inclusive,
        decimal_places: 0,
        rounding: CurrencyRounding::HalfAwayFromZero,
    })?;
    assert_eq!(inc.taxable_base.value(), dec!(100000));
    assert_eq!(inc.tax_amount.value(), dec!(10000));
    assert_eq!(
        inc.taxable_base.value() + inc.tax_amount.value(),
        inc.net_payable.value()
    );
    assert_eq!(inc.net_payable.value(), dec!(110000));

    // Odd inclusive amount keeps invariant taxable_base + tax_amount == after_discount
    let odd = compute_line_tax(&TaxCalculationInput {
        quantity: Quantity::from_decimal(dec!(3)),
        unit_price: Money::from_decimal(dec!(33333)),
        discount: Money::ZERO,
        tax_rate_percent: dec!(10),
        mode: TaxMode::Inclusive,
        decimal_places: 0,
        rounding: CurrencyRounding::HalfAwayFromZero,
    })?;
    assert_eq!(
        odd.taxable_base.value() + odd.tax_amount.value(),
        dec!(99999)
    );

    Ok(())
}

#[test]
fn exempt_zero_rated_and_validation_rules() -> Result<(), Box<dyn std::error::Error>> {
    for mode in [TaxMode::Exempt, TaxMode::ZeroRated] {
        let out = compute_line_tax(&TaxCalculationInput {
            quantity: Quantity::from_decimal(dec!(5)),
            unit_price: Money::from_decimal(dec!(1000)),
            discount: Money::from_decimal(dec!(500)),
            tax_rate_percent: dec!(10),
            mode,
            decimal_places: 0,
            rounding: CurrencyRounding::HalfAwayFromZero,
        })?;
        assert_eq!(out.tax_amount.value(), dec!(0));
        assert_eq!(out.net_payable.value(), dec!(4500));
    }

    assert!(
        compute_line_tax(&TaxCalculationInput {
            quantity: Quantity::from_decimal(dec!(1)),
            unit_price: Money::from_decimal(dec!(100)),
            discount: Money::ZERO,
            tax_rate_percent: dec!(101),
            mode: TaxMode::Exclusive,
            decimal_places: 0,
            rounding: CurrencyRounding::HalfAwayFromZero,
        })
        .is_err()
    );

    assert!(
        compute_line_tax(&TaxCalculationInput {
            quantity: Quantity::from_decimal(dec!(1)),
            unit_price: Money::from_decimal(dec!(100)),
            discount: Money::from_decimal(dec!(150)),
            tax_rate_percent: dec!(10),
            mode: TaxMode::Exclusive,
            decimal_places: 0,
            rounding: CurrencyRounding::HalfAwayFromZero,
        })
        .is_err()
    );

    Ok(())
}

#[test]
fn vat_period_summary_handles_payable_and_refundable() -> Result<(), Box<dyn std::error::Error>> {
    let from = NaiveDate::from_ymd_opt(2026, 3, 21).ok_or("bad start")?;
    let to = NaiveDate::from_ymd_opt(2026, 6, 21).ok_or("bad end")?;

    let payable = summarize_vat(
        from,
        to,
        BaseMoney::from_decimal(dec!(1000000)),
        BaseMoney::from_decimal(dec!(100000)),
        BaseMoney::from_decimal(dec!(400000)),
        BaseMoney::from_decimal(dec!(40000)),
        5,
    );
    assert_eq!(payable.net_vat_payable_base.value(), dec!(60000));

    let refund = summarize_vat(
        from,
        to,
        BaseMoney::from_decimal(dec!(200000)),
        BaseMoney::from_decimal(dec!(20000)),
        BaseMoney::from_decimal(dec!(500000)),
        BaseMoney::from_decimal(dec!(50000)),
        3,
    );
    assert_eq!(refund.net_vat_payable_base.value(), dec!(-30000));
    Ok(())
}
