//! Balanced double-entry posting builder for all 7 Hesabix invoice kinds.

use crate::entities::{Currency, FiscalYear};
use crate::error::DomainError;
use crate::ids::{
    AccountId, BusinessId, DocumentId, DocumentLineId, FiscalYearId, PersonId, ProductId,
    ProjectId, UserId,
};
use crate::ledger::{
    DocumentLine, DocumentStatus, DocumentType, JournalDocument, validate_balanced_document,
};
use crate::money::{BaseMoney, ExchangeRate, Money, Quantity};
use chrono::{NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Commercial invoice kinds supported by Hesabix v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum InvoiceKind {
    /// Sales invoice (`INVOICE_SALES`).
    Sales,
    /// Purchase invoice (`INVOICE_PURCHASE`).
    Purchase,
    /// Sales return (`INVOICE_SALES_RETURN`).
    SalesReturn,
    /// Purchase return (`INVOICE_PURCHASE_RETURN`).
    PurchaseReturn,
    /// Direct consumption (`INVOICE_DIRECT_CONSUMPTION`).
    DirectConsumption,
    /// Inventory waste / spoilage (`INVOICE_WASTE`).
    Waste,
    /// Production output invoice (`INVOICE_PRODUCTION`).
    Production,
}

impl InvoiceKind {
    /// Corresponding journal document type.
    #[must_use]
    pub const fn document_type(self) -> DocumentType {
        match self {
            Self::Sales => DocumentType::InvoiceSales,
            Self::Purchase => DocumentType::InvoicePurchase,
            Self::SalesReturn => DocumentType::InvoiceSalesReturn,
            Self::PurchaseReturn => DocumentType::InvoicePurchaseReturn,
            Self::DirectConsumption => DocumentType::InvoiceDirectConsumption,
            Self::Waste => DocumentType::InvoiceWaste,
            Self::Production => DocumentType::InvoiceProduction,
        }
    }
}

/// Account mapping used to emit balanced journal lines for an invoice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InvoiceAccountMap {
    /// Counterparty receivable/payable account (e.g., `10401`).
    pub person_account_id: AccountId,
    /// Sales revenue account (`50001`).
    pub revenue_account_id: AccountId,
    /// Sales return account (`50002`).
    pub sales_return_account_id: AccountId,
    /// Sales discount account (`50003`).
    pub sales_discount_account_id: AccountId,
    /// Output VAT/tax payable account (`20101`).
    pub output_tax_account_id: AccountId,
    /// Inventory / purchase expense account.
    pub inventory_account_id: AccountId,
    /// Input VAT/tax receivable account.
    pub input_tax_account_id: AccountId,
    /// Purchase discount account.
    pub purchase_discount_account_id: AccountId,
    /// Expense account for direct consumption / waste.
    pub expense_account_id: AccountId,
    /// Unearned installment interest account (if installment plan used).
    pub unearned_interest_account_id: Option<AccountId>,
    /// Commission expense account (if salesperson commission applies).
    pub commission_expense_account_id: Option<AccountId>,
    /// Commission payable account.
    pub commission_payable_account_id: Option<AccountId>,
}

/// Single line item input for invoice posting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InvoiceLineInput {
    /// Product or service UUIDv7.
    pub product_id: ProductId,
    /// Quantity (`> 0`).
    pub quantity: Quantity,
    /// Unit price in document currency (`>= 0`).
    pub unit_price: Money,
    /// Line discount in document currency (`>= 0`).
    pub discount: Money,
    /// Line tax in document currency (`>= 0`).
    pub tax: Money,
    /// Optional description.
    pub description: Option<String>,
}

