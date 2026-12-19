//! Wave 1 completion DTOs covering all 18 previously `PARTIAL` upstream routers.

use chrono::{DateTime, NaiveDate, Utc};
use hesabix_core::ids::{
    AccountId, BankAccountId, BusinessId, CashRegisterId, CategoryId, DocumentId, FiscalYearId,
    PersonGroupId, PersonId, PettyCashId, ProductId, ProjectId, UserId, WarehouseId,
};
use hesabix_core::money::{Money, Quantity};
use hesabix_core::rbac::PermissionFlag;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// 1. Business Data Table Settings (`business_data_table_settings_router`)
// ---------------------------------------------------------------------------

/// Saved per-user column visibility, sort, filter, and page-size preset for a business table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TablePresetDto {
    /// Table key (e.g., `invoices`, `persons`, `products`).
    pub table_key: String,
    /// Ordered visible columns and UI preferences.
    pub settings_json: Value,
    /// Last updated timestamp.
    pub updated_at: DateTime<Utc>,
}

/// Request payload to save/overwrite a table preset.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertTablePresetRequest {
    /// Table preset JSON object.
    pub settings_json: Value,
}

// ---------------------------------------------------------------------------
// 2. Profile Dashboard (`profile_dashboard_router`)
// ---------------------------------------------------------------------------

/// Per-business aggregate shown on the user's global profile hub.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProfileBusinessSummaryDto {
    /// Business identifier.
    pub business_id: BusinessId,
    /// Business display name.
    pub name: String,
    /// Active membership permission count.
    pub permission_count: usize,
    /// Total posted documents in this business.
    pub document_count: i64,
    /// Unresolved sync conflict count.
    pub open_conflicts: i64,
    /// Last sync timestamp across devices for this user/business.
    pub last_sync_at: Option<DateTime<Utc>>,
}

/// Aggregated cross-business dashboard for the authenticated user profile hub.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProfileDashboardDto {
    /// Authenticated user ID.
    pub user_id: UserId,
    /// Total accessible businesses.
    pub business_count: usize,
    /// Total open sync conflicts across businesses.
    pub total_open_conflicts: i64,
    /// Total active API keys belonging to the user.
    pub active_api_keys: i64,
    /// Total pending invitations sent to the user's email/mobile.
    pub pending_invites: i64,
    /// Per-business aggregate cards.
    pub businesses: Vec<ProfileBusinessSummaryDto>,
}

// ---------------------------------------------------------------------------
// 3. Business Users & Invites (`business_users_router`)
// ---------------------------------------------------------------------------

/// Active member entry inside a business tenant.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BusinessMemberDto {
    /// Member user ID.
    pub user_id: UserId,
    /// Member email (if set).
    pub email: Option<String>,
    /// Member mobile (if set).
    pub mobile: Option<String>,
    /// First name.
    pub first_name: Option<String>,
    /// Last name.
    pub last_name: Option<String>,
    /// True if this user is the business owner.
    pub is_owner: bool,
    /// Granted typed RBAC flags.
    #[schema(value_type = Vec<String>)]
    pub permissions: Vec<PermissionFlag>,
    /// Optional membership expiry timestamp.
    pub membership_expires_at: Option<DateTime<Utc>>,
}

/// Request to attach an existing user to the active business with RBAC flags.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct AddMemberRequest {
    /// Existing user identifier (`email` or `mobile`).
    pub identifier: String,
    /// Granted RBAC permission flags.
    #[schema(value_type = Vec<String>)]
    pub permissions: Vec<PermissionFlag>,
    /// Optional temporal expiry timestamp.
    pub membership_expires_at: Option<DateTime<Utc>>,
}

/// Request to replace a member's RBAC flags.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpdateMemberPermissionsRequest {
    /// Replacement RBAC permission flags.
    #[schema(value_type = Vec<String>)]
    pub permissions: Vec<PermissionFlag>,
    /// Optional temporal expiry timestamp.
    pub membership_expires_at: Option<DateTime<Utc>>,
}

