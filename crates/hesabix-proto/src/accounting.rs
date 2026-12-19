//! Core accounting `/api/v2/*` DTOs with string-encoded fixed-point decimals.

use chrono::{DateTime, NaiveDate, Utc};
use hesabix_core::calendar::CalendarType;
use hesabix_core::entities::{
    AccountType, BusinessField, BusinessType, CheckDirection, CheckStatus, InventoryNegativePolicy,
    InventoryValuationMethod, PersonType, ProductItemType, WarehouseDocStatus, WarehouseDocType,
};
use hesabix_core::ids::{
    AccountId, BankAccountId, BusinessId, CashRegisterId, CategoryId, CheckId, CurrencyId,
    DocumentId, DocumentLineId, FiscalYearId, PersonGroupId, PersonId, PettyCashId, ProductId,
    ProjectId, WarehouseDocumentId, WarehouseId,
};
use hesabix_core::invoice::{InvoiceAccountMap, InvoiceKind, InvoiceLineInput, InvoiceTotals};
use hesabix_core::ledger::{DocumentStatus, DocumentType};
use hesabix_core::money::{BaseMoney, CurrencyRounding, ExchangeRate, Money, Quantity};
use hesabix_core::numbering::ResetPeriod;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Currency DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CurrencyDto {
    /// Currency UUIDv7.
    pub id: CurrencyId,
    /// Short code (`IRR`, `USD`, `EUR`).
    pub code: String,
    /// Title.
    pub title: String,
    /// Symbol.
    pub symbol: String,
    /// Decimal places (`0` or `2`).
    pub decimal_places: u32,
    /// Rounding toggle.
    pub round_monetary_amounts: bool,
    /// Rounding strategy.
    pub rounding_strategy: CurrencyRounding,
}

/// Request to create a new tenant business.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateBusinessRequest {
    /// Display name.
    pub name: String,
    /// Type classification.
    pub business_type: BusinessType,
    /// Economic field.
    pub business_field: BusinessField,
    /// Default base currency ID.
    pub default_currency_id: CurrencyId,
    /// Optional national ID.
    pub national_id: Option<String>,
    /// Optional economic ID.
    pub economic_id: Option<String>,
    /// Negative inventory policy.
    pub inventory_negative_policy: Option<InventoryNegativePolicy>,
}

/// Business summary DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BusinessDto {
    /// Business UUIDv7.
    pub id: BusinessId,
    /// Name.
    pub name: String,
    /// Type.
    pub business_type: BusinessType,
    /// Field.
    pub business_field: BusinessField,
    /// Default currency ID.
    pub default_currency_id: CurrencyId,
    /// Multi-currency flag (`MC = ON` iff secondary currencies exist).
    pub is_multi_currency: bool,
    /// Negative inventory policy.
    pub inventory_negative_policy: InventoryNegativePolicy,
    /// Created UTC timestamp.
    pub created_at: DateTime<Utc>,
}

/// Fiscal year creation / representation DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FiscalYearDto {
    /// Fiscal year UUIDv7.
    pub id: FiscalYearId,
    /// Business ID.
    pub business_id: BusinessId,
    /// Title (e.g., `1405`).
    pub title: String,
    /// Inclusive start date (Gregorian ISO).
    pub start_date: NaiveDate,
    /// Inclusive end date (Gregorian ISO).
    pub end_date: NaiveDate,
    /// Closed flag.
    pub is_closed: bool,
    /// Costing method.
    pub inventory_valuation_method: InventoryValuationMethod,
}

/// Numbering rule DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NumberingSettingDto {
    /// Document type key.
    pub document_type: String,
    /// Optional prefix.
    pub prefix: Option<String>,
    /// Include date segment.
    pub include_date: bool,
    /// Calendar used for date formatting and resets.
    pub calendar_type: CalendarType,
    /// Segment separator.
    pub separator: String,
    /// Starting counter number.
    pub start_number: u64,
    /// Padding width.
    pub number_padding: usize,
    /// Reset period.
    pub reset_period: ResetPeriod,
    /// Active toggle.
    pub is_active: bool,
}

/// Account (Chart of Accounts) DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AccountDto {
    /// Account UUIDv7.
    pub id: AccountId,
    /// Optional parent account.
    pub parent_id: Option<AccountId>,
    /// Unique code within business.
    pub code: String,
    /// Account name.
    pub name: String,
    /// Account type.
    pub account_type: AccountType,
    /// Server sync version.
    pub version: i64,
}

