//! Extended `/api/v2/*` handlers: full CRUD, treasury double-entry posting, document
//! reversal, DB-backed FIFO/LIFO/WA inventory valuation, Iranian Tax/VAT engine,
//! payment gateways + idempotent inbound callbacks/webhooks, and PDF/XLSX/CSV export.

use crate::error::AppError;
use crate::extractors::{RequestMeta, Tenant};
use crate::payments::{
    generate_callback_token, initiate_gateway_payment, validate_callback_base_url,
    verify_callback_token_ct, verify_gateway_payment,
};
use crate::report_export::{ExportFormat, ReportTable, render_report_with_logo};
use crate::state::AppState;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{NaiveDate, Utc};
use hesabix_core::entities::InventoryValuationMethod;
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{
    AccountId, BankAccountId, CashRegisterId, CategoryId, DocumentId, DocumentLineId,
    PaymentGatewayId, PaymentIntentId, PersonGroupId, PersonId, PettyCashId, ProductId, TaxRateId,
    WarehouseId,
};
use hesabix_core::inventory::{KardexResult, compute_kardex};
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, CurrencyRounding, ExchangeRate, Money, Quantity};
use hesabix_core::rbac::PermissionFlag;
use hesabix_core::tax::{
    DEFAULT_IRAN_VAT_PERCENT, TaxCalculationInput, TaxMode, VatPeriodSummary, compute_line_tax,
};
use hesabix_db_pg::{TenantTx, repos};
use hesabix_proto::accounting::{
    AccountDto, BankAccountDto, CashRegisterDto, CategoryDto, CreateTaxRateRequest, DocumentDto,
    InventoryValuationReportDto, InventoryValuationRowDto, PersonDto, PersonGroupDto, PettyCashDto,
    PostTreasuryEntryRequest, PostTreasuryEntryResponse, ProductDto, ReverseDocumentRequest,
    TaxCalculateLineResult, TaxCalculateRequest, TaxCalculateResponse, TaxRateDto,
    TreasuryEntryKind, UpdateAccountRequest, UpdateBankAccountRequest, UpdateCashRegisterRequest,
    UpdatePersonRequest, UpdatePettyCashRequest, UpdateProductRequest, UpdateWarehouseRequest,
    WarehouseDto,
};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::i18n::MessageKey;
use hesabix_proto::payments::{
    ConfigurePaymentGatewayRequest, InitiatePaymentRequest, PaymentCallbackResultDto,
    PaymentGatewayDto, PaymentGatewayProvider, PaymentIntentDto, PaymentIntentStatus,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use std::collections::HashMap;

fn hlc_now() -> Hlc {
    let ms = u64::try_from(Utc::now().timestamp_millis().max(0)).unwrap_or(0);
    Hlc::new(ms, 0, 0)
}

fn not_found(entity: &str, tenant: &Tenant) -> AppError {
    AppError::from_db(
        hesabix_db_pg::DbError::NotFound(format!("{entity} not found")),
        &tenant.meta.request_id,
        tenant.meta.locale,
    )
}

fn export_response(
    table: &ReportTable,
    format: ExportFormat,
    slug: &str,
    logo: Option<(&str, &[u8])>,
) -> Response {
    let bytes = render_report_with_logo(table, format, logo);
    let filename = format!("{slug}.{}", format.extension());
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, format.content_type()),
            (header::CONTENT_DISPOSITION, "attachment"),
        ],
        bytes,
    )
        .into_response()
        .tap_filename(&filename)
}

trait ResponseFilenameExt {
    fn tap_filename(self, filename: &str) -> Self;
}

impl ResponseFilenameExt for Response {
    fn tap_filename(mut self, filename: &str) -> Self {
        let disp = format!("attachment; filename=\"{filename}\"");
        if let Ok(val) = header::HeaderValue::from_str(&disp) {
            self.headers_mut().insert(header::CONTENT_DISPOSITION, val);
        }
        self
    }
}

// ---------------------------------------------------------------------------
// Full CRUD: Accounts, Persons, Products, Warehouses, Categories, Groups,
// Banks, Cash Registers, Petty Cash, Documents + Reversal
// ---------------------------------------------------------------------------