/// Stored business invitation (token hash never exposed).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BusinessInviteDto {
    /// Invitation UUID.
    pub id: Uuid,
    /// Invited email or mobile.
    pub invitee_identifier: String,
    /// Assigned permission flags upon acceptance.
    #[schema(value_type = Vec<String>)]
    pub permissions: Vec<PermissionFlag>,
    /// Expiry timestamp.
    pub expires_at: DateTime<Utc>,
    /// Acceptance timestamp (`None` while pending).
    pub accepted_at: Option<DateTime<Utc>>,
    /// Creation timestamp.
    pub created_at: DateTime<Utc>,
}

/// Request to create a SHA-256-hashed business invitation token.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateInviteRequest {
    /// Invitee email or mobile number.
    pub invitee_identifier: String,
    /// Granted permissions once accepted.
    #[schema(value_type = Vec<String>)]
    pub permissions: Vec<PermissionFlag>,
    /// Optional TTL in hours (default 168 / 7 days, clamped 1..=720).
    pub expires_in_hours: Option<i64>,
}

/// Response returned once when creating an invitation, including the one-time raw token.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateInviteResponse {
    /// Persisted invitation metadata.
    pub invite: BusinessInviteDto,
    /// One-time raw token to deliver out-of-band (never stored in plaintext).
    pub invite_token: String,
}

// ---------------------------------------------------------------------------
// 4. Projects (`projects_router`)
// ---------------------------------------------------------------------------

/// Project / cost-center DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProjectDto {
    /// Project ID.
    pub id: ProjectId,
    /// Unique project code inside business.
    pub code: String,
    /// Project name.
    pub name: String,
    /// Active toggle.
    pub is_active: bool,
    /// Created UTC timestamp.
    pub created_at: DateTime<Utc>,
}

/// Create project request.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateProjectRequest {
    /// Project code.
    pub code: String,
    /// Project display name.
    pub name: String,
}

/// Update project request.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpdateProjectRequest {
    /// Updated code.
    pub code: Option<String>,
    /// Updated name.
    pub name: Option<String>,
    /// Active toggle.
    pub is_active: Option<bool>,
}

/// Exact financial summary across posted journal documents tagged with a project.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProjectSummaryDto {
    /// Project metadata.
    pub project: ProjectDto,
    /// Posted document count linked to the project.
    pub document_count: i64,
    /// Total debit in base currency.
    pub total_debit_base: Money,
    /// Total credit in base currency.
    pub total_credit_base: Money,
    /// Net balance (`debit - credit`) in base currency.
    pub net_balance_base: Money,
}

// ---------------------------------------------------------------------------
// 5. Activity Logs (`activity_logs_router`)
// ---------------------------------------------------------------------------

/// Tenant activity/audit timeline entry.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ActivityLogDto {
    /// Entry ID.
    pub id: Uuid,
    /// Acting user ID (if known).
    pub user_id: Option<UserId>,
    /// Event identifier (e.g., `document.posted`, `member.invited`).
    pub event_type: String,
    /// Affected entity type.
    pub entity_type: Option<String>,
    /// Affected entity ID.
    pub entity_id: Option<Uuid>,
    /// Structured event details.
    pub details: Value,
    /// Created UTC timestamp.
    pub created_at: DateTime<Utc>,
}

// ---------------------------------------------------------------------------
// 6. Opening Balances (`opening_balance_router`)
// ---------------------------------------------------------------------------

/// Single opening-balance line referencing a GL account and optional sub-ledger target.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct OpeningBalanceLineRequest {
    /// General-ledger account ID.
    pub account_id: AccountId,
    /// Optional counterparty person ID.
    pub person_id: Option<PersonId>,
    /// Optional bank account ID.
    pub bank_account_id: Option<BankAccountId>,
    /// Optional cash register ID.
    pub cash_register_id: Option<CashRegisterId>,
    /// Optional petty cash ID.
    pub petty_cash_id: Option<PettyCashId>,
    /// Optional product ID.
    pub product_id: Option<ProductId>,
    /// Optional opening quantity (for inventory lines).
    pub quantity: Option<Quantity>,
    /// Opening debit amount (`>= 0`).
    pub debit: Money,
    /// Opening credit amount (`>= 0`).
    pub credit: Money,
    /// Optional line description.
    pub description: Option<String>,
}

