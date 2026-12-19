//! Wave 3 DTOs: Tax/Moadian, Multi-Currency FX & Revaluation, BOM/Production, Barcodes & Jobs.

use chrono::{DateTime, NaiveDate, Utc};
use hesabix_core::ids::{AccountId, CurrencyId, DocumentId, FiscalYearId, ProductId, WarehouseId};
use hesabix_core::money::{Money, Quantity};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

/// Iranian Tax unit code definition.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TaxUnitDto {
    /// Unit ID.
    pub id: Uuid,
    /// Unit code (e.g., `164`).
    pub code: String,
    /// Title (e.g., `عدد`).
    pub title: String,
}

/// Request to create a tax unit or tax type entry.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CodeTitleRequest {
    /// Code string.
    pub code: String,
    /// Title string.
    pub title: String,
}

/// Iranian Tax product/service classification code (`SSTID`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TaxProductCodeDto {
    /// Row ID.
    pub id: Uuid,
    /// Optional linked product ID.
    pub product_id: Option<ProductId>,
    /// 13-digit SSTID.
    pub sstid: String,
    /// Description.
    pub description: String,
    /// VAT percent.
    pub vat_rate_percent: Money,
    /// Taxable flag.
    pub is_taxable: bool,
}

/// Request to create a tax product code.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateTaxProductCodeRequest {
    /// Optional linked product.
    pub product_id: Option<ProductId>,
    /// 13-digit SSTID.
    pub sstid: String,
    /// Description.
    pub description: String,
    /// VAT percent (`0..=100`).
    pub vat_rate_percent: Money,
    /// Taxable flag.
    pub is_taxable: bool,
}

/// Masked Moadian e-invoicing configuration (private key NEVER returned in GET responses).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MoadianSettingsDto {
    /// 6-char fiscal memory ID.
    pub fiscal_memory_id: String,
    /// Seller economic / national ID.
    pub seller_tin: String,
    /// Whether a PEM private key is stored.
    pub has_private_key: bool,
    /// Sandbox toggle (`sandboxrc.tax.gov.ir`).
    pub is_sandbox: bool,
    /// Enabled toggle.
    pub is_enabled: bool,
    /// Updated timestamp.
    pub updated_at: DateTime<Utc>,
}

/// Request to configure Moadian e-invoicing settings.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpdateMoadianSettingsRequest {
    /// 6-character fiscal memory ID.
    pub fiscal_memory_id: String,
    /// Seller TIN / economic code.
    pub seller_tin: String,
    /// Optional RSA/EC private key PEM (write-only; never echoed back).
    pub private_key_pem: Option<String>,
    /// Sandbox toggle.
    pub is_sandbox: bool,
    /// Enabled toggle.
    pub is_enabled: bool,
}

/// Stored Moadian electronic invoice submission record.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MoadianInvoiceDto {
    /// Submission ID.
    pub id: Uuid,
    /// Optional linked accounting document.
    pub document_id: Option<DocumentId>,
    /// 22-char Moadian TaxID with Verhoeff check digit.
    pub tax_id: String,
    /// Internal sequential serial.
    pub internal_serial: i64,
    /// Status (`draft`, `pending`, `accepted`, `rejected`).
    pub status: String,
    /// Tax Affairs reference ID once submitted.
    pub reference_id: Option<String>,
    /// Canonical JSON payload.
    pub payload_json: Value,
    /// Submission timestamp.
    pub submitted_at: Option<DateTime<Utc>>,
}

/// Request to draft/generate a Moadian e-invoice.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateMoadianInvoiceRequest {
    /// Optional linked journal document.
    pub document_id: Option<DocumentId>,
    /// Buyer TIN (optional for B2C Type 2 invoices).
    pub buyer_tin: Option<String>,
    /// Invoice type (`1` = B2B, `2` = B2C).
    pub invoice_type: Option<u8>,
    /// Issue date.
    pub issue_date: NaiveDate,
    /// Invoice line items.
    pub lines: Vec<hesabix_core::moadian::MoadianLineItem>,
}

/// Business currency exchange rate entry.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CurrencyRateDto {
    /// Row ID.
    pub id: Uuid,
    /// Currency ID.
    pub currency_id: CurrencyId,
    /// Rate to base currency.
    #[schema(value_type = String)]
    pub rate: Decimal,
    /// Effective date.
    pub effective_date: NaiveDate,
    /// Source (`manual` / `auto`).
    pub source: String,
}