pub(crate) async fn get_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<AccountId>,
) -> Result<Json<ApiSuccess<AccountDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_account(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("account", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

pub(crate) async fn update_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<AccountId>,
    Json(body): Json<UpdateAccountRequest>,
) -> Result<Json<ApiSuccess<AccountDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_account(
        &mut tx,
        id,
        body.parent_id,
        &body.code,
        &body.name,
        body.account_type,
        hlc_now(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    .ok_or_else(|| not_found("account", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<AccountId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_account(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("account", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn get_person_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PersonId>,
) -> Result<Json<ApiSuccess<PersonDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadPersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_person(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("person", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

pub(crate) async fn update_person_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PersonId>,
    Json(body): Json<UpdatePersonRequest>,
) -> Result<Json<ApiSuccess<PersonDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WritePersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let dto = PersonDto {
        id,
        person_group_id: body.person_group_id,
        code: body.code,
        alias_name: body.alias_name,
        person_types: body.person_types,
        phone: body.phone,
        email: body.email,
        address: body.address,
        national_id: body.national_id,
        version: 0,
    };
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_person(&mut tx, &dto, hlc_now())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("person", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_person_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PersonId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WritePersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_person(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("person", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn get_product_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
) -> Result<Json<ApiSuccess<ProductDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_product(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("product", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

pub(crate) async fn update_product_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
    Json(body): Json<UpdateProductRequest>,
) -> Result<Json<ApiSuccess<ProductDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let dto = ProductDto {
        id,
        category_id: body.category_id,
        code: body.code,
        name: body.name,
        item_type: body.item_type,
        sale_price: body.sale_price,
        purchase_price: body.purchase_price,
        barcode: body.barcode,
        unit: body.unit,
        version: 0,
    };
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_product(&mut tx, &dto, hlc_now())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("product", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_product_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_product(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("product", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn get_warehouse_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<WarehouseId>,
) -> Result<Json<ApiSuccess<WarehouseDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_warehouse(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("warehouse", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

pub(crate) async fn update_warehouse_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<WarehouseId>,
    Json(body): Json<UpdateWarehouseRequest>,
) -> Result<Json<ApiSuccess<WarehouseDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_warehouse(
        &mut tx,
        id,
        &body.code,
        &body.name,
        body.is_active,
        hlc_now(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    .ok_or_else(|| not_found("warehouse", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_warehouse_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<WarehouseId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_warehouse(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("warehouse", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

#[derive(Deserialize)]
pub(crate) struct UpdateCategoryBody {
    parent_id: Option<CategoryId>,
    name: String,
}

pub(crate) async fn update_category_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<CategoryId>,
    Json(body): Json<UpdateCategoryBody>,
) -> Result<Json<ApiSuccess<CategoryDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_category(&mut tx, id, body.parent_id, &body.name)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("category", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_category_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<CategoryId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_category(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("category", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

#[derive(Deserialize)]
pub(crate) struct UpdatePersonGroupBody {
    name: String,
}

pub(crate) async fn update_person_group_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PersonGroupId>,
    Json(body): Json<UpdatePersonGroupBody>,
) -> Result<Json<ApiSuccess<PersonGroupDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WritePersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_person_group(&mut tx, id, &body.name)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("person_group", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_person_group_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PersonGroupId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WritePersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_person_group(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("person_group", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn get_bank_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<BankAccountId>,
) -> Result<Json<ApiSuccess<BankAccountDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_bank_account(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("bank_account", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

pub(crate) async fn update_bank_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<BankAccountId>,
    Json(body): Json<UpdateBankAccountRequest>,
) -> Result<Json<ApiSuccess<BankAccountDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_bank_account(
        &mut tx,
        id,
        &body.code,
        &body.name,
        body.account_number.as_deref(),
        body.sheba_number.as_deref(),
        body.card_number.as_deref(),
        body.is_active,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    .ok_or_else(|| not_found("bank_account", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_bank_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<BankAccountId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_bank_account(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("bank_account", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn get_cash_register_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<CashRegisterId>,
) -> Result<Json<ApiSuccess<CashRegisterDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_cash_register(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("cash_register", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

pub(crate) async fn update_cash_register_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<CashRegisterId>,
    Json(body): Json<UpdateCashRegisterRequest>,
) -> Result<Json<ApiSuccess<CashRegisterDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_cash_register(&mut tx, id, &body.code, &body.name, body.is_active)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("cash_register", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_cash_register_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<CashRegisterId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_cash_register(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("cash_register", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn get_petty_cash_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PettyCashId>,
) -> Result<Json<ApiSuccess<PettyCashDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_petty_cash(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("petty_cash", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

pub(crate) async fn update_petty_cash_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PettyCashId>,
    Json(body): Json<UpdatePettyCashRequest>,
) -> Result<Json<ApiSuccess<PettyCashDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let updated = repos::update_petty_cash(&mut tx, id, &body.code, &body.name, body.is_active)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("petty_cash", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(updated, tenant.meta.request_id)))
}

pub(crate) async fn delete_petty_cash_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PettyCashId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_petty_cash(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("petty_cash", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn get_document_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<DocumentId>,
) -> Result<Json<ApiSuccess<DocumentDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_document_full(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("document", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

pub(crate) async fn reverse_document_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<DocumentId>,
    Json(body): Json<ReverseDocumentRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<serde_json::Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (rev_id, rev_code, seq) = repos::reverse_document(
        &mut tx,
        id,
        tenant.ctx.user_id,
        body.reversal_date,
        body.reason.as_deref(),
        hlc_now(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            serde_json::json!({
                "reversed_document_id": id,
                "reversal_document_id": rev_id,
                "code": rev_code,
                "server_seq": seq,
            }),
            tenant.meta.request_id,
        )),
    ))
}

// ---------------------------------------------------------------------------
// Treasury Double-Entry Posting
// ---------------------------------------------------------------------------

pub(crate) async fn post_treasury_entry_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<PostTreasuryEntryRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<PostTreasuryEntryResponse>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if req.amount.value() <= Decimal::ZERO {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_AMOUNT",
            MessageKey::ValidationError,
            "amount must be strictly positive",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let doc_type = match req.kind {
        TreasuryEntryKind::Receipt => DocumentType::Receipt,
        TreasuryEntryKind::Payment => DocumentType::Payment,
        TreasuryEntryKind::Transfer => DocumentType::Transfer,
        TreasuryEntryKind::Expense | TreasuryEntryKind::Income => DocumentType::ExpenseIncome,
    };
    let doc_id = req.document_id.unwrap_or_else(DocumentId::new_v7);
    let base_amt = BaseMoney::from_decimal(req.amount.value());
    let doc = JournalDocument {
        id: doc_id,
        business_id: tenant.ctx.business_id,
        fiscal_year_id: req.fiscal_year_id,
        currency_id: req.currency_id,
        created_by_user_id: tenant.ctx.user_id,
        project_id: None,
        code: None,
        provisional_code: None,
        document_date: req.entry_date,
        registered_at: Utc::now(),
        document_type: doc_type,
        status: DocumentStatus::Posted,
        is_proforma: false,
        description: req.description.clone(),
        lines: vec![
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: req.debit_account_id,
                person_id: req.person_id,
                product_id: None,
                bank_account_id: req.bank_account_id,
                cash_register_id: req.cash_register_id,
                petty_cash_id: req.petty_cash_id,
                check_id: None,
                quantity: None,
                debit: req.amount,
                credit: Money::ZERO,
                exchange_rate: ExchangeRate::ONE,
                debit_base: base_amt,
                credit_base: BaseMoney::ZERO,
                description: req.description.clone(),
            },
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: req.credit_account_id,
                person_id: req.person_id,
                product_id: None,
                bank_account_id: req.bank_account_id,
                cash_register_id: req.cash_register_id,
                petty_cash_id: req.petty_cash_id,
                check_id: None,
                quantity: None,
                debit: Money::ZERO,
                credit: req.amount,
                exchange_rate: ExchangeRate::ONE,
                debit_base: BaseMoney::ZERO,
                credit_base: base_amt,
                description: req.description,
            },
        ],
    };
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (code, server_seq) = repos::insert_posted_document(&mut tx, &doc, hlc_now())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            PostTreasuryEntryResponse {
                document_id: doc_id,
                code,
                server_seq,
            },
            tenant.meta.request_id,
        )),
    ))
}

// ---------------------------------------------------------------------------
// DB-Backed Inventory Valuation & Kardex (FIFO / LIFO / WeightedAverage)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub(crate) struct KardexDbQuery {
    method: Option<InventoryValuationMethod>,
    warehouse_id: Option<WarehouseId>,
}

pub(crate) async fn kardex_product_db_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(product_id): Path<ProductId>,
    Query(q): Query<KardexDbQuery>,
) -> Result<Json<ApiSuccess<KardexResult>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (neg_policy, default_method) = repos::get_inventory_policy_and_method(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let movements = repos::list_product_stock_movements(&mut tx, product_id, q.warehouse_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let result = compute_kardex(
        product_id,
        q.method.unwrap_or(default_method),
        neg_policy,
        2,
        CurrencyRounding::HalfAwayFromZero,
        &movements,
    )
    .map_err(|e| AppError::from_domain(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(result, tenant.meta.request_id)))
}

async fn compute_valuation_report(
    tx: &mut TenantTx<'_>,
    method_override: Option<InventoryValuationMethod>,
    warehouse_id: Option<WarehouseId>,
) -> Result<InventoryValuationReportDto, AppError> {
    let (neg_policy, default_method) =
        repos::get_inventory_policy_and_method(tx)
            .await
            .map_err(|e| {
                AppError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DB_ERROR",
                    MessageKey::InternalError,
                    e.to_string(),
                    "",
                    hesabix_proto::i18n::Locale::En,
                )
            })?;
    let method = method_override.unwrap_or(default_method);
    let products = repos::list_tangible_products(tx).await.map_err(|e| {
        AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            MessageKey::InternalError,
            e.to_string(),
            "",
            hesabix_proto::i18n::Locale::En,
        )
    })?;
    let mut items = Vec::with_capacity(products.len());
    let mut total_qty = Decimal::ZERO;
    let mut total_val = Decimal::ZERO;
    for (pid, code, name, unit) in products {
        let moves = repos::list_product_stock_movements(tx, pid, warehouse_id)
            .await
            .map_err(|e| {
                AppError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DB_ERROR",
                    MessageKey::InternalError,
                    e.to_string(),
                    "",
                    hesabix_proto::i18n::Locale::En,
                )
            })?;
        let res = compute_kardex(
            pid,
            method,
            neg_policy,
            2,
            CurrencyRounding::HalfAwayFromZero,
            &moves,
        )
        .map_err(|e| AppError::from_domain(e, "", hesabix_proto::i18n::Locale::En))?;
        total_qty += res.ending_qty.value();
        total_val += res.ending_value_base.value();
        items.push(InventoryValuationRowDto {
            product_id: pid,
            product_code: code,
            product_name: name,
            unit,
            ending_qty: res.ending_qty,
            ending_value_base: res.ending_value_base,
            open_lot_count: res.open_lots.len(),
        });
    }
    Ok(InventoryValuationReportDto {
        method,
        items,
        total_quantity: Quantity::from_decimal(total_qty),
        total_value_base: BaseMoney::from_decimal(total_val),
    })
}

pub(crate) async fn inventory_valuation_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<KardexDbQuery>,
) -> Result<Json<ApiSuccess<InventoryValuationReportDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let report = compute_valuation_report(&mut tx, q.method, q.warehouse_id).await?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(report, tenant.meta.request_id)))
}

// ---------------------------------------------------------------------------
// Tax / VAT Rates, Calculator & Seasonal Report
// ---------------------------------------------------------------------------

pub(crate) async fn list_tax_rates_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<TaxRateDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_tax_rates(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

pub(crate) async fn create_tax_rate_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(body): Json<CreateTaxRateRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<TaxRateDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if body.rate_percent < Decimal::ZERO || body.rate_percent > Decimal::from(100) {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_TAX_RATE",
            MessageKey::ValidationError,
            "rate_percent must be between 0 and 100",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let dto = TaxRateDto {
        id: TaxRateId::new_v7(),
        code: body.code,
        name: body.name,
        rate_percent: body.rate_percent,
        mode: body.mode,
        is_default: body.is_default,
        is_active: true,
    };
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_tax_rate(&mut tx, &dto)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(created, tenant.meta.request_id)),
    ))
}

pub(crate) async fn delete_tax_rate_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<TaxRateId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_tax_rate(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("tax_rate", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn calculate_tax_handler(
    meta: RequestMeta,
    Json(req): Json<TaxCalculateRequest>,
) -> Result<Json<ApiSuccess<TaxCalculateResponse>>, AppError> {
    let default_rate = req.default_rate_percent.unwrap_or(DEFAULT_IRAN_VAT_PERCENT);
    let default_mode = req.default_mode.unwrap_or(TaxMode::Exclusive);
    let dp = req.decimal_places.unwrap_or(0);
    let rounding = req.rounding.unwrap_or(CurrencyRounding::HalfAwayFromZero);

    let mut lines = Vec::with_capacity(req.lines.len());
    let mut total_gross = Decimal::ZERO;
    let mut total_disc = Decimal::ZERO;
    let mut total_base = Decimal::ZERO;
    let mut total_tax = Decimal::ZERO;
    let mut total_net = Decimal::ZERO;

    for (idx, l) in req.lines.iter().enumerate() {
        let out = compute_line_tax(&TaxCalculationInput {
            quantity: l.quantity,
            unit_price: l.unit_price,
            discount: l.discount,
            tax_rate_percent: l.rate_percent.unwrap_or(default_rate),
            mode: l.mode.unwrap_or(default_mode),
            decimal_places: dp,
            rounding,
        })
        .map_err(|e| AppError::from_domain(e, &meta.request_id, meta.locale))?;
        total_gross += out.gross_amount.value();
        total_disc += out.discount_amount.value();
        total_base += out.taxable_base.value();
        total_tax += out.tax_amount.value();
        total_net += out.net_payable.value();
        lines.push(TaxCalculateLineResult {
            index: idx,
            gross_amount: out.gross_amount,
            discount_amount: out.discount_amount,
            taxable_base: out.taxable_base,
            tax_amount: out.tax_amount,
            net_payable: out.net_payable,
        });
    }

    Ok(Json(ApiSuccess::new(
        TaxCalculateResponse {
            lines,
            total_gross: Money::from_decimal(total_gross),
            total_discount: Money::from_decimal(total_disc),
            total_taxable_base: Money::from_decimal(total_base),
            total_tax: Money::from_decimal(total_tax),
            total_net_payable: Money::from_decimal(total_net),
        },
        meta.request_id,
    )))
}

#[derive(Deserialize)]
pub(crate) struct DateRangeQuery {
    from_date: Option<NaiveDate>,
    to_date: Option<NaiveDate>,
}

fn default_date_range(q: &DateRangeQuery) -> (NaiveDate, NaiveDate) {
    let today = Utc::now().date_naive();
    let from = q
        .from_date
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or(today));
    let to = q.to_date.unwrap_or(today);
    (from, to)
}

pub(crate) async fn vat_report_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<DateRangeQuery>,
) -> Result<Json<ApiSuccess<VatPeriodSummary>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (from, to) = default_date_range(&q);
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let summary = repos::vat_period_summary(&mut tx, from, to)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(summary, tenant.meta.request_id)))
}

// ---------------------------------------------------------------------------
// Iranian Payment Gateways & Inbound Callbacks / Webhooks
// ---------------------------------------------------------------------------

pub(crate) async fn list_payment_gateways_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<PaymentGatewayDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let list = repos::list_payment_gateways(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(list, tenant.meta.request_id)))
}

pub(crate) async fn create_payment_gateway_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<ConfigurePaymentGatewayRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<PaymentGatewayDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let cb = validate_callback_base_url(&req.callback_base_url, req.is_sandbox).map_err(|m| {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_CALLBACK_URL",
            MessageKey::ValidationError,
            m,
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_payment_gateway(
        &mut tx,
        &repos::NewPaymentGateway {
            id: PaymentGatewayId::new_v7(),
            provider: req.provider,
            display_name: &req.display_name,
            merchant_id: &req.merchant_id,
            api_secret: req.api_secret.as_deref(),
            callback_base_url: &cb,
            webhook_secret: req.webhook_secret.as_deref(),
            is_sandbox: req.is_sandbox,
            settlement_account_id: req.settlement_account_id,
        },
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(created, tenant.meta.request_id)),
    ))
}

pub(crate) async fn delete_payment_gateway_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PaymentGatewayId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos::delete_payment_gateway(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("payment_gateway", &tenant));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true, "id": id }),
        tenant.meta.request_id,
    )))
}

pub(crate) async fn initiate_payment_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<InitiatePaymentRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<PaymentIntentDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let gw = repos::get_payment_gateway_secret(&mut tx, req.gateway_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("payment_gateway", &tenant))?;
    if !gw.is_active {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "GATEWAY_INACTIVE",
            MessageKey::Conflict,
            "payment gateway is inactive",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }

    let intent_id = PaymentIntentId::new_v7();
    let (raw_token, token_sha256) = generate_callback_token();
    let callback_url = format!(
        "{}/api/v2/payments/callback/{}?token={raw_token}",
        gw.callback_base_url,
        gw.provider.as_str()
    );
    let init = initiate_gateway_payment(
        &gw,
        req.amount_rial,
        &req.description,
        &callback_url,
        intent_id.as_uuid(),
        req.mobile.as_deref(),
        req.email.as_deref(),
        req.simulate_sandbox.unwrap_or(false),
    )
    .await
    .map_err(|msg| {
        AppError::new(
            StatusCode::BAD_GATEWAY,
            "GATEWAY_ERROR",
            MessageKey::ValidationError,
            msg,
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;

    let created = repos::insert_payment_intent(
        &mut tx,
        &repos::NewPaymentIntent {
            id: intent_id,
            gateway_id: gw.id,
            provider: gw.provider,
            amount_rial: req.amount_rial,
            authority: &init.authority,
            callback_token_sha256: &token_sha256,
            payment_url: &init.payment_url,
            callback_url: &callback_url,
            description: &req.description,
            document_id: req.document_id,
            person_id: req.person_id,
            fiscal_year_id: req.fiscal_year_id,
            currency_id: req.currency_id,
            counterparty_account_id: req.counterparty_account_id,
            created_by_user_id: tenant.ctx.user_id,
        },
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(created, tenant.meta.request_id)),
    ))
}

pub(crate) async fn list_payment_intents_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<PaymentIntentDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let list = repos::list_payment_intents(&mut tx, 100)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(list, tenant.meta.request_id)))
}