/// Request to post a balanced opening-balance journal voucher.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PostOpeningBalanceRequest {
    /// Target fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Document currency ID.
    pub currency_id: hesabix_core::ids::CurrencyId,
    /// Opening entry date.
    pub document_date: NaiveDate,
    /// Optional balancing equity account (`opening_equity`) when lines do not self-balance.
    pub balancing_account_id: Option<AccountId>,
    /// Optional header description.
    pub description: Option<String>,
    /// Opening-balance lines.
    pub lines: Vec<OpeningBalanceLineRequest>,
}

/// Result of posting an opening-balance voucher.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OpeningBalanceResultDto {
    /// Created document ID.
    pub document_id: DocumentId,
    /// Allocated canonical document code.
    pub code: String,
    /// Total debit amount.
    pub total_debit: Money,
    /// Total credit amount.
    pub total_credit: Money,
}

// ---------------------------------------------------------------------------
// 7. Report Templates (`report_templates_router`)
// ---------------------------------------------------------------------------

/// Custom HTML/CSS print template for invoices and financial reports.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReportTemplateDto {
    /// Template ID.
    pub id: Uuid,
    /// Template slug/key (unique per business).
    pub slug: String,
    /// Human-readable name.
    pub name: String,
    /// Target document/report category (`invoice`, `trial_balance`, `receipt`, etc.).
    pub template_kind: String,
    /// Raw HTML template body with `{{brand}}`, `{{title}}`, `{{subtitle}}`, `{{date}}` placeholders.
    pub html_body: String,
    /// True if default for this `template_kind`.
    pub is_default: bool,
    /// Last updated timestamp.
    pub updated_at: DateTime<Utc>,
}

/// Create/update request for a report template.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertReportTemplateRequest {
    /// Slug unique inside tenant.
    pub slug: String,
    /// Display name.
    pub name: String,
    /// Kind (`invoice`, `trial_balance`, `pnl`, `balance_sheet`, `receipt`).
    pub template_kind: String,
    /// HTML template body (placeholders are strictly HTML-escaped on preview).
    pub html_body: String,
    /// Whether this template is the default for its kind.
    pub is_default: bool,
}

/// Sample values injected (with strict HTML escaping) when previewing a template.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct RenderTemplatePreviewRequest {
    /// Report title sample.
    pub title: Option<String>,
    /// Subtitle sample.
    pub subtitle: Option<String>,
    /// Display date sample.
    pub date: Option<String>,
}

/// Escaped preview output for a report template studio.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RenderTemplatePreviewResponse {
    /// Rendered safe HTML snippet.
    pub rendered_html: String,
}

// ---------------------------------------------------------------------------
// 8. Frequent Descriptions (`business_frequent_descriptions_router`)
// ---------------------------------------------------------------------------

/// Quick description preset shared across POS, Treasury, and Journal forms.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FrequentDescriptionDto {
    /// Preset ID.
    pub id: Uuid,
    /// Module scope (`invoice`, `treasury`, `journal`, `warehouse`, `all`).
    pub scope: String,
    /// Short title or tag.
    pub label: String,
    /// Preset body text.
    pub text: String,
    /// Usage counter for sorting.
    pub usage_count: i64,
    /// Created timestamp.
    pub created_at: DateTime<Utc>,
}

/// Create/update request for a frequent description preset.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertFrequentDescriptionRequest {
    /// Module scope.
    pub scope: String,
    /// Short label.
    pub label: String,
    /// Full description text.
    pub text: String,
}

// ---------------------------------------------------------------------------
// 9. Document Code Reservations (`document_code_reservations_router`)
// ---------------------------------------------------------------------------