/// Complete invoice input used to calculate totals and balanced double-entry postings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceInput {
    /// Document UUIDv7.
    pub document_id: DocumentId,
    /// Business UUIDv7.
    pub business_id: BusinessId,
    /// Fiscal year UUIDv7.
    pub fiscal_year_id: FiscalYearId,
    /// Invoice currency metadata.
    pub currency: Currency,
    /// Base currency decimal places.
    pub base_decimal_places: u32,
    /// Multi-currency flag (`MC = ON/OFF`).
    pub is_multi_currency: bool,
    /// Exchange rate (`1` when `MC = OFF`).
    pub exchange_rate: ExchangeRate,
    /// Creator user ID.
    pub created_by_user_id: UserId,
    /// Optional counterparty person ID.
    pub person_id: Option<PersonId>,
    /// Optional salesperson ID (for commissions).
    pub salesperson_id: Option<PersonId>,
    /// Optional project ID.
    pub project_id: Option<ProjectId>,
    /// Invoice kind.
    pub kind: InvoiceKind,
    /// Accounting date.
    pub document_date: NaiveDate,
    /// Optional provisional offline code.
    pub provisional_code: Option<String>,
    /// Invoice lines.
    pub lines: Vec<InvoiceLineInput>,
    /// Optional installment interest added to receivable.
    pub installment_interest: Money,
    /// Optional salesperson commission amount.
    pub commission_amount: Money,
    /// Optional header description.
    pub description: Option<String>,
}

/// Calculated commercial totals of an invoice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct InvoiceTotals {
    /// Sum of `unit_price * qty`.
    pub gross: Money,
    /// Sum of line discounts.
    pub discount: Money,
    /// `gross - discount`.
    pub net: Money,
    /// Sum of line taxes.
    pub tax: Money,
    /// `net + tax + installment_interest`.
    pub total_payable: Money,
}

/// Computes invoice totals cleanly with exact checked decimal arithmetic.
pub fn compute_invoice_totals(input: &InvoiceInput) -> Result<InvoiceTotals, DomainError> {
    if input.lines.is_empty() {
        return Err(DomainError::EmptyDocument);
    }
    let dp = input.currency.decimal_places;
    let strat = input.currency.rounding_strategy;

    let mut gross = Money::ZERO;
    let mut discount = Money::ZERO;
    let mut tax = Money::ZERO;

    for (idx, line) in input.lines.iter().enumerate() {
        if line.quantity.value() <= Decimal::ZERO {
            return Err(DomainError::InvalidLine {
                index: idx,
                reason: "invoice line quantity must be > 0".to_owned(),
            });
        }
        if line.unit_price.value() < Decimal::ZERO
            || line.discount.value() < Decimal::ZERO
            || line.tax.value() < Decimal::ZERO
        {
            return Err(DomainError::InvalidLine {
                index: idx,
                reason: "price, discount, and tax must be non-negative".to_owned(),
            });
        }
        let line_gross = Money::from_unit_price_qty(line.unit_price, line.quantity, dp, strat)?;
        if line.discount.value() > line_gross.value() {
            return Err(DomainError::InvalidLine {
                index: idx,
                reason: "line discount exceeds line gross".to_owned(),
            });
        }
        gross = gross.checked_add(line_gross)?;
        discount = discount.checked_add(line.discount.round_dp_with(dp, strat))?;
        tax = tax.checked_add(line.tax.round_dp_with(dp, strat))?;
    }

    let net = gross.checked_sub(discount)?;
    let total_payable = net
        .checked_add(tax)?
        .checked_add(input.installment_interest.round_dp_with(dp, strat))?;

    Ok(InvoiceTotals {
        gross,
        discount,
        net,
        tax,
        total_payable,
    })
}

#[derive(Clone, Copy)]
struct LineCtx {
    rate: ExchangeRate,
    base_dp: u32,
    strategy: crate::money::CurrencyRounding,
    is_mc: bool,
}

fn push_line(
    out: &mut Vec<DocumentLine>,
    account_id: AccountId,
    person_id: Option<PersonId>,
    debit: Money,
    credit: Money,
    ctx: LineCtx,
    desc: &str,
) -> Result<(), DomainError> {
    if debit.value() == Decimal::ZERO && credit.value() == Decimal::ZERO {
        return Ok(());
    }
    let debit_base = if ctx.is_mc {
        debit.to_base(ctx.rate, ctx.base_dp, ctx.strategy)?
    } else {
        BaseMoney::from_decimal(debit.value())
    };
    let credit_base = if ctx.is_mc {
        credit.to_base(ctx.rate, ctx.base_dp, ctx.strategy)?
    } else {
        BaseMoney::from_decimal(credit.value())
    };
    out.push(DocumentLine {
        id: DocumentLineId::new_v7(),
        account_id,
        person_id,
        product_id: None,
        bank_account_id: None,
        cash_register_id: None,
        petty_cash_id: None,
        check_id: None,
        quantity: None,
        debit,
        credit,
        exchange_rate: ctx.rate,
        debit_base,
        credit_base,
        description: Some(desc.to_owned()),
    });
    Ok(())
}