pub(crate) async fn get_payment_intent_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<PaymentIntentId>,
) -> Result<Json<ApiSuccess<PaymentIntentDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rec = repos::get_payment_intent(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("payment_intent", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rec.dto, tenant.meta.request_id)))
}

fn parse_provider_slug(slug: &str) -> Option<PaymentGatewayProvider> {
    match slug.trim().to_ascii_lowercase().as_str() {
        "zarinpal" => Some(PaymentGatewayProvider::Zarinpal),
        "zibal" => Some(PaymentGatewayProvider::Zibal),
        "idpay" => Some(PaymentGatewayProvider::Idpay),
        "digipay" => Some(PaymentGatewayProvider::Digipay),
        "irandargah" => Some(PaymentGatewayProvider::Irandargah),
        _ => None,
    }
}

async fn process_gateway_callback(
    state: AppState,
    meta: RequestMeta,
    provider_slug: String,
    params: HashMap<String, String>,
) -> Result<Json<ApiSuccess<PaymentCallbackResultDto>>, AppError> {
    let provider = parse_provider_slug(&provider_slug).ok_or_else(|| {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "UNKNOWN_PROVIDER",
            MessageKey::ValidationError,
            "unknown payment provider",
            &meta.request_id,
            meta.locale,
        )
    })?;

    let authority = params
        .get("Authority")
        .or_else(|| params.get("authority"))
        .or_else(|| params.get("trackId"))
        .or_else(|| params.get("id"))
        .or_else(|| params.get("ticket"))
        .cloned()
        .unwrap_or_default();
    let token = params.get("token").cloned().unwrap_or_default();
    if authority.trim().is_empty() || token.trim().is_empty() {
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            "INVALID_CALLBACK_SIGNATURE",
            MessageKey::Unauthorized,
            "authority and callback token are required",
            &meta.request_id,
            meta.locale,
        ));
    }

    let (business_id, intent_id, expected_sha256) =
        repos::lookup_payment_callback_route(&state.db, provider, &authority)
            .await
            .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?
            .ok_or_else(|| {
                AppError::new(
                    StatusCode::NOT_FOUND,
                    "PAYMENT_INTENT_NOT_FOUND",
                    MessageKey::NotFound,
                    "payment callback route not found",
                    &meta.request_id,
                    meta.locale,
                )
            })?;

    if !verify_callback_token_ct(&token, &expected_sha256) {
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            "INVALID_CALLBACK_TOKEN",
            MessageKey::Unauthorized,
            "invalid callback verification token",
            &meta.request_id,
            meta.locale,
        ));
    }

    let mut tx = TenantTx::begin(&state.db, business_id)
        .await
        .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
    let rec = repos::get_payment_intent(&mut tx, intent_id)
        .await
        .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?
        .ok_or_else(|| {
            AppError::new(
                StatusCode::NOT_FOUND,
                "PAYMENT_INTENT_NOT_FOUND",
                MessageKey::NotFound,
                "payment intent not found",
                &meta.request_id,
                meta.locale,
            )
        })?;

    // Idempotent replay: never double-verify or double-post receipt!
    if rec.dto.status == PaymentIntentStatus::Verified {
        tx.commit()
            .await
            .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
        return Ok(Json(ApiSuccess::new(
            PaymentCallbackResultDto {
                intent_id: rec.dto.id,
                provider,
                authority: rec.dto.authority,
                status: PaymentIntentStatus::Verified,
                already_verified: true,
                ref_id: rec.dto.ref_id,
                card_pan_masked: rec.dto.card_pan_masked,
                settled_document_id: rec.dto.settled_document_id,
            },
            meta.request_id,
        )));
    }

    let gw_status_flag = params
        .get("Status")
        .or_else(|| params.get("status"))
        .map(|s| s.to_ascii_uppercase());
    let explicitly_failed = matches!(
        gw_status_flag.as_deref(),
        Some("NOK" | "CANCEL" | "CANCELLED" | "FAILED" | "FAIL" | "ERROR" | "0")
    );
    if explicitly_failed {
        repos::mark_payment_intent_status(&mut tx, intent_id, PaymentIntentStatus::Cancelled)
            .await
            .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
        tx.commit()
            .await
            .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
        return Ok(Json(ApiSuccess::new(
            PaymentCallbackResultDto {
                intent_id,
                provider,
                authority,
                status: PaymentIntentStatus::Cancelled,
                already_verified: false,
                ref_id: None,
                card_pan_masked: None,
                settled_document_id: None,
            },
            meta.request_id,
        )));
    }

    let gw = repos::get_payment_gateway_secret(&mut tx, rec.dto.gateway_id)
        .await
        .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?
        .ok_or_else(|| {
            AppError::new(
                StatusCode::NOT_FOUND,
                "GATEWAY_NOT_FOUND",
                MessageKey::NotFound,
                "gateway not found",
                &meta.request_id,
                meta.locale,
            )
        })?;
    let verified =
        verify_gateway_payment(&gw, &authority, rec.dto.amount_rial, intent_id.as_uuid())
            .await
            .map_err(|m| {
                AppError::new(
                    StatusCode::BAD_GATEWAY,
                    "GATEWAY_VERIFY_ERROR",
                    MessageKey::ValidationError,
                    m,
                    &meta.request_id,
                    meta.locale,
                )
            })?;

    if !verified.verified {
        repos::mark_payment_intent_status(&mut tx, intent_id, PaymentIntentStatus::Failed)
            .await
            .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
        tx.commit()
            .await
            .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
        return Ok(Json(ApiSuccess::new(
            PaymentCallbackResultDto {
                intent_id,
                provider,
                authority,
                status: PaymentIntentStatus::Failed,
                already_verified: false,
                ref_id: None,
                card_pan_masked: None,
                settled_document_id: None,
            },
            meta.request_id,
        )));
    }

    let ref_id = verified.ref_id.unwrap_or_else(|| authority.clone());
    let mut settled_doc_id = None;
    if let (Some(dr_acct), Some(cr_acct), Some(fy_id), Some(cur_id)) = (
        gw.settlement_account_id,
        rec.counterparty_account_id,
        rec.fiscal_year_id,
        rec.currency_id,
    ) {
        let doc_id = DocumentId::new_v7();
        let base_amt = BaseMoney::from_decimal(rec.dto.amount_rial.value());
        let desc = format!("Online payment ({}) ref={}", provider.as_str(), ref_id);
        let receipt_doc = JournalDocument {
            id: doc_id,
            business_id,
            fiscal_year_id: fy_id,
            currency_id: cur_id,
            created_by_user_id: rec.created_by_user_id,
            project_id: None,
            code: None,
            provisional_code: None,
            document_date: Utc::now().date_naive(),
            registered_at: Utc::now(),
            document_type: DocumentType::Receipt,
            status: DocumentStatus::Posted,
            is_proforma: false,
            description: Some(desc.clone()),
            lines: vec![
                DocumentLine {
                    id: DocumentLineId::new_v7(),
                    account_id: dr_acct,
                    person_id: rec.person_id,
                    product_id: None,
                    bank_account_id: None,
                    cash_register_id: None,
                    petty_cash_id: None,
                    check_id: None,
                    quantity: None,
                    debit: rec.dto.amount_rial,
                    credit: Money::ZERO,
                    exchange_rate: ExchangeRate::ONE,
                    debit_base: base_amt,
                    credit_base: BaseMoney::ZERO,
                    description: Some(desc.clone()),
                },
                DocumentLine {
                    id: DocumentLineId::new_v7(),
                    account_id: cr_acct,
                    person_id: rec.person_id,
                    product_id: None,
                    bank_account_id: None,
                    cash_register_id: None,
                    petty_cash_id: None,
                    check_id: None,
                    quantity: None,
                    debit: Money::ZERO,
                    credit: rec.dto.amount_rial,
                    exchange_rate: ExchangeRate::ONE,
                    debit_base: BaseMoney::ZERO,
                    credit_base: base_amt,
                    description: Some(desc),
                },
            ],
        };
        repos::insert_posted_document(&mut tx, &receipt_doc, hlc_now())
            .await
            .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
        settled_doc_id = Some(doc_id);
    }

    repos::mark_payment_intent_verified(
        &mut tx,
        intent_id,
        &ref_id,
        verified.card_pan_masked.as_deref(),
        settled_doc_id,
    )
    .await
    .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;

    Ok(Json(ApiSuccess::new(
        PaymentCallbackResultDto {
            intent_id,
            provider,
            authority,
            status: PaymentIntentStatus::Verified,
            already_verified: false,
            ref_id: Some(ref_id),
            card_pan_masked: verified.card_pan_masked,
            settled_document_id: settled_doc_id,
        },
        meta.request_id,
    )))
}