/// Batch of sequential document numbers reserved exclusively for an offline device.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CodeReservationDto {
    /// Reservation UUID.
    pub id: Uuid,
    /// Document type (e.g., `invoice_sales`).
    pub document_type: String,
    /// Bucket key (e.g., Jalali year `1405`).
    pub bucket_key: String,
    /// Reserving device ID.
    pub device_id: hesabix_core::ids::DeviceId,
    /// Inclusive starting sequence number.
    pub start_seq: i64,
    /// Inclusive ending sequence number.
    pub end_seq: i64,
    /// Number of codes already consumed.
    pub used_count: i64,
    /// Expiry timestamp.
    pub expires_at: DateTime<Utc>,
    /// Created timestamp.
    pub created_at: DateTime<Utc>,
}

/// Request to atomically reserve a contiguous sequence range for offline issuance.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateCodeReservationRequest {
    /// Document type.
    pub document_type: String,
    /// Reference date determining numbering bucket.
    pub reference_date: NaiveDate,
    /// Number of codes to reserve (clamped `1..=500`).
    pub count: i64,
    /// Optional expiry hours (default 720 / 30 days).
    pub expires_in_hours: Option<i64>,
}

// ---------------------------------------------------------------------------
// 10. Catalog Specs, Attributes, Variants, Bundles & Serials
// ---------------------------------------------------------------------------

/// Reusable product attribute definition (e.g., Color, Size).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProductAttributeDto {
    /// Attribute ID.
    pub id: Uuid,
    /// Unique code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Allowed preset values.
    pub allowed_values: Vec<String>,
    /// Created timestamp.
    pub created_at: DateTime<Utc>,
}

/// Request to create a product attribute.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateProductAttributeRequest {
    /// Attribute code.
    pub code: String,
    /// Attribute name.
    pub name: String,
    /// Allowed values.
    pub allowed_values: Vec<String>,
}

/// Category-scoped catalog specification field definition.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CatalogSpecFieldDto {
    /// Spec field ID.
    pub id: Uuid,
    /// Optional category scope.
    pub category_id: Option<CategoryId>,
    /// Field code.
    pub field_code: String,
    /// Display label.
    pub label: String,
    /// Input type (`text`, `number`, `select`, `bool`).
    pub data_type: String,
    /// Required flag.
    pub is_required: bool,
    /// Select options when `data_type == "select"`.
    pub options: Vec<String>,
}

/// Request to create a catalog spec field.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateCatalogSpecFieldRequest {
    /// Optional category ID.
    pub category_id: Option<CategoryId>,
    /// Unique field code.
    pub field_code: String,
    /// Display label.
    pub label: String,
    /// Input data type.
    pub data_type: String,
    /// Whether required on products.
    pub is_required: bool,
    /// Options list.
    pub options: Vec<String>,
}

/// Product variant (SKU/barcode/price override + attribute values).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProductVariantDto {
    /// Variant ID.
    pub id: Uuid,
    /// Parent product ID.
    pub product_id: ProductId,
    /// Variant SKU.
    pub sku: String,
    /// Variant barcode.
    pub barcode: Option<String>,
    /// Attribute map (e.g., `{"color":"red","size":"L"}`).
    pub attributes_json: Value,
    /// Exact override sale price (optional).
    pub price_override: Option<Money>,
    /// Active toggle.
    pub is_active: bool,
}

/// Request to create/update a product variant.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertProductVariantRequest {
    /// Variant SKU.
    pub sku: String,
    /// Optional barcode.
    pub barcode: Option<String>,
    /// Attribute map.
    pub attributes_json: Value,
    /// Optional exact sale price override.
    pub price_override: Option<Money>,
    /// Active flag.
    pub is_active: Option<bool>,
}

/// Component item inside a product bundle / kit.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProductBundleItemDto {
    /// Bundle row ID.
    pub id: Uuid,
    /// Parent bundle product ID.
    pub bundle_product_id: ProductId,
    /// Child component product ID.
    pub component_product_id: ProductId,
    /// Exact quantity of component per 1 bundle.
    pub quantity: Quantity,
}

/// Request to attach a component to a product bundle.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct AddProductBundleItemRequest {
    /// Component product ID.
    pub component_product_id: ProductId,
    /// Exact quantity required per bundle unit.
    pub quantity: Quantity,
}

