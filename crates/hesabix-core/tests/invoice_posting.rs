//! Tests covering all 7 invoice kinds, installments, commissions, and reversals.

use chrono::NaiveDate;
use hesabix_core::entities::{Currency, FiscalYear, InventoryValuationMethod};
use hesabix_core::ids::{
    AccountId, BusinessId, CurrencyId, DocumentId, FiscalYearId, PersonId, ProductId, UserId,
};
use hesabix_core::invoice::{
    InvoiceAccountMap, InvoiceInput, InvoiceKind, InvoiceLineInput, build_invoice_posting,
};
use hesabix_core::ledger::{build_reversal_document, validate_balanced_document};
use hesabix_core::money::{CurrencyRounding, ExchangeRate, Money, Quantity};
use rust_decimal_macros::dec;

#[test]
fn all_seven_invoice_kinds_produce_balanced_documents() -> Result<(), Box<dyn std::error::Error>> {
    let start_date = NaiveDate::from_ymd_opt(2026, 3, 21).ok_or("bad start")?;
    let end_date = NaiveDate::from_ymd_opt(2027, 3, 20).ok_or("bad end")?;
    let fy = FiscalYear {
        title: "1405".to_owned(),
        start_date,
        end_date,
        is_closed: false,
        inventory_valuation_method: InventoryValuationMethod::WeightedAverage,
    };
    let accs = InvoiceAccountMap {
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
    };

    for kind in [
        InvoiceKind::Sales,
        InvoiceKind::Purchase,
        InvoiceKind::SalesReturn,
        InvoiceKind::PurchaseReturn,
        InvoiceKind::DirectConsumption,
        InvoiceKind::Waste,
        InvoiceKind::Production,
    ] {
        let is_sales = kind == InvoiceKind::Sales;
        let input = InvoiceInput {
            document_id: DocumentId::new_v7(),
            business_id: BusinessId::new_v7(),
            fiscal_year_id: FiscalYearId::new_v7(),
            currency: Currency {
                id: CurrencyId::new_v7(),
                code: "IRR".to_owned(),
                title: "Rial".to_owned(),
                symbol: "﷼".to_owned(),
                decimal_places: 0,
                round_monetary_amounts: true,
                rounding_strategy: CurrencyRounding::HalfAwayFromZero,
            },
            base_decimal_places: 0,
            is_multi_currency: false,
            exchange_rate: ExchangeRate::ONE,
            created_by_user_id: UserId::new_v7(),
            person_id: Some(PersonId::new_v7()),
            salesperson_id: if is_sales {
                Some(PersonId::new_v7())
            } else {
                None
            },
            project_id: None,
            kind,
            document_date: start_date,
            provisional_code: Some("OFF-DEV1-000001".to_owned()),
            lines: vec![InvoiceLineInput {
                product_id: ProductId::new_v7(),
                quantity: Quantity::from_decimal(dec!(2)),
                unit_price: Money::from_decimal(dec!(1000)),
                discount: Money::from_decimal(dec!(200)),
                tax: Money::from_decimal(dec!(180)),
                description: Some("item".to_owned()),
            }],
            installment_interest: if is_sales {
                Money::from_decimal(dec!(100))
            } else {
                Money::ZERO
            },
            commission_amount: if is_sales {
                Money::from_decimal(dec!(50))
            } else {
                Money::ZERO
            },
            description: None,
        };
        let (doc, totals) = build_invoice_posting(&input, &accs, &fy)?;
        let checked = validate_balanced_document(&doc, &fy, false)?;
        assert_eq!(checked.debit, checked.credit);
        assert_eq!(checked.debit_base, checked.credit_base);
        if is_sales {
            assert_eq!(totals.gross.value(), dec!(2000));
            assert_eq!(totals.net.value(), dec!(1800));
            assert_eq!(totals.total_payable.value(), dec!(2080));
        }

        let rev = build_reversal_document(&doc, start_date, input.created_by_user_id);
        let rev_checked = validate_balanced_document(&rev, &fy, false)?;
        assert_eq!(rev_checked.debit, checked.credit);
        assert_eq!(rev_checked.credit, checked.debit);
    }
    Ok(())
}