/// Reconciles any sub-unit FX rounding residual onto the largest-side first matching line
/// so `SUM(debit_base) == SUM(credit_base)` exactly after rounding.
fn reconcile_base_rounding(lines: &mut [DocumentLine]) -> Result<(), DomainError> {
    let sum_dr: Decimal = lines.iter().map(|l| l.debit_base.value()).sum();
    let sum_cr: Decimal = lines.iter().map(|l| l.credit_base.value()).sum();
    let diff = sum_dr
        .checked_sub(sum_cr)
        .ok_or(DomainError::ArithmeticOverflow)?;
    if diff == Decimal::ZERO {
        return Ok(());
    }
    if diff > Decimal::ZERO {
        if let Some(target) = lines
            .iter_mut()
            .find(|l| l.credit_base.value() > Decimal::ZERO)
        {
            target.credit_base = BaseMoney::from_decimal(
                target
                    .credit_base
                    .value()
                    .checked_add(diff)
                    .ok_or(DomainError::ArithmeticOverflow)?,
            );
        }
    } else if let Some(target) = lines
        .iter_mut()
        .find(|l| l.debit_base.value() > Decimal::ZERO)
    {
        target.debit_base = BaseMoney::from_decimal(
            target
                .debit_base
                .value()
                .checked_sub(diff)
                .ok_or(DomainError::ArithmeticOverflow)?,
        );
    }
    Ok(())
}

