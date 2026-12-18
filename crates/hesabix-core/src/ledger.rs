//! Double-entry accounting journal documents and zero-sum balance validation (`R-02`).

use crate::entities::FiscalYear;
use crate::error::DomainError;
use crate::ids::{
    AccountId, BankAccountId, BusinessId, CashRegisterId, CheckId, CurrencyId, DocumentId,
    DocumentLineId, FiscalYearId, PersonId, PettyCashId, ProductId, ProjectId, UserId,
};
use crate::money::{BaseMoney, ExchangeRate, Money, Quantity};
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Type of accounting journal voucher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DocumentType {
    /// Manual journal entry.
    Journal,
    /// Opening balance entry.
    OpeningBalance,
    /// Sales invoice posting.
    InvoiceSales,
    /// Purchase invoice posting.
    InvoicePurchase,
    /// Sales return posting.
    InvoiceSalesReturn,
    /// Purchase return posting.
    InvoicePurchaseReturn,
    /// Direct consumption posting.
    InvoiceDirectConsumption,
    /// Waste / shrinkage posting.
    InvoiceWaste,
    /// Production posting.
    InvoiceProduction,
    /// Receipt voucher.
    Receipt,
    /// Payment voucher.
    Payment,
    /// Internal cash/bank transfer.
    Transfer,
    /// Expense/income voucher.
    ExpenseIncome,
    /// Reversal of a posted document.
    Reversal,
}

/// Lifecycle state of an accounting document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DocumentStatus {
    /// Editable draft (not included in posted trial balance).
    #[default]
    Draft,
    /// Immutable posted voucher (enforced zero-sum in doc & base currency).
    Posted,
    /// Voided via an explicit reversal voucher.
    Reversed,
}

/// Single debit/credit article inside a `JournalDocument`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentLine {
    /// Unique line identifier.
    pub id: DocumentLineId,
    /// Account reference.
    pub account_id: AccountId,
    /// Optional counterparty reference.
    pub person_id: Option<PersonId>,
    /// Optional product reference.
    pub product_id: Option<ProductId>,
    /// Optional bank account reference.
    pub bank_account_id: Option<BankAccountId>,
    /// Optional cash register reference.
    pub cash_register_id: Option<CashRegisterId>,
    /// Optional petty cash reference.
    pub petty_cash_id: Option<PettyCashId>,
    /// Optional check reference.
    pub check_id: Option<CheckId>,
    /// Optional quantity (`NUMERIC(18,6)`).
    pub quantity: Option<Quantity>,
    /// Debit in document currency (`>= 0`).
    pub debit: Money,
    /// Credit in document currency (`>= 0`).
    pub credit: Money,
    /// FX rate (`1 doc unit = exchange_rate * base unit`).
    pub exchange_rate: ExchangeRate,
    /// Debit converted to base currency (`>= 0`).
    pub debit_base: BaseMoney,
    /// Credit converted to base currency (`>= 0`).
    pub credit_base: BaseMoney,
    /// Optional description.
    pub description: Option<String>,
}

/// Double-entry journal document header + lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalDocument {
    /// Document UUIDv7.
    pub id: DocumentId,
    /// Tenant business UUIDv7.
    pub business_id: BusinessId,
    /// Fiscal year UUIDv7.
    pub fiscal_year_id: FiscalYearId,
    /// Document currency UUIDv7.
    pub currency_id: CurrencyId,
    /// Creator user UUIDv7.
    pub created_by_user_id: UserId,
    /// Canonical server-assigned code (empty string while offline pending sync).
    pub code: Option<String>,
    /// Immutable offline provisional code if created while disconnected.
    pub provisional_code: Option<String>,
    /// Document accounting date (UTC Gregorian).
    pub document_date: NaiveDate,
    /// Registration timestamp (UTC).
    pub registered_at: DateTime<Utc>,
    /// Document category.
    pub document_type: DocumentType,
    /// Lifecycle status.
    pub status: DocumentStatus,
    /// Proforma flag (non-posting quote/draft).
    pub is_proforma: bool,
    /// Optional project/cost-center tag.
    pub project_id: Option<ProjectId>,
    /// Header description.
    pub description: Option<String>,
    /// Balanced journal lines.
    pub lines: Vec<DocumentLine>,
}

/// Computed totals across a journal document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentTotals {
    /// Total debit in document currency.
    pub debit: Money,
    /// Total credit in document currency.
    pub credit: Money,
    /// Total debit in base currency.
    pub debit_base: BaseMoney,
    /// Total credit in base currency.
    pub credit_base: BaseMoney,
}