/// Request to upsert a currency exchange rate.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertCurrencyRateRequest {
    /// Currency ID.
    pub currency_id: CurrencyId,
    /// Exact rate (`> 0`).
    #[schema(value_type = String)]
    pub rate: Decimal,
    /// Effective date.
    pub effective_date: NaiveDate,
    /// Source string.
    pub source: Option<String>,
}

/// FX revaluation request optionally posting a balanced unrealized gain/loss voucher.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct FxRevaluationRequest {
    /// Fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Base currency ID.
    pub base_currency_id: CurrencyId,
    /// Revaluation date.
    pub as_of_date: NaiveDate,
    /// Unrealized FX gain/loss GL account ID.
    pub fx_gain_loss_account_id: AccountId,
    /// Open foreign-currency balances to revalue.
    pub balances: Vec<hesabix_core::fx::FxOpenBalance>,
    /// When `true`, posts a balanced journal voucher atomically.
    pub post_voucher: bool,
}

/// FX revaluation response.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FxRevaluationResponse {
    /// Per-account computed lines.
    pub lines: Vec<hesabix_core::fx::FxRevaluationLine>,
    /// Net unrealized gain/loss.
    #[schema(value_type = String)]
    pub net_gain_loss_base: Decimal,
    /// Posted voucher ID when `post_voucher = true` and net adjustment != 0.
    pub voucher_document_id: Option<DocumentId>,
}

/// Bill of Materials component row.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BomComponentDto {
    /// Row ID.
    pub id: Uuid,
    /// Component product ID.
    pub component_product_id: ProductId,
    /// Qty per finished unit.
    pub qty_per_unit: Quantity,
    /// Waste percent.
    pub waste_percent: Money,
}

/// Bill of Materials header + components.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BomDto {
    /// BOM ID.
    pub id: Uuid,
    /// BOM code.
    pub code: String,
    /// BOM name.
    pub name: String,
    /// Finished product ID.
    pub finished_product_id: ProductId,
    /// Overhead cost per batch.
    pub overhead_cost: Money,
    /// Active flag.
    pub is_active: bool,
    /// Components.
    pub components: Vec<BomComponentDto>,
}

/// Request to create a BOM with its component lines.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateBomRequest {
    /// Code.
    pub code: String,
    /// Name.
    pub name: String,
    /// Finished product ID.
    pub finished_product_id: ProductId,
    /// Overhead cost.
    pub overhead_cost: Money,
    /// Component items.
    pub components: Vec<CreateBomComponentInput>,
}

/// Single component line in `CreateBomRequest`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateBomComponentInput {
    /// Component product ID.
    pub component_product_id: ProductId,
    /// Qty per unit.
    pub qty_per_unit: Quantity,
    /// Waste percent (`0..=100`).
    pub waste_percent: Money,
}

/// Manufacturing production order DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProductionOrderDto {
    /// Order ID.
    pub id: Uuid,
    /// BOM ID.
    pub bom_id: Uuid,
    /// Warehouse ID.
    pub warehouse_id: WarehouseId,
    /// Order code.
    pub order_code: String,
    /// Output quantity.
    pub output_qty: Quantity,
    /// Status (`planned`, `in_progress`, `completed`, `cancelled`).
    pub status: String,
    /// Total cost.
    pub total_cost: Money,
    /// Unit cost.
    #[schema(value_type = String)]
    pub unit_cost: Decimal,
    /// Completion timestamp.
    pub completed_at: Option<DateTime<Utc>>,
}

/// Request to create a manufacturing production order.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateProductionOrderRequest {
    /// BOM ID.
    pub bom_id: Uuid,
    /// Target warehouse ID.
    pub warehouse_id: WarehouseId,
    /// Order code.
    pub order_code: String,
    /// Output quantity (`> 0`).
    pub output_qty: Quantity,
}

/// Background job status record.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BackgroundJobDto {
    /// Job ID.
    pub id: Uuid,
    /// Job type.
    pub job_type: String,
    /// Status (`queued`, `running`, `completed`, `failed`).
    pub status: String,
    /// Input payload.
    pub payload_json: Value,
    /// Result JSON.
    pub result_json: Option<Value>,
    /// Created timestamp.
    pub created_at: DateTime<Utc>,
    /// Finished timestamp.
    pub finished_at: Option<DateTime<Utc>>,
}
