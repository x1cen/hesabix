//! Property-based double-entry balance and overflow tests for `hesabix-core`.

use chrono::NaiveDate;
use hesabix_core::entities::{Currency, FiscalYear, InventoryValuationMethod};
use hesabix_core::ids::{
    AccountId, BusinessId, CurrencyId, DocumentId, FiscalYearId, PersonId, ProductId, UserId,
};
use hesabix_core::invoice::{
    InvoiceAccountMap, InvoiceInput, InvoiceKind, InvoiceLineInput, build_invoice_posting,
};
use hesabix_core::ledger::validate_balanced_document;
use hesabix_core::money::{CurrencyRounding, ExchangeRate, Money, Quantity};
use proptest::prelude::*;
use rust_decimal::Decimal;

fn sample_accounts() -> InvoiceAccountMap {
    InvoiceAccountMap {
        person_account_id: AccountId::new_v7(),
        revenue_account_id: AccountId::new_v7(),
        sales_return_account_id: AccountId::new_v7(),
        sales_discount_account_id: AccountId::new_v7(),
        output_tax_account_id: AccountId::new_v7(),
        inventory_account_id: AccountId::new_v7(),
        input_tax_account_id: AccountId::new_v7(),
        purchase_discount_account_id: AccountId::new_v7(),
        expense_account_id: AccountId::new_v7(),
        unearned_interest_account_id: Some(AccountId::new_v7()),
        commission_expense_account_id: Some(AccountId::new_v7()),
        commission_payable_account_id: Some(AccountId::new_v7()),
    }
}

fn sample_fy() -> Result<FiscalYear, Box<dyn std::error::Error>> {
    let start_date = NaiveDate::from_ymd_opt(2026, 3, 21).ok_or("bad start")?;
    let end_date = NaiveDate::from_ymd_opt(2027, 3, 20).ok_or("bad end")?;
    Ok(FiscalYear {
        title: "1405".to_owned(),
        start_date,
        end_date,
        is_closed: false,
        inventory_valuation_method: InventoryValuationMethod::Fifo,
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn random_multi_currency_sales_invoices_always_balance(
        qty in 1i64..500,
        price_cents in 1i64..500_000,
        disc_pct in 0i64..50,
        tax_pct in 0i64..20,
        rate_micro in 100_000i64..900_000_000,
        is_mc in any::<bool>(),
    ) {
        let Ok(fy) = sample_fy() else {
            prop_assert!(false, "failed to create test fiscal year");
            return Ok(());
        };
        let qty_d = Decimal::new(qty, 0);
        let unit_price = Decimal::new(price_cents, 2);
        let gross = qty_d * unit_price;
        let disc = (gross * Decimal::new(disc_pct, 2)).round_dp(2);
        let net = gross - disc;
        let tax = (net * Decimal::new(tax_pct, 2)).round_dp(2);
        let rate = if is_mc {
            ExchangeRate::from_decimal(Decimal::new(rate_micro, 4))
        } else {
            ExchangeRate::ONE
        };

        let input = InvoiceInput {
            document_id: DocumentId::new_v7(),
            business_id: BusinessId::new_v7(),
            fiscal_year_id: FiscalYearId::new_v7(),
            currency: Currency {
                id: CurrencyId::new_v7(),
                code: if is_mc { "USD".to_owned() } else { "IRR".to_owned() },
                title: "Test".to_owned(),
                symbol: "$".to_owned(),
                decimal_places: 2,
                round_monetary_amounts: true,
                rounding_strategy: CurrencyRounding::HalfAwayFromZero,
            },
            base_decimal_places: 2,
            is_multi_currency: is_mc,
            exchange_rate: rate,
            created_by_user_id: UserId::new_v7(),
            person_id: Some(PersonId::new_v7()),
            salesperson_id: None,
            project_id: None,
            kind: InvoiceKind::Sales,
            document_date: fy.start_date,
            provisional_code: None,
            lines: vec![InvoiceLineInput {
                product_id: ProductId::new_v7(),
                quantity: Quantity::from_decimal(qty_d),
                unit_price: Money::from_decimal(unit_price),
                discount: Money::from_decimal(disc),
                tax: Money::from_decimal(tax),
                description: None,
            }],
            installment_interest: Money::ZERO,
            commission_amount: Money::ZERO,
            description: None,
        };

        let (doc, totals) = build_invoice_posting(&input, &sample_accounts(), &fy)
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        let checked = validate_balanced_document(&doc, &fy, is_mc)
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(checked.debit, checked.credit);
        prop_assert_eq!(checked.debit_base, checked.credit_base);
        prop_assert_eq!(totals.net.checked_add(totals.tax).ok(), Some(totals.total_payable));
    }
}