/// Tracked serial/IMEI/lot instance of a product.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProductInstanceDto {
    /// Instance ID.
    pub id: Uuid,
    /// Parent product ID.
    pub product_id: ProductId,
    /// Optional warehouse location.
    pub warehouse_id: Option<WarehouseId>,
    /// Unique serial / IMEI / asset tag.
    pub serial_number: String,
    /// Lifecycle status (`in_stock`, `reserved`, `sold`, `returned`, `defective`).
    pub status: String,
    /// Optional warranty expiry date.
    pub warranty_until: Option<NaiveDate>,
    /// Optional notes.
    pub notes: Option<String>,
}

/// Request to register or update a serial-tracked product instance.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertProductInstanceRequest {
    /// Optional warehouse ID.
    pub warehouse_id: Option<WarehouseId>,
    /// Serial / IMEI number.
    pub serial_number: String,
    /// Status string.
    pub status: Option<String>,
    /// Optional warranty expiry.
    pub warranty_until: Option<NaiveDate>,
    /// Optional notes.
    pub notes: Option<String>,
}

// ---------------------------------------------------------------------------
// 11. Warehouse Locations (`warehouse_locations_router`)
// ---------------------------------------------------------------------------

/// Warehouse bin / aisle / rack location.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WarehouseLocationDto {
    /// Location ID.
    pub id: Uuid,
    /// Owning warehouse ID.
    pub warehouse_id: WarehouseId,
    /// Location code (e.g., `A-01-03`).
    pub code: String,
    /// Display name.
    pub name: String,
    /// Active flag.
    pub is_active: bool,
}

/// Request to create/update a warehouse bin/location.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertWarehouseLocationRequest {
    /// Bin/location code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Active toggle.
    pub is_active: Option<bool>,
}

// ---------------------------------------------------------------------------
// 12. Price Lists (`price_lists_router`)
// ---------------------------------------------------------------------------

/// Named price list with optional date window and person-group targeting.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PriceListDto {
    /// Price list ID.
    pub id: Uuid,
    /// Unique code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Optional target customer group.
    pub person_group_id: Option<PersonGroupId>,
    /// Optional start validity date.
    pub valid_from: Option<NaiveDate>,
    /// Optional end validity date.
    pub valid_until: Option<NaiveDate>,
    /// Active toggle.
    pub is_active: bool,
}

/// Request to create/update a price list.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct UpsertPriceListRequest {
    /// Code.
    pub code: String,
    /// Name.
    pub name: String,
    /// Optional target person group.
    pub person_group_id: Option<PersonGroupId>,
    /// Optional validity start.
    pub valid_from: Option<NaiveDate>,
    /// Optional validity end.
    pub valid_until: Option<NaiveDate>,
    /// Active toggle.
    pub is_active: Option<bool>,
}

/// Tiered unit price row inside a price list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PriceListItemDto {
    /// Product ID.
    pub product_id: ProductId,
    /// Minimum quantity threshold for this tier.
    pub min_qty: Quantity,
    /// Exact unit price.
    pub unit_price: Money,
}

/// Request to replace items inside a price list.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct SetPriceListItemsRequest {
    /// Tiered product price items.
    pub items: Vec<PriceListItemDto>,
}

/// Resolved effective unit price for a product/customer/quantity/date lookup.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ResolvedPriceDto {
    /// Product ID.
    pub product_id: ProductId,
    /// Matching price list ID (`None` when falling back to base sale price).
    pub price_list_id: Option<Uuid>,
    /// Exact resolved unit price.
    pub unit_price: Money,
    /// Source label (`price_list` or `product_default`).
    pub source: String,
}

// ---------------------------------------------------------------------------
// 13. Received Loan Facilities (`received_loan_facilities_router`)
// ---------------------------------------------------------------------------