/// Person (counterparty) DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PersonDto {
    /// Person UUIDv7.
    pub id: PersonId,
    /// Optional person group ID.
    pub person_group_id: Option<PersonGroupId>,
    /// Unique numeric/string code within business.
    pub code: String,
    /// Required alias/display name.
    pub alias_name: String,
    /// Role types.
    pub person_types: Vec<PersonType>,
    /// Optional phone.
    pub phone: Option<String>,
    /// Optional email.
    pub email: Option<String>,
    /// Optional address.
    pub address: Option<String>,
    /// Optional national ID.
    pub national_id: Option<String>,
    /// Server sync version.
    pub version: i64,
}

/// Product / Service DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProductDto {
    /// Product UUIDv7.
    pub id: ProductId,
    /// Optional category ID.
    pub category_id: Option<CategoryId>,
    /// Unique SKU/code within business.
    pub code: String,
    /// Product or service name.
    pub name: String,
    /// Product vs Service.
    pub item_type: ProductItemType,
    /// Default sale price (decimal string).
    pub sale_price: Money,
    /// Default purchase price (decimal string).
    pub purchase_price: Money,
    /// Optional barcode.
    pub barcode: Option<String>,
    /// Unit label.
    pub unit: String,
    /// Server sync version.
    pub version: i64,
}

/// Warehouse DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WarehouseDto {
    /// Warehouse UUIDv7.
    pub id: WarehouseId,
    /// Unique code within business.
    pub code: String,
    /// Warehouse name.
    pub name: String,
    /// Active flag.
    pub is_active: bool,
    /// Server sync version.
    pub version: i64,
}

/// Warehouse document DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WarehouseDocDto {
    /// Document ID.
    pub id: WarehouseDocumentId,
    /// Fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Canonical code (None while pending offline sync).
    pub code: Option<String>,
    /// Provisional offline code (`OFF-...`).
    pub provisional_code: Option<String>,
    /// Document date.
    pub document_date: NaiveDate,
    /// Type.
    pub doc_type: WarehouseDocType,
    /// Status.
    pub status: WarehouseDocStatus,
    /// Source warehouse (for issue/transfer).
    pub warehouse_id_from: Option<WarehouseId>,
    /// Target warehouse (for receipt/transfer).
    pub warehouse_id_to: Option<WarehouseId>,
    /// Line items.
    pub lines: Vec<WarehouseDocLineDto>,
}

/// Warehouse document line DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WarehouseDocLineDto {
    /// Product ID.
    pub product_id: ProductId,
    /// Quantity (`> 0`).
    pub quantity: Quantity,
    /// Unit cost in base currency (required for receipts).
    pub unit_cost_base: Option<BaseMoney>,
}

/// Journal line DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DocumentLineDto {
    /// Line UUIDv7.
    pub id: DocumentLineId,
    /// Account UUIDv7.
    pub account_id: AccountId,
    /// Optional person ID.
    pub person_id: Option<PersonId>,
    /// Optional product ID.
    pub product_id: Option<ProductId>,
    /// Optional bank account ID.
    pub bank_account_id: Option<BankAccountId>,
    /// Optional cash register ID.
    pub cash_register_id: Option<CashRegisterId>,
    /// Optional petty cash ID.
    pub petty_cash_id: Option<PettyCashId>,
    /// Optional check ID.
    pub check_id: Option<CheckId>,
    /// Optional quantity.
    pub quantity: Option<Quantity>,
    /// Debit in document currency.
    pub debit: Money,
    /// Credit in document currency.
    pub credit: Money,
    /// Exchange rate.
    pub exchange_rate: ExchangeRate,
    /// Debit in base currency.
    pub debit_base: BaseMoney,
    /// Credit in base currency.
    pub credit_base: BaseMoney,
    /// Description.
    pub description: Option<String>,
}

/// Journal document DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DocumentDto {
    /// Document UUIDv7.
    pub id: DocumentId,
    /// Fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Currency ID.
    pub currency_id: CurrencyId,
    /// Optional project ID.
    pub project_id: Option<ProjectId>,
    /// Canonical code.
    pub code: Option<String>,
    /// Immutable provisional offline code.
    pub provisional_code: Option<String>,
    /// Document date.
    pub document_date: NaiveDate,
    /// Document type.
    pub document_type: DocumentType,
    /// Status.
    pub status: DocumentStatus,
    /// Proforma flag.
    pub is_proforma: bool,
    /// Description.
    pub description: Option<String>,
    /// Balanced lines.
    pub lines: Vec<DocumentLineDto>,
}