pub(crate) async fn payment_callback_get_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    Path(provider): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<ApiSuccess<PaymentCallbackResultDto>>, AppError> {
    process_gateway_callback(state, meta, provider, params).await
}

pub(crate) async fn payment_callback_post_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    Path(provider): Path<String>,
    Query(mut params): Query<HashMap<String, String>>,
    body: Bytes,
) -> Result<Json<ApiSuccess<PaymentCallbackResultDto>>, AppError> {
    if !body.is_empty()
        && let Ok(serde_json::Value::Object(map)) = serde_json::from_slice(&body)
    {
        for (k, v) in map {
            let s = match v {
                serde_json::Value::String(st) => st,
                serde_json::Value::Number(n) => n.to_string(),
                _ => continue,
            };
            params.entry(k).or_insert(s);
        }
    }
    process_gateway_callback(state, meta, provider, params).await
}

// ---------------------------------------------------------------------------
// Downloadable Report Exports (PDF / OOXML .xlsx / Formula-Safe CSV)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub(crate) struct ExportQuery {
    format: Option<ExportFormat>,
    from_date: Option<NaiveDate>,
    to_date: Option<NaiveDate>,
    method: Option<InventoryValuationMethod>,
}

pub(crate) async fn export_trial_balance_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = repos::trial_balance(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (brand, logo) = crate::branding::resolve_effective_branding(&state, &mut tx).await;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let total_dr: Decimal = rows.iter().map(|r| r.total_debit_base.value()).sum();
    let total_cr: Decimal = rows.iter().map(|r| r.total_credit_base.value()).sum();
    let table = ReportTable {
        title: format!("{brand} — Trial Balance"),
        subtitle: format!(
            "Business {} | {}",
            tenant.ctx.business_id,
            Utc::now().date_naive()
        ),
        headers: vec![
            "Code".to_owned(),
            "Account".to_owned(),
            "Debit".to_owned(),
            "Credit".to_owned(),
            "Net Balance".to_owned(),
        ],
        numeric_columns: vec![false, false, true, true, true],
        rows: rows
            .into_iter()
            .map(|r| {
                vec![
                    r.account_code,
                    r.account_name,
                    r.total_debit_base.to_normalized_string(),
                    r.total_credit_base.to_normalized_string(),
                    r.net_balance_base.to_normalized_string(),
                ]
            })
            .collect(),
        summary: vec![
            ("Total Debit".to_owned(), total_dr.normalize().to_string()),
            ("Total Credit".to_owned(), total_cr.normalize().to_string()),
        ],
    };
    Ok(export_response(
        &table,
        q.format.unwrap_or_default(),
        "trial-balance",
        logo.as_ref().map(|(m, b)| (m.as_str(), b.as_slice())),
    ))
}

