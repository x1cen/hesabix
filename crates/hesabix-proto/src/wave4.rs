//! Wave 4 DTOs: CRM, Customer Club, Warranty, Distribution, Repair Shop,
//! Procurement, Fixed Assets, Payroll, Classified OA & Marketplace.

use chrono::{DateTime, NaiveDate, Utc};
use hesabix_core::ids::{AccountId, CurrencyId, DocumentId, FiscalYearId, PersonId, ProductId};
use hesabix_core::money::Money;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

/// CRM sales lead DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CrmLeadDto {
    /// Lead ID.
    pub id: Uuid,
    /// Full name.
    pub full_name: String,
    /// Phone.
    pub phone: Option<String>,
    /// Email.
    pub email: Option<String>,
    /// Source.
    pub source: Option<String>,
    /// Stage (`new`, `contacted`, `qualified`, `proposal`, `won`, `lost`).
    pub stage: String,
    /// Estimated deal value.
    pub estimated_value: Money,
    /// Notes.
    pub notes: Option<String>,
    /// Created timestamp.
    pub created_at: DateTime<Utc>,
}

/// Create/update CRM lead request.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateCrmLeadRequest {
    /// Full name.
    pub full_name: String,
    /// Phone.
    pub phone: Option<String>,
    /// Email.
    pub email: Option<String>,
    /// Source.
    pub source: Option<String>,
    /// Stage.
    pub stage: Option<String>,
    /// Estimated value.
    pub estimated_value: Option<Money>,
    /// Notes.
    pub notes: Option<String>,
}

/// Fixed asset record DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FixedAssetDto {
    /// Asset ID.
    pub id: Uuid,
    /// Asset code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Acquisition date.
    pub acquisition_date: NaiveDate,
    /// Original cost.
    pub cost: Money,
    /// Salvage value.
    pub salvage_value: Money,
    /// Accumulated depreciation.
    pub accumulated_depreciation: Money,
    /// Method (`straight_line` or `declining_balance`).
    pub method: String,
    /// Useful life in months.
    pub useful_months: i32,
    /// Annual rate percent (for declining balance).
    pub annual_rate_percent: Money,
}

/// Request to register a fixed asset.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateFixedAssetRequest {
    /// Code.
    pub code: String,
    /// Name.
    pub name: String,
    /// Acquisition date.
    pub acquisition_date: NaiveDate,
    /// Cost.
    pub cost: Money,
    /// Salvage value.
    pub salvage_value: Money,
    /// Method.
    pub method: String,
    /// Useful months.
    pub useful_months: i32,
    /// Annual rate percent.
    pub annual_rate_percent: Money,
}

/// Employee payroll profile DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PayrollEmployeeDto {
    /// Employee ID.
    pub id: Uuid,
    /// Employee code.
    pub employee_code: String,
    /// Full name.
    pub full_name: String,
    /// National ID.
    pub national_id: Option<String>,
    /// SSO insurance number.
    pub insurance_number: Option<String>,
    /// Monthly base salary in Rials.
    pub base_salary_rial: Money,
    /// Housing allowance.
    pub housing_allowance_rial: Money,
    /// Grocery allowance.
    pub grocery_allowance_rial: Money,
    /// Child allowance.
    pub child_allowance_rial: Money,
    /// Active flag.
    pub is_active: bool,
}

/// Create employee request.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreatePayrollEmployeeRequest {
    /// Employee code.
    pub employee_code: String,
    /// Full name.
    pub full_name: String,
    /// National ID.
    pub national_id: Option<String>,
    /// Insurance number.
    pub insurance_number: Option<String>,
    /// Base salary.
    pub base_salary_rial: Money,
    /// Housing allowance.
    pub housing_allowance_rial: Money,
    /// Grocery allowance.
    pub grocery_allowance_rial: Money,
    /// Child allowance.
    pub child_allowance_rial: Money,
}

/// Request to calculate and create a monthly payroll run.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreatePayrollRunRequest {
    /// Period label (e.g., `1405-09`).
    pub period_label: String,
    /// Optional overtime per employee (`employee_id -> amount`).
    pub overtime_by_employee: Option<Value>,
}

/// Request to post a payroll run as a balanced double-entry voucher.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct PostPayrollRunRequest {
    /// Fiscal year ID.
    pub fiscal_year_id: FiscalYearId,
    /// Currency ID.
    pub currency_id: CurrencyId,
    /// Salary expense GL account ID.
    pub expense_account_id: AccountId,
    /// Net salaries payable GL account ID.
    pub salary_payable_account_id: AccountId,
    /// Social security payable GL account ID.
    pub sso_payable_account_id: AccountId,
    /// Income tax payable GL account ID.
    pub tax_payable_account_id: AccountId,
    /// Posting date.
    pub posting_date: NaiveDate,
}

/// Payroll run summary DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PayrollRunDto {
    /// Run ID.
    pub id: Uuid,
    /// Period label.
    pub period_label: String,
    /// Total gross Rial.
    pub total_gross_rial: Money,
    /// Total net payable Rial.
    pub total_net_rial: Money,
    /// Total employee+employer SSO Rial.
    pub total_sso_rial: Money,
    /// Total income tax Rial.
    pub total_tax_rial: Money,
    /// Status (`draft` / `posted`).
    pub status: String,
    /// Posted voucher ID.
    pub voucher_document_id: Option<DocumentId>,
    /// Created timestamp.
    pub created_at: DateTime<Utc>,
}

/// Office Automation letter DTO carrying mandatory `classification_level`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OaLetterDto {
    /// Letter ID.
    pub id: Uuid,
    /// Letter number.
    pub letter_no: String,
    /// Subject.
    pub subject: String,
    /// Body.
    pub body: String,
    /// Direction (`incoming`, `outgoing`, `internal`).
    pub direction: String,
    /// Classification (`public`, `internal`, `confidential`, `secret`).
    pub classification_level: String,
    /// Status.
    pub status: String,
    /// Created timestamp.
    pub created_at: DateTime<Utc>,
}

/// Create OA letter request.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateOaLetterRequest {
    /// Letter number.
    pub letter_no: String,
    /// Subject.
    pub subject: String,
    /// Body.
    pub body: String,
    /// Direction.
    pub direction: String,
    /// Classification (`public`, `internal`, `confidential`, `secret`).
    pub classification_level: String,
}

/// Request to export an OA letter via an external sink (checked by `allow_sink`).
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ExportOaLetterRequest {
    /// Sink (`email`, `ece_export`, `webhook`, `ai_mcp_summary`, `ui_list`).
    pub sink: String,
}

/// Distribution visit DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DistributionVisitDto {
    /// Visit ID.
    pub id: Uuid,
    /// Route ID.
    pub route_id: Option<Uuid>,
    /// Customer person ID.
    pub person_id: Option<PersonId>,
    /// Outcome.
    pub outcome: String,
    /// Notes.
    pub notes: Option<String>,
    /// Visited timestamp.
    pub visited_at: DateTime<Utc>,
}

/// Warranty registration DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WarrantyDto {
    /// Warranty ID.
    pub id: Uuid,
    /// Product ID.
    pub product_id: ProductId,
    /// Person ID.
    pub person_id: Option<PersonId>,
    /// Serial number.
    pub serial_number: String,
    /// Start date.
    pub starts_on: NaiveDate,
    /// Expiry date.
    pub expires_on: NaiveDate,
    /// Status.
    pub status: String,
}