/// Validates a `JournalDocument` before posting or committing from offline sync.
///
/// Enforces:
/// - open fiscal year containing `document_date`,
/// - `MC = OFF` single-currency unit rate (`1`),
/// - non-empty lines with non-negative debit/credit (never both positive on one line),
/// - exact zero-sum balance in document currency AND base currency.
pub fn validate_balanced_document(
    doc: &JournalDocument,
    fiscal_year: &FiscalYear,
    is_multi_currency: bool,
) -> Result<DocumentTotals, DomainError> {
    fiscal_year.ensure_open_for_date(doc.document_date)?;
    if doc.lines.is_empty() {
        return Err(DomainError::EmptyDocument);
    }

    let mut total_debit = Decimal::ZERO;
    let mut total_credit = Decimal::ZERO;
    let mut total_debit_base = Decimal::ZERO;
    let mut total_credit_base = Decimal::ZERO;

    for (index, line) in doc.lines.iter().enumerate() {
        if line.debit.value() < Decimal::ZERO || line.credit.value() < Decimal::ZERO {
            return Err(DomainError::InvalidLine {
                index,
                reason: "debit and credit must be non-negative".to_owned(),
            });
        }
        if line.debit_base.value() < Decimal::ZERO || line.credit_base.value() < Decimal::ZERO {
            return Err(DomainError::InvalidLine {
                index,
                reason: "base debit and credit must be non-negative".to_owned(),
            });
        }
        if line.debit.value() > Decimal::ZERO && line.credit.value() > Decimal::ZERO {
            return Err(DomainError::InvalidLine {
                index,
                reason: "a single line cannot have both positive debit and credit".to_owned(),
            });
        }
        if line.debit.value() == Decimal::ZERO && line.credit.value() == Decimal::ZERO {
            return Err(DomainError::InvalidLine {
                index,
                reason: "line must have either debit or credit > 0".to_owned(),
            });
        }
        if line.exchange_rate.value() <= Decimal::ZERO {
            return Err(DomainError::InvalidExchangeRate(line.exchange_rate.value()));
        }
        if !is_multi_currency && line.exchange_rate.value() != Decimal::ONE {
            return Err(DomainError::MultiCurrencyDisabled(
                line.exchange_rate.value(),
            ));
        }
        if !is_multi_currency
            && (line.debit_base.value() != line.debit.value()
                || line.credit_base.value() != line.credit.value())
        {
            return Err(DomainError::InvalidLine {
                index,
                reason: "single-currency base amount must equal document amount".to_owned(),
            });
        }

        total_debit = total_debit
            .checked_add(line.debit.value())
            .ok_or(DomainError::ArithmeticOverflow)?;
        total_credit = total_credit
            .checked_add(line.credit.value())
            .ok_or(DomainError::ArithmeticOverflow)?;
        total_debit_base = total_debit_base
            .checked_add(line.debit_base.value())
            .ok_or(DomainError::ArithmeticOverflow)?;
        total_credit_base = total_credit_base
            .checked_add(line.credit_base.value())
            .ok_or(DomainError::ArithmeticOverflow)?;
    }

    if total_debit != total_credit {
        return Err(DomainError::UnbalancedDocument {
            debit: total_debit,
            credit: total_credit,
        });
    }
    if total_debit_base != total_credit_base {
        return Err(DomainError::UnbalancedBaseCurrency {
            debit_base: total_debit_base,
            credit_base: total_credit_base,
        });
    }

    Ok(DocumentTotals {
        debit: Money::from_decimal(total_debit),
        credit: Money::from_decimal(total_credit),
        debit_base: BaseMoney::from_decimal(total_debit_base),
        credit_base: BaseMoney::from_decimal(total_credit_base),
    })
}

/// Builds a balancing reversal voucher swapping every line's debit and credit.
pub fn build_reversal_document(
    original: &JournalDocument,
    reversal_date: NaiveDate,
    user_id: UserId,
) -> JournalDocument {
    let lines = original
        .lines
        .iter()
        .map(|l| DocumentLine {
            id: DocumentLineId::new_v7(),
            account_id: l.account_id,
            person_id: l.person_id,
            product_id: l.product_id,
            bank_account_id: l.bank_account_id,
            cash_register_id: l.cash_register_id,
            petty_cash_id: l.petty_cash_id,
            check_id: l.check_id,
            quantity: l.quantity,
            debit: l.credit,
            credit: l.debit,
            exchange_rate: l.exchange_rate,
            debit_base: l.credit_base,
            credit_base: l.debit_base,
            description: l.description.clone(),
        })
        .collect();

    JournalDocument {
        id: DocumentId::new_v7(),
        business_id: original.business_id,
        fiscal_year_id: original.fiscal_year_id,
        currency_id: original.currency_id,
        created_by_user_id: user_id,
        code: None,
        provisional_code: None,
        document_date: reversal_date,
        registered_at: Utc::now(),
        document_type: DocumentType::Reversal,
        status: DocumentStatus::Posted,
        is_proforma: false,
        project_id: original.project_id,
        description: Some(format!("Reversal of document {}", original.id)),
        lines,
    }
}