pub(crate) async fn export_pnl_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let pnl = repos::pnl_report(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (brand, logo) = crate::branding::resolve_effective_branding(&state, &mut tx).await;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let table = ReportTable {
        title: format!("{brand} — Profit and Loss"),
        subtitle: format!(
            "Business {} | {}",
            tenant.ctx.business_id,
            Utc::now().date_naive()
        ),
        headers: vec!["Line".to_owned(), "Amount (Base)".to_owned()],
        numeric_columns: vec![false, true],
        rows: vec![
            vec![
                "Revenue".to_owned(),
                pnl.revenue_base.to_normalized_string(),
            ],
            vec![
                "Expenses".to_owned(),
                pnl.expenses_base.to_normalized_string(),
            ],
            vec![
                "Net Profit".to_owned(),
                pnl.net_profit_base.to_normalized_string(),
            ],
        ],
        summary: vec![(
            "Net Profit".to_owned(),
            pnl.net_profit_base.to_normalized_string(),
        )],
    };
    Ok(export_response(
        &table,
        q.format.unwrap_or_default(),
        "profit-and-loss",
        logo.as_ref().map(|(m, b)| (m.as_str(), b.as_slice())),
    ))
}

pub(crate) async fn export_balance_sheet_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let bs = repos::balance_sheet_report(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (brand, logo) = crate::branding::resolve_effective_branding(&state, &mut tx).await;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let table = ReportTable {
        title: format!("{brand} — Balance Sheet"),
        subtitle: format!(
            "Business {} | {}",
            tenant.ctx.business_id,
            Utc::now().date_naive()
        ),
        headers: vec!["Section".to_owned(), "Amount (Base)".to_owned()],
        numeric_columns: vec![false, true],
        rows: vec![
            vec!["Assets".to_owned(), bs.assets_base.to_normalized_string()],
            vec![
                "Liabilities".to_owned(),
                bs.liabilities_base.to_normalized_string(),
            ],
            vec![
                "Equity (incl. Net Profit)".to_owned(),
                bs.equity_base.to_normalized_string(),
            ],
        ],
        summary: vec![(
            "Total Assets".to_owned(),
            bs.assets_base.to_normalized_string(),
        )],
    };
    Ok(export_response(
        &table,
        q.format.unwrap_or_default(),
        "balance-sheet",
        logo.as_ref().map(|(m, b)| (m.as_str(), b.as_slice())),
    ))
}