/// Received bank loan / credit facility record.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LoanFacilityDto {
    /// Loan ID.
    pub id: Uuid,
    /// Lender bank account ID (optional).
    pub bank_account_id: Option<BankAccountId>,
    /// Liability GL account ID.
    pub liability_account_id: AccountId,
    /// Interest expense GL account ID.
    pub interest_account_id: Option<AccountId>,
    /// Loan title.
    pub title: String,
    /// Exact principal amount.
    pub principal_amount: Money,
    /// Annual interest rate percent (e.g., `18.00`).
    pub annual_interest_percent: Money,
    /// Number of monthly installments.
    pub installment_count: i32,
    /// First due date.
    pub first_due_date: NaiveDate,
    /// Status (`active`, `settled`).
    pub status: String,
    /// Created UTC timestamp.
    pub created_at: DateTime<Utc>,
}

/// Single installment schedule entry for a received loan.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LoanInstallmentDto {
    /// Installment ID.
    pub id: Uuid,
    /// 1-based installment number.
    pub installment_no: i32,
    /// Scheduled due date.
    pub due_date: NaiveDate,
    /// Principal portion.
    pub principal_due: Money,
    /// Interest portion.
    pub interest_due: Money,
    /// Total installment due.
    pub total_due: Money,
    /// Paid UTC timestamp (`None` if unpaid).
    pub paid_at: Option<DateTime<Utc>>,
    /// Linked accounting payment voucher ID once paid.
    pub payment_document_id: Option<DocumentId>,
}

/// Loan header joined with its exact installment schedule.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LoanDetailDto {
    /// Loan metadata.
    pub loan: LoanFacilityDto,
    /// Ordered installment schedule.
    pub installments: Vec<LoanInstallmentDto>,
}

/// Request to create a received loan facility and generate its exact schedule.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateLoanFacilityRequest {
    /// Optional bank account receiving the proceeds.
    pub bank_account_id: Option<BankAccountId>,
    /// Liability GL account ID.
    pub liability_account_id: AccountId,
    /// Optional interest expense GL account ID.
    pub interest_account_id: Option<AccountId>,
    /// Display title.
    pub title: String,
    /// Exact principal amount (`> 0`).
    pub principal_amount: Money,
    /// Annual interest percent (`>= 0`).
    pub annual_interest_percent: Money,
    /// Installment count (`1..=240`).
    pub installment_count: i32,
    /// First installment due date.
    pub first_due_date: NaiveDate,
}

/// Request to pay a loan installment and post a balanced double-entry voucher.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PayLoanInstallmentRequest {
    /// Fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Document currency ID.
    pub currency_id: hesabix_core::ids::CurrencyId,
    /// Source cash/bank GL account ID.
    pub payment_account_id: AccountId,
    /// Payment date.
    pub payment_date: NaiveDate,
    /// Optional bank account tag.
    pub bank_account_id: Option<BankAccountId>,
    /// Optional description.
    pub description: Option<String>,
}

// ---------------------------------------------------------------------------
// 14. Goods Expense / Income (`goods_expense_income_router`)
// ---------------------------------------------------------------------------

/// Direct goods-related expense or income adjustment record.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GoodsAdjustmentDto {
    /// Adjustment ID.
    pub id: Uuid,
    /// `expense` or `income`.
    pub kind: String,
    /// Linked product ID.
    pub product_id: ProductId,
    /// Quantity affected.
    pub quantity: Quantity,
    /// Exact amount.
    pub amount: Money,
    /// Linked accounting document ID.
    pub document_id: Option<DocumentId>,
    /// Description.
    pub description: Option<String>,
    /// Effective date.
    pub entry_date: NaiveDate,
}

/// Request to record a goods expense/income entry with balanced GL posting.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateGoodsAdjustmentRequest {
    /// `expense` or `income`.
    pub kind: String,
    /// Fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Document currency ID.
    pub currency_id: hesabix_core::ids::CurrencyId,
    /// Product ID.
    pub product_id: ProductId,
    /// Inventory/asset GL account ID.
    pub inventory_account_id: AccountId,
    /// Expense or income GL account ID.
    pub offset_account_id: AccountId,
    /// Quantity (`>= 0`).
    pub quantity: Quantity,
    /// Exact amount (`> 0`).
    pub amount: Money,
    /// Entry date.
    pub entry_date: NaiveDate,
    /// Optional description.
    pub description: Option<String>,
}