/// Invoice creation request DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateInvoiceRequest {
    /// Client-assigned UUIDv7 document ID (supports offline creation).
    pub id: DocumentId,
    /// Fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Currency ID.
    pub currency_id: CurrencyId,
    /// Optional exchange rate (must be 1 when `MC = OFF`).
    pub exchange_rate: ExchangeRate,
    /// Counterparty person ID.
    pub person_id: Option<PersonId>,
    /// Invoice kind.
    pub kind: InvoiceKind,
    /// Document date.
    pub document_date: NaiveDate,
    /// Optional provisional offline code.
    pub provisional_code: Option<String>,
    /// Optional warehouse for automatic stock issue/receipt.
    pub warehouse_id: Option<WarehouseId>,
    /// Invoice lines.
    pub lines: Vec<CreateInvoiceLineDto>,
    /// Description.
    pub description: Option<String>,
}

/// Invoice line DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateInvoiceLineDto {
    /// Product/service ID.
    pub product_id: ProductId,
    /// Quantity.
    pub quantity: Quantity,
    /// Unit price.
    pub unit_price: Money,
    /// Discount.
    pub discount: Money,
    /// Tax.
    pub tax: Money,
    /// Description.
    pub description: Option<String>,
}

/// Check DTO (Iranian Sayad support).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CheckDto {
    /// Check UUIDv7.
    pub id: CheckId,
    /// Direction (`receivable` / `payable`).
    pub direction: CheckDirection,
    /// Unique check number within business.
    pub check_number: String,
    /// Optional unique 16-digit Sayad ID.
    pub sayad_code: Option<String>,
    /// Optional person ID.
    pub person_id: Option<PersonId>,
    /// Optional bank account ID.
    pub bank_account_id: Option<BankAccountId>,
    /// Issue date.
    pub issue_date: NaiveDate,
    /// Due date.
    pub due_date: NaiveDate,
    /// Amount.
    pub amount: Money,
    /// Status.
    pub status: CheckStatus,
}

/// Trial balance row DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TrialBalanceRowDto {
    /// Account UUIDv7.
    pub account_id: AccountId,
    /// Account code.
    pub account_code: String,
    /// Account name.
    pub account_name: String,
    /// Total posted debit in base currency.
    pub total_debit_base: BaseMoney,
    /// Total posted credit in base currency.
    pub total_credit_base: BaseMoney,
    /// Net balance (`debit - credit`).
    pub net_balance_base: BaseMoney,
}

/// Dashboard KPI summary DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DashboardSummaryDto {
    /// Posted document count.
    pub posted_documents: i64,
    /// Total sales revenue in base currency.
    pub total_sales_base: BaseMoney,
    /// Total cash & bank balance in base currency.
    pub cash_and_bank_base: BaseMoney,
    /// Active person count.
    pub person_count: i64,
    /// Active product count.
    pub product_count: i64,
    /// Unresolved sync conflict count.
    pub pending_conflicts: i64,
}

/// Summary row for listing journal documents and invoices.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DocumentSummaryDto {
    /// Document UUIDv7.
    pub id: DocumentId,
    /// Fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Currency ID.
    pub currency_id: CurrencyId,
    /// Canonical sequential server code.
    pub code: Option<String>,
    /// Immutable provisional offline code (`OFF-...`).
    pub provisional_code: Option<String>,
    /// Document date.
    pub document_date: NaiveDate,
    /// Document type discriminator.
    pub document_type: DocumentType,
    /// Document status.
    pub status: DocumentStatus,
    /// Optional description.
    pub description: Option<String>,
    /// Total posted debit in base currency.
    pub total_debit_base: BaseMoney,
}

/// Chronological account ledger row with exact running balance.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AccountLedgerRowDto {
    /// Document UUIDv7.
    pub document_id: DocumentId,
    /// Canonical document code.
    pub document_code: Option<String>,
    /// Document date.
    pub document_date: NaiveDate,
    /// Line or document description.
    pub description: Option<String>,
    /// Line debit in base currency.
    pub debit_base: BaseMoney,
    /// Line credit in base currency.
    pub credit_base: BaseMoney,
    /// Cumulative running balance (`debit - credit`) in base currency.
    pub running_balance_base: BaseMoney,
}