pub(crate) async fn export_inventory_valuation_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rep = compute_valuation_report(&mut tx, q.method, None).await?;
    let (brand, logo) = crate::branding::resolve_effective_branding(&state, &mut tx).await;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let table = ReportTable {
        title: format!("{brand} — Inventory Valuation ({:?})", rep.method),
        subtitle: format!(
            "Business {} | {}",
            tenant.ctx.business_id,
            Utc::now().date_naive()
        ),
        headers: vec![
            "Code".to_owned(),
            "Product".to_owned(),
            "Unit".to_owned(),
            "Qty".to_owned(),
            "Value (Base)".to_owned(),
        ],
        numeric_columns: vec![false, false, false, true, true],
        rows: rep
            .items
            .into_iter()
            .map(|r| {
                vec![
                    r.product_code,
                    r.product_name,
                    r.unit,
                    r.ending_qty.to_normalized_string(),
                    r.ending_value_base.to_normalized_string(),
                ]
            })
            .collect(),
        summary: vec![
            (
                "Total Qty".to_owned(),
                rep.total_quantity.to_normalized_string(),
            ),
            (
                "Total Value".to_owned(),
                rep.total_value_base.to_normalized_string(),
            ),
        ],
    };
    Ok(export_response(
        &table,
        q.format.unwrap_or_default(),
        "inventory-valuation",
        logo.as_ref().map(|(m, b)| (m.as_str(), b.as_slice())),
    ))
}