/// Builds a validated, balanced `JournalDocument` for any of the 7 invoice kinds.
pub fn build_invoice_posting(
    input: &InvoiceInput,
    accounts: &InvoiceAccountMap,
    fiscal_year: &FiscalYear,
) -> Result<(JournalDocument, InvoiceTotals), DomainError> {
    let totals = compute_invoice_totals(input)?;
    let rate = if input.is_multi_currency {
        input.exchange_rate
    } else {
        ExchangeRate::ONE
    };
    if rate.value() <= Decimal::ZERO {
        return Err(DomainError::InvalidExchangeRate(rate.value()));
    }
    let is_mc = input.is_multi_currency;
    let ctx = LineCtx {
        rate,
        base_dp: input.base_decimal_places,
        strategy: input.currency.rounding_strategy,
        is_mc,
    };
    let mut lines: Vec<DocumentLine> = Vec::with_capacity(6);

    match input.kind {
        InvoiceKind::Sales => {
            push_line(
                &mut lines,
                accounts.person_account_id,
                input.person_id,
                totals.total_payable,
                Money::ZERO,
                ctx,
                "invoice_sales_receivable",
            )?;
            push_line(
                &mut lines,
                accounts.sales_discount_account_id,
                None,
                totals.discount,
                Money::ZERO,
                ctx,
                "invoice_sales_discount",
            )?;
            push_line(
                &mut lines,
                accounts.revenue_account_id,
                None,
                Money::ZERO,
                totals.gross,
                ctx,
                "invoice_sales_revenue",
            )?;
            push_line(
                &mut lines,
                accounts.output_tax_account_id,
                None,
                Money::ZERO,
                totals.tax,
                ctx,
                "invoice_sales_tax",
            )?;
            if input.installment_interest.value() > Decimal::ZERO {
                let interest_acc = accounts.unearned_interest_account_id.ok_or_else(|| {
                    DomainError::Validation("missing unearned interest account".to_owned())
                })?;
                push_line(
                    &mut lines,
                    interest_acc,
                    None,
                    Money::ZERO,
                    input.installment_interest,
                    ctx,
                    "invoice_installment_interest",
                )?;
            }
        }
        InvoiceKind::SalesReturn => {
            push_line(
                &mut lines,
                accounts.sales_return_account_id,
                None,
                totals.gross,
                Money::ZERO,
                ctx,
                "invoice_sales_return",
            )?;
            push_line(
                &mut lines,
                accounts.output_tax_account_id,
                None,
                totals.tax,
                Money::ZERO,
                ctx,
                "invoice_sales_return_tax",
            )?;
            push_line(
                &mut lines,
                accounts.person_account_id,
                input.person_id,
                Money::ZERO,
                totals.total_payable,
                ctx,
                "invoice_sales_return_receivable",
            )?;
            push_line(
                &mut lines,
                accounts.sales_discount_account_id,
                None,
                Money::ZERO,
                totals.discount,
                ctx,
                "invoice_sales_return_discount",
            )?;
        }
        InvoiceKind::Purchase => {
            push_line(
                &mut lines,
                accounts.inventory_account_id,
                None,
                totals.gross,
                Money::ZERO,
                ctx,
                "invoice_purchase_inventory",
            )?;
            push_line(
                &mut lines,
                accounts.input_tax_account_id,
                None,
                totals.tax,
                Money::ZERO,
                ctx,
                "invoice_purchase_tax",
            )?;
            push_line(
                &mut lines,
                accounts.person_account_id,
                input.person_id,
                Money::ZERO,
                totals.total_payable,
                ctx,
                "invoice_purchase_payable",
            )?;
            push_line(
                &mut lines,
                accounts.purchase_discount_account_id,
                None,
                Money::ZERO,
                totals.discount,
                ctx,
                "invoice_purchase_discount",
            )?;
        }
        InvoiceKind::PurchaseReturn => {
            push_line(
                &mut lines,
                accounts.person_account_id,
                input.person_id,
                totals.total_payable,
                Money::ZERO,
                ctx,
                "invoice_purchase_return_payable",
            )?;
            push_line(
                &mut lines,
                accounts.purchase_discount_account_id,
                None,
                totals.discount,
                Money::ZERO,
                ctx,
                "invoice_purchase_return_discount",
            )?;
            push_line(
                &mut lines,
                accounts.inventory_account_id,
                None,
                Money::ZERO,
                totals.gross,
                ctx,
                "invoice_purchase_return_inventory",
            )?;
            push_line(
                &mut lines,
                accounts.input_tax_account_id,
                None,
                Money::ZERO,
                totals.tax,
                ctx,
                "invoice_purchase_return_tax",
            )?;
        }
        InvoiceKind::DirectConsumption | InvoiceKind::Waste => {
            push_line(
                &mut lines,
                accounts.expense_account_id,
                None,
                totals.net,
                Money::ZERO,
                ctx,
                "invoice_consumption_or_waste",
            )?;
            push_line(
                &mut lines,
                accounts.inventory_account_id,
                None,
                Money::ZERO,
                totals.net,
                ctx,
                "invoice_inventory_out",
            )?;
        }
        InvoiceKind::Production => {
            push_line(
                &mut lines,
                accounts.inventory_account_id,
                None,
                totals.net,
                Money::ZERO,
                ctx,
                "invoice_production_in",
            )?;
            push_line(
                &mut lines,
                accounts.expense_account_id,
                None,
                Money::ZERO,
                totals.net,
                ctx,
                "invoice_production_wip",
            )?;
        }
    }

    if input.commission_amount.value() > Decimal::ZERO {
        let exp = accounts.commission_expense_account_id.ok_or_else(|| {
            DomainError::Validation("missing commission expense account".to_owned())
        })?;
        let pay = accounts.commission_payable_account_id.ok_or_else(|| {
            DomainError::Validation("missing commission payable account".to_owned())
        })?;
        push_line(
            &mut lines,
            exp,
            None,
            input.commission_amount,
            Money::ZERO,
            ctx,
            "salesperson_commission_expense",
        )?;
        push_line(
            &mut lines,
            pay,
            input.salesperson_id,
            Money::ZERO,
            input.commission_amount,
            ctx,
            "salesperson_commission_payable",
        )?;
    }

    if is_mc {
        reconcile_base_rounding(&mut lines)?;
    }

    let doc = JournalDocument {
        id: input.document_id,
        business_id: input.business_id,
        fiscal_year_id: input.fiscal_year_id,
        currency_id: input.currency.id,
        created_by_user_id: input.created_by_user_id,
        code: None,
        provisional_code: input.provisional_code.clone(),
        document_date: input.document_date,
        registered_at: Utc::now(),
        document_type: input.kind.document_type(),
        status: DocumentStatus::Posted,
        is_proforma: false,
        project_id: input.project_id,
        description: input.description.clone(),
        lines,
    };

    validate_balanced_document(&doc, fiscal_year, is_mc)?;
    Ok((doc, totals))
}