/// Request to compute and post a balanced double-entry invoice via `/api/v2/invoices`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PostInvoiceRequest {
    /// Optional client-assigned UUIDv7 document ID (generated server-side if omitted).
    pub document_id: Option<DocumentId>,
    /// Fiscal year UUIDv7.
    pub fiscal_year_id: FiscalYearId,
    /// Invoice currency ID.
    pub currency_id: CurrencyId,
    /// Multi-currency toggle (`false` enforces exchange rate `1`).
    pub is_multi_currency: Option<bool>,
    /// Exchange rate (ignored and forced to `1` when `is_multi_currency` is false).
    pub exchange_rate: Option<ExchangeRate>,
    /// Counterparty person ID.
    pub person_id: Option<PersonId>,
    /// Optional salesperson ID.
    pub salesperson_id: Option<PersonId>,
    /// Optional project ID.
    pub project_id: Option<ProjectId>,
    /// Commercial invoice kind.
    pub kind: InvoiceKind,
    /// Accounting date.
    pub document_date: NaiveDate,
    /// Optional provisional offline code (`OFF-...`).
    pub provisional_code: Option<String>,
    /// Account mapping used to emit balanced journal lines.
    pub accounts: InvoiceAccountMap,
    /// Invoice line items.
    pub lines: Vec<InvoiceLineInput>,
    /// Optional installment interest.
    pub installment_interest: Option<Money>,
    /// Optional salesperson commission amount.
    pub commission_amount: Option<Money>,
    /// Optional header description.
    pub description: Option<String>,
}

/// Response returned after posting a balanced invoice.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PostInvoiceResponse {
    /// Posted document UUIDv7.
    pub document_id: DocumentId,
    /// Assigned canonical sequential code.
    pub code: String,
    /// Assigned monotonic sync changelog sequence.
    pub server_seq: i64,
    /// Calculated commercial totals.
    pub totals: InvoiceTotals,
}

/// Product/service category DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CategoryDto {
    /// Category UUIDv7.
    pub id: CategoryId,
    /// Optional parent category UUIDv7.
    pub parent_id: Option<CategoryId>,
    /// Display name.
    pub name: String,
}

/// Person group DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PersonGroupDto {
    /// Person group UUIDv7.
    pub id: PersonGroupId,
    /// Display name.
    pub name: String,
}

/// Bank account DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BankAccountDto {
    /// Bank account UUIDv7.
    pub id: BankAccountId,
    /// Currency UUIDv7.
    pub currency_id: CurrencyId,
    /// Unique code within business.
    pub code: String,
    /// Account display name.
    pub name: String,
    /// Optional account number.
    pub account_number: Option<String>,
    /// Optional Sheba IBAN (`IR...`).
    pub sheba_number: Option<String>,
    /// Optional card number.
    pub card_number: Option<String>,
    /// Active toggle.
    pub is_active: bool,
}

/// Cash register DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CashRegisterDto {
    /// Cash register UUIDv7.
    pub id: CashRegisterId,
    /// Currency UUIDv7.
    pub currency_id: CurrencyId,
    /// Unique code within business.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Active toggle.
    pub is_active: bool,
}

/// Petty cash fund DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PettyCashDto {
    /// Petty cash UUIDv7.
    pub id: PettyCashId,
    /// Currency UUIDv7.
    pub currency_id: CurrencyId,
    /// Unique code within business.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Active toggle.
    pub is_active: bool,
}

/// Request to transition a Sayad check lifecycle status.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateCheckStatusRequest {
    /// New check status (`in_hand`, `deposited`, `cleared`, `bounced`, `endorsed`, `cancelled`).
    pub status: CheckStatus,
}

/// Profit & Loss summary report DTO computed strictly with exact `Decimal`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PnlReportDto {
    /// Total posted revenue in base currency.
    pub revenue_base: BaseMoney,
    /// Total posted expenses in base currency.
    pub expenses_base: BaseMoney,
    /// Net profit (`revenue - expenses`) in base currency.
    pub net_profit_base: BaseMoney,
}

/// Balance Sheet summary report DTO computed strictly with exact `Decimal`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BalanceSheetReportDto {
    /// Total posted assets in base currency.
    pub assets_base: BaseMoney,
    /// Total posted liabilities in base currency.
    pub liabilities_base: BaseMoney,
    /// Total equity including current-period net profit in base currency.
    pub equity_base: BaseMoney,
}