pub(crate) async fn export_vat_summary_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ExportQuery>,
) -> Result<Response, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (from, to) = default_date_range(&DateRangeQuery {
        from_date: q.from_date,
        to_date: q.to_date,
    });
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let vat = repos::vat_period_summary(&mut tx, from, to)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (brand, logo) = crate::branding::resolve_effective_branding(&state, &mut tx).await;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let table = ReportTable {
        title: format!("{brand} — VAT Period Summary"),
        subtitle: format!("{from} to {to}"),
        headers: vec!["Metric".to_owned(), "Amount (Base)".to_owned()],
        numeric_columns: vec![false, true],
        rows: vec![
            vec![
                "Taxable Sales".to_owned(),
                vat.taxable_sales_base.to_normalized_string(),
            ],
            vec![
                "Output VAT".to_owned(),
                vat.output_vat_base.to_normalized_string(),
            ],
            vec![
                "Taxable Purchases".to_owned(),
                vat.taxable_purchases_base.to_normalized_string(),
            ],
            vec![
                "Input VAT".to_owned(),
                vat.input_vat_base.to_normalized_string(),
            ],
            vec![
                "Net VAT Payable".to_owned(),
                vat.net_vat_payable_base.to_normalized_string(),
            ],
        ],
        summary: vec![
            ("Invoices".to_owned(), vat.invoice_count.to_string()),
            (
                "Net Payable".to_owned(),
                vat.net_vat_payable_base.to_normalized_string(),
            ),
        ],
    };
    Ok(export_response(
        &table,
        q.format.unwrap_or_default(),
        "vat-summary",
        logo.as_ref().map(|(m, b)| (m.as_str(), b.as_slice())),
    ))
}
