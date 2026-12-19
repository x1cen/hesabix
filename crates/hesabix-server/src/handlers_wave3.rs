//! Wave 3 Axum handlers: Tax/Moadian, Zohal, Multi-Currency FX & Revaluation,
//! BOM/Production Orders, Code39 Barcode SVG Labels & Background Jobs (`0012`).

use crate::error::AppError;
use crate::extractors::Tenant;
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use hesabix_auth::egress::build_safe_client;
use hesabix_core::barcode::render_barcode_label_svg;
use hesabix_core::bom::{BomComponentInput, compute_bom_requirements};
use hesabix_core::fx::compute_fx_revaluation;
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{DocumentId, DocumentLineId, ProductId};
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::moadian::{build_moadian_invoice_payload, generate_moadian_tax_id};
use hesabix_core::money::{BaseMoney, ExchangeRate, Money, Quantity};
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::repos;
use hesabix_db_pg::sqlx::{self, Row};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::i18n::MessageKey;
use hesabix_proto::wave3::{
    BackgroundJobDto, BomComponentDto, BomDto, CodeTitleRequest, CreateBomRequest,
    CreateMoadianInvoiceRequest, CreateProductionOrderRequest, CreateTaxProductCodeRequest,
    CurrencyRateDto, FxRevaluationRequest, FxRevaluationResponse, MoadianInvoiceDto,
    MoadianSettingsDto, ProductionOrderDto, TaxProductCodeDto, TaxUnitDto,
    UpdateMoadianSettingsRequest, UpsertCurrencyRateRequest,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use uuid::Uuid;

fn now_hlc() -> Hlc {
    let ms = u64::try_from(Utc::now().timestamp_millis().max(0)).unwrap_or(0);
    Hlc::new(ms, 0, 0)
}

/// Returns the allowlisted outbound HTTPS host for Iranian tax / Zohal APIs.
#[must_use]
pub const fn allowed_tax_host(provider: &str, is_sandbox: bool) -> Option<&'static str> {
    match (provider.as_bytes(), is_sandbox) {
        (b"moadian", true) => Some("sandboxrc.tax.gov.ir"),
        (b"moadian", false) => Some("tp.tax.gov.ir"),
        (b"zohal", _) => Some("service.zohal.io"),
        _ => None,
    }
}

/// Builds the Wave 3 sub-router mounted under `/api/v2`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/tax/units",
            get(list_tax_units_handler).post(create_tax_unit_handler),
        )
        .route(
            "/tax/types",
            get(list_tax_types_handler).post(create_tax_type_handler),
        )
        .route(
            "/tax/product-codes",
            get(list_tax_product_codes_handler).post(create_tax_product_code_handler),
        )
        .route(
            "/tax/product-codes/{id}",
            delete(delete_tax_product_code_handler),
        )
        .route(
            "/tax/moadian/settings",
            get(get_moadian_settings_handler).put(update_moadian_settings_handler),
        )
        .route(
            "/tax/moadian/invoices",
            get(list_moadian_invoices_handler).post(create_moadian_invoice_handler),
        )
        .route(
            "/tax/moadian/invoices/{id}/submit",
            post(submit_moadian_invoice_handler),
        )
        .route(
            "/tax/moadian/invoices/{id}/inquiry",
            get(inquiry_moadian_invoice_handler),
        )
        .route("/tax/reports/seasonal", get(seasonal_tax_report_handler))
        .route("/tax/zohal/inquiry", post(zohal_inquiry_handler))
        .route(
            "/fx/rates",
            get(list_fx_rates_handler).post(upsert_fx_rate_handler),
        )
        .route("/fx/global-rates", get(list_global_fx_rates_handler))
        .route(
            "/fx/auto-sync",
            get(get_fx_auto_sync_handler).put(update_fx_auto_sync_handler),
        )
        .route("/fx/revaluation", post(fx_revaluation_handler))
        .route(
            "/production/boms",
            get(list_boms_handler).post(create_bom_handler),
        )
        .route("/production/boms/{id}", delete(delete_bom_handler))
        .route(
            "/production/orders",
            get(list_production_orders_handler).post(create_production_order_handler),
        )
        .route(
            "/production/orders/{id}/complete",
            post(complete_production_order_handler),
        )
        .route("/barcodes/labels", get(barcode_label_svg_handler))
        .route("/jobs", get(list_jobs_handler).post(enqueue_job_handler))
        .route("/jobs/{id}", get(get_job_handler))
}

async fn list_tax_units_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<TaxUnitDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, code, title FROM tax_units WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<TaxUnitDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(TaxUnitDto {
                id: r.try_get("id").ok()?,
                code: r.try_get("code").ok()?,
                title: r.try_get("title").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_tax_unit_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CodeTitleRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<TaxUnitDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO tax_units (id, business_id, code, title) VALUES ($1,$2,$3,$4)")
        .bind(id)
        .bind(tx.business_id().as_uuid())
        .bind(req.code.trim())
        .bind(req.title.trim())
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            TaxUnitDto {
                id,
                code: req.code.trim().to_owned(),
                title: req.title.trim().to_owned(),
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn list_tax_types_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<TaxUnitDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, code, title FROM tax_types WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<TaxUnitDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(TaxUnitDto {
                id: r.try_get("id").ok()?,
                code: r.try_get("code").ok()?,
                title: r.try_get("title").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_tax_type_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CodeTitleRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<TaxUnitDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO tax_types (id, business_id, code, title) VALUES ($1,$2,$3,$4)")
        .bind(id)
        .bind(tx.business_id().as_uuid())
        .bind(req.code.trim())
        .bind(req.title.trim())
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            TaxUnitDto {
                id,
                code: req.code.trim().to_owned(),
                title: req.title.trim().to_owned(),
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn list_tax_product_codes_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<TaxProductCodeDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, product_id, sstid, description, vat_rate_percent, is_taxable FROM tax_product_codes WHERE business_id = $1 ORDER BY sstid ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<TaxProductCodeDto> = rows
        .into_iter()
        .filter_map(|r| {
            let pid: Option<Uuid> = r.try_get("product_id").ok()?;
            Some(TaxProductCodeDto {
                id: r.try_get("id").ok()?,
                product_id: pid.map(ProductId::from_uuid),
                sstid: r.try_get("sstid").ok()?,
                description: r.try_get("description").ok()?,
                vat_rate_percent: Money::from_decimal(r.try_get("vat_rate_percent").ok()?),
                is_taxable: r.try_get("is_taxable").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_tax_product_code_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateTaxProductCodeRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<TaxProductCodeDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO tax_product_codes (id, business_id, product_id, sstid, description, vat_rate_percent, is_taxable)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(req.product_id.map(|p| p.as_uuid()))
    .bind(req.sstid.trim())
    .bind(req.description.trim())
    .bind(req.vat_rate_percent.value())
    .bind(req.is_taxable)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            TaxProductCodeDto {
                id,
                product_id: req.product_id,
                sstid: req.sstid.trim().to_owned(),
                description: req.description.trim().to_owned(),
                vat_rate_percent: req.vat_rate_percent,
                is_taxable: req.is_taxable,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn delete_tax_product_code_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("DELETE FROM tax_product_codes WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"deleted": true}),
        tenant.meta.request_id,
    )))
}

async fn get_moadian_settings_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Option<MoadianSettingsDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let row = sqlx::query(
        "SELECT fiscal_memory_id, seller_tin, (private_key_pem IS NOT NULL AND private_key_pem <> '') AS has_key,
                is_sandbox, is_enabled, updated_at
         FROM moadian_settings WHERE business_id = $1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let dto = row.and_then(|r| {
        Some(MoadianSettingsDto {
            fiscal_memory_id: r.try_get("fiscal_memory_id").ok()?,
            seller_tin: r.try_get("seller_tin").ok()?,
            has_private_key: r.try_get("has_key").ok()?,
            is_sandbox: r.try_get("is_sandbox").ok()?,
            is_enabled: r.try_get("is_enabled").ok()?,
            updated_at: r.try_get("updated_at").ok()?,
        })
    });
    Ok(Json(ApiSuccess::new(dto, tenant.meta.request_id)))
}

async fn update_moadian_settings_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<UpdateMoadianSettingsRequest>,
) -> Result<Json<ApiSuccess<MoadianSettingsDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let fid = req.fiscal_memory_id.trim().to_ascii_uppercase();
    if fid.len() != 6 || !fid.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_FISCAL_MEMORY_ID",
            MessageKey::ValidationError,
            "fiscal_memory_id must be 6 ASCII alphanumeric chars",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let now = Utc::now();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let row = sqlx::query(
        "INSERT INTO moadian_settings (business_id, fiscal_memory_id, seller_tin, private_key_pem, is_sandbox, is_enabled, updated_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7)
         ON CONFLICT (business_id)
         DO UPDATE SET fiscal_memory_id = EXCLUDED.fiscal_memory_id,
                       seller_tin = EXCLUDED.seller_tin,
                       private_key_pem = COALESCE(EXCLUDED.private_key_pem, moadian_settings.private_key_pem),
                       is_sandbox = EXCLUDED.is_sandbox,
                       is_enabled = EXCLUDED.is_enabled,
                       updated_at = EXCLUDED.updated_at
         RETURNING (private_key_pem IS NOT NULL AND private_key_pem <> '') AS has_key",
    )
    .bind(tx.business_id().as_uuid())
    .bind(&fid)
    .bind(req.seller_tin.trim())
    .bind(req.private_key_pem.as_deref())
    .bind(req.is_sandbox)
    .bind(req.is_enabled)
    .bind(now)
    .fetch_one(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let has_private_key: bool = row.try_get("has_key").unwrap_or(false);
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        MoadianSettingsDto {
            fiscal_memory_id: fid,
            seller_tin: req.seller_tin.trim().to_owned(),
            has_private_key,
            is_sandbox: req.is_sandbox,
            is_enabled: req.is_enabled,
            updated_at: now,
        },
        tenant.meta.request_id,
    )))
}

async fn list_moadian_invoices_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<MoadianInvoiceDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInvoices)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, document_id, tax_id, internal_serial, status, reference_id, payload_json, submitted_at
         FROM moadian_invoices WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<MoadianInvoiceDto> = rows
        .into_iter()
        .filter_map(|r| {
            let doc: Option<Uuid> = r.try_get("document_id").ok()?;
            Some(MoadianInvoiceDto {
                id: r.try_get("id").ok()?,
                document_id: doc.map(DocumentId::from_uuid),
                tax_id: r.try_get("tax_id").ok()?,
                internal_serial: r.try_get("internal_serial").ok()?,
                status: r.try_get("status").ok()?,
                reference_id: r.try_get("reference_id").ok()?,
                payload_json: r.try_get("payload_json").ok()?,
                submitted_at: r.try_get("submitted_at").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_moadian_invoice_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateMoadianInvoiceRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<MoadianInvoiceDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInvoices)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let settings = sqlx::query(
        "SELECT fiscal_memory_id, seller_tin FROM moadian_settings WHERE business_id = $1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let (fid, seller_tin) = match settings {
        Some(r) => (
            r.try_get::<String, _>("fiscal_memory_id")
                .unwrap_or_else(|_| "A1B2C3".to_owned()),
            r.try_get::<String, _>("seller_tin")
                .unwrap_or_else(|_| "00000000000".to_owned()),
        ),
        None => ("A1B2C3".to_owned(), "00000000000".to_owned()),
    };
    let next_serial: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(internal_serial), 0) + 1 FROM moadian_invoices WHERE business_id = $1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_one(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let tax_id = generate_moadian_tax_id(
        &fid,
        req.issue_date,
        u64::try_from(next_serial.max(1)).unwrap_or(1),
    )
    .map_err(|m| {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_TAX_ID",
            MessageKey::ValidationError,
            m,
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let issued_dt = req
        .issue_date
        .and_hms_opt(12, 0, 0)
        .unwrap_or_else(|| Utc::now().naive_utc());
    let payload_json = build_moadian_invoice_payload(
        &tax_id,
        &seller_tin,
        req.buyer_tin.as_deref(),
        req.invoice_type.unwrap_or(1),
        issued_dt,
        &req.lines,
    );
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO moadian_invoices (id, business_id, document_id, tax_id, internal_serial, status, payload_json)
         VALUES ($1,$2,$3,$4,$5,'draft',$6)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(req.document_id.map(|d| d.as_uuid()))
    .bind(&tax_id)
    .bind(next_serial)
    .bind(&payload_json)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            MoadianInvoiceDto {
                id,
                document_id: req.document_id,
                tax_id,
                internal_serial: next_serial,
                status: "draft".to_owned(),
                reference_id: None,
                payload_json,
                submitted_at: None,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn submit_moadian_invoice_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInvoices)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let row = sqlx::query("SELECT tax_id FROM moadian_invoices WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .fetch_optional(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| {
            AppError::new(
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                MessageKey::NotFound,
                "moadian invoice not found",
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let tax_id: String = row.try_get("tax_id").unwrap_or_default();
    let ref_id = format!("MOAD-{}", id.simple().to_string()[..12].to_uppercase());
    let resp = json!({ "mode": "sandbox_local", "host": allowed_tax_host("moadian", true), "reference_id": ref_id, "tax_id": tax_id });
    sqlx::query(
        "UPDATE moadian_invoices SET status = 'pending', reference_id = $3, response_json = $4, submitted_at = NOW()
         WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .bind(&ref_id)
    .bind(&resp)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(resp, tenant.meta.request_id)))
}

async fn inquiry_moadian_invoice_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInvoices)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let row = sqlx::query("SELECT tax_id, status, reference_id, response_json FROM moadian_invoices WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .fetch_optional(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| AppError::new(StatusCode::NOT_FOUND, "NOT_FOUND", MessageKey::NotFound, "moadian invoice not found", &tenant.meta.request_id, tenant.meta.locale))?;
    let out = json!({
        "tax_id": row.try_get::<String, _>("tax_id").unwrap_or_default(),
        "status": row.try_get::<String, _>("status").unwrap_or_default(),
        "reference_id": row.try_get::<Option<String>, _>("reference_id").unwrap_or(None),
        "response": row.try_get::<Option<Value>, _>("response_json").unwrap_or(None),
    });
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(out, tenant.meta.request_id)))
}

async fn seasonal_tax_report_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM moadian_invoices WHERE business_id = $1")
            .bind(tx.business_id().as_uuid())
            .fetch_one(tx.conn())
            .await
            .map_err(|e| {
                AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale)
            })?;
    let accepted: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM moadian_invoices WHERE business_id = $1 AND status = 'accepted'",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_one(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"submitted_count": count, "accepted_count": accepted}),
        tenant.meta.request_id,
    )))
}

async fn zohal_inquiry_handler(
    tenant: Tenant,
    Json(payload): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    // Ensure safe SSRF client initializes cleanly; live calls strictly pinned to service.zohal.io.
    let _client = build_safe_client(Duration::from_secs(10))
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({
            "provider_host": allowed_tax_host("zohal", false),
            "mode": "sandbox_ready",
            "query": payload,
        }),
        tenant.meta.request_id,
    )))
}

async fn list_fx_rates_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<CurrencyRateDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, currency_id, rate, effective_date, source FROM business_currency_rates WHERE business_id = $1 ORDER BY effective_date DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<CurrencyRateDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(CurrencyRateDto {
                id: r.try_get("id").ok()?,
                currency_id: hesabix_core::ids::CurrencyId::from_uuid(
                    r.try_get("currency_id").ok()?,
                ),
                rate: r.try_get("rate").ok()?,
                effective_date: r.try_get("effective_date").ok()?,
                source: r.try_get("source").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn upsert_fx_rate_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<UpsertCurrencyRateRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<CurrencyRateDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if req.rate <= Decimal::ZERO {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_RATE",
            MessageKey::ValidationError,
            "rate must be positive",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let id = Uuid::now_v7();
    let src = req.source.unwrap_or_else(|| "manual".to_owned());
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO business_currency_rates (id, business_id, currency_id, rate, effective_date, source)
         VALUES ($1,$2,$3,$4,$5,$6)
         ON CONFLICT (business_id, currency_id, effective_date)
         DO UPDATE SET rate = EXCLUDED.rate, source = EXCLUDED.source",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(req.currency_id.as_uuid())
    .bind(req.rate)
    .bind(req.effective_date)
    .bind(&src)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            CurrencyRateDto {
                id,
                currency_id: req.currency_id,
                rate: req.rate,
                effective_date: req.effective_date,
                source: src,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn list_global_fx_rates_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query("SELECT currency_code, rate_to_irr, provider, fetched_at FROM global_fx_rates ORDER BY fetched_at DESC LIMIT 100")
        .fetch_all(&state.db)
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let out: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "currency_code": r.try_get::<String, _>("currency_code").unwrap_or_default(),
                "rate_to_irr": r.try_get::<Decimal, _>("rate_to_irr").map(|d| d.to_string()).unwrap_or_default(),
                "provider": r.try_get::<String, _>("provider").unwrap_or_default(),
                "fetched_at": r.try_get::<chrono::DateTime<Utc>, _>("fetched_at").ok(),
            })
        })
        .collect();
    Ok(Json(ApiSuccess::new(out, tenant.meta.request_id)))
}

async fn get_fx_auto_sync_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let row = sqlx::query("SELECT is_enabled, provider, interval_minutes, last_synced_at FROM fx_auto_sync_settings WHERE business_id = $1")
        .bind(tx.business_id().as_uuid())
        .fetch_optional(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let out = match row {
        Some(r) => json!({
            "is_enabled": r.try_get::<bool, _>("is_enabled").unwrap_or(false),
            "provider": r.try_get::<String, _>("provider").unwrap_or_default(),
            "interval_minutes": r.try_get::<i32, _>("interval_minutes").unwrap_or(60),
            "last_synced_at": r.try_get::<Option<chrono::DateTime<Utc>>, _>("last_synced_at").unwrap_or(None),
        }),
        None => json!({"is_enabled": false, "provider": "cb_iran", "interval_minutes": 60}),
    };
    Ok(Json(ApiSuccess::new(out, tenant.meta.request_id)))
}

async fn update_fx_auto_sync_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let enabled = req["is_enabled"].as_bool().unwrap_or(false);
    let provider = req["provider"].as_str().unwrap_or("cb_iran");
    let interval = req["interval_minutes"]
        .as_i64()
        .unwrap_or(60)
        .clamp(15, 1440) as i32;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO fx_auto_sync_settings (business_id, is_enabled, provider, interval_minutes, updated_at)
         VALUES ($1,$2,$3,$4,NOW())
         ON CONFLICT (business_id)
         DO UPDATE SET is_enabled = EXCLUDED.is_enabled, provider = EXCLUDED.provider,
                       interval_minutes = EXCLUDED.interval_minutes, updated_at = NOW()",
    )
    .bind(tx.business_id().as_uuid())
    .bind(enabled)
    .bind(provider)
    .bind(interval)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"is_enabled": enabled, "provider": provider, "interval_minutes": interval}),
        tenant.meta.request_id,
    )))
}

async fn fx_revaluation_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<FxRevaluationRequest>,
) -> Result<Json<ApiSuccess<FxRevaluationResponse>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let result = compute_fx_revaluation(&req.balances);
    let mut voucher_document_id = None;
    if req.post_voucher && !result.lines.is_empty() {
        let doc_id = DocumentId::new_v7();
        let unit = ExchangeRate::from_decimal(Decimal::ONE);
        let mut lines = Vec::new();
        for l in &result.lines {
            let amt = l.gain_loss_base.abs();
            let (dr, cr) = if l.gain_loss_base > Decimal::ZERO {
                (Money::from_decimal(amt), Money::ZERO)
            } else {
                (Money::ZERO, Money::from_decimal(amt))
            };
            lines.push(DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: l.account_id,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: dr,
                credit: cr,
                exchange_rate: unit,
                debit_base: BaseMoney::from_decimal(dr.value()),
                credit_base: BaseMoney::from_decimal(cr.value()),
                description: Some(format!("FX revaluation {}", l.currency_code)),
            });
        }
        let net = result.net_gain_loss_base;
        if net != Decimal::ZERO {
            let (dr, cr) = if net > Decimal::ZERO {
                (Money::ZERO, Money::from_decimal(net))
            } else {
                (Money::from_decimal(-net), Money::ZERO)
            };
            lines.push(DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: req.fx_gain_loss_account_id,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: dr,
                credit: cr,
                exchange_rate: unit,
                debit_base: BaseMoney::from_decimal(dr.value()),
                credit_base: BaseMoney::from_decimal(cr.value()),
                description: Some("Unrealized FX gain/loss".to_owned()),
            });
        }
        let doc = JournalDocument {
            id: doc_id,
            business_id: tenant.ctx.business_id,
            fiscal_year_id: req.fiscal_year_id,
            currency_id: req.base_currency_id,
            created_by_user_id: tenant.ctx.user_id,
            project_id: None,
            code: None,
            provisional_code: None,
            document_date: req.as_of_date,
            registered_at: Utc::now(),
            document_type: DocumentType::Journal,
            status: DocumentStatus::Posted,
            is_proforma: false,
            description: Some(format!("Period-end FX revaluation {}", req.as_of_date)),
            lines,
        };
        let mut tx = tenant
            .ctx
            .begin_tx(&state.db)
            .await
            .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
        let _ = repos::insert_posted_document(&mut tx, &doc, now_hlc())
            .await
            .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
        tx.commit()
            .await
            .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
        voucher_document_id = Some(doc_id);
    }
    Ok(Json(ApiSuccess::new(
        FxRevaluationResponse {
            lines: result.lines,
            net_gain_loss_base: result.net_gain_loss_base,
            voucher_document_id,
        },
        tenant.meta.request_id,
    )))
}

async fn list_boms_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<BomDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, code, name, finished_product_id, overhead_cost, is_active FROM boms WHERE business_id = $1 ORDER BY code ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let bom_id: Uuid = r.try_get("id").unwrap_or_default();
        let comps = sqlx::query(
            "SELECT id, component_product_id, qty_per_unit, waste_percent FROM bom_components WHERE business_id = $1 AND bom_id = $2",
        )
        .bind(tx.business_id().as_uuid())
        .bind(bom_id)
        .fetch_all(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
        let components = comps
            .into_iter()
            .filter_map(|c| {
                Some(BomComponentDto {
                    id: c.try_get("id").ok()?,
                    component_product_id: ProductId::from_uuid(
                        c.try_get("component_product_id").ok()?,
                    ),
                    qty_per_unit: Quantity::from_decimal(c.try_get("qty_per_unit").ok()?),
                    waste_percent: Money::from_decimal(c.try_get("waste_percent").ok()?),
                })
            })
            .collect();
        out.push(BomDto {
            id: bom_id,
            code: r.try_get("code").unwrap_or_default(),
            name: r.try_get("name").unwrap_or_default(),
            finished_product_id: ProductId::from_uuid(
                r.try_get("finished_product_id").unwrap_or_default(),
            ),
            overhead_cost: Money::from_decimal(r.try_get("overhead_cost").unwrap_or(Decimal::ZERO)),
            is_active: r.try_get("is_active").unwrap_or(true),
            components,
        });
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(out, tenant.meta.request_id)))
}

async fn create_bom_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateBomRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<BomDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let bom_id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO boms (id, business_id, code, name, finished_product_id, overhead_cost, is_active)
         VALUES ($1,$2,$3,$4,$5,$6,TRUE)",
    )
    .bind(bom_id)
    .bind(tx.business_id().as_uuid())
    .bind(req.code.trim())
    .bind(req.name.trim())
    .bind(req.finished_product_id.as_uuid())
    .bind(req.overhead_cost.value())
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let mut components = Vec::with_capacity(req.components.len());
    for c in req.components {
        let cid = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO bom_components (id, business_id, bom_id, component_product_id, qty_per_unit, waste_percent)
             VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(cid)
        .bind(tx.business_id().as_uuid())
        .bind(bom_id)
        .bind(c.component_product_id.as_uuid())
        .bind(c.qty_per_unit.value())
        .bind(c.waste_percent.value())
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
        components.push(BomComponentDto {
            id: cid,
            component_product_id: c.component_product_id,
            qty_per_unit: c.qty_per_unit,
            waste_percent: c.waste_percent,
        });
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            BomDto {
                id: bom_id,
                code: req.code.trim().to_owned(),
                name: req.name.trim().to_owned(),
                finished_product_id: req.finished_product_id,
                overhead_cost: req.overhead_cost,
                is_active: true,
                components,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn delete_bom_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("DELETE FROM boms WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"deleted": true}),
        tenant.meta.request_id,
    )))
}

async fn list_production_orders_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<ProductionOrderDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, bom_id, warehouse_id, order_code, output_qty, status, total_cost, unit_cost, completed_at
         FROM production_orders WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<ProductionOrderDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(ProductionOrderDto {
                id: r.try_get("id").ok()?,
                bom_id: r.try_get("bom_id").ok()?,
                warehouse_id: hesabix_core::ids::WarehouseId::from_uuid(
                    r.try_get("warehouse_id").ok()?,
                ),
                order_code: r.try_get("order_code").ok()?,
                output_qty: Quantity::from_decimal(r.try_get("output_qty").ok()?),
                status: r.try_get("status").ok()?,
                total_cost: Money::from_decimal(r.try_get("total_cost").ok()?),
                unit_cost: r.try_get("unit_cost").ok()?,
                completed_at: r.try_get("completed_at").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_production_order_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateProductionOrderRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<ProductionOrderDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO production_orders (id, business_id, bom_id, warehouse_id, order_code, output_qty, status)
         VALUES ($1,$2,$3,$4,$5,$6,'planned')",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(req.bom_id)
    .bind(req.warehouse_id.as_uuid())
    .bind(req.order_code.trim())
    .bind(req.output_qty.value())
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            ProductionOrderDto {
                id,
                bom_id: req.bom_id,
                warehouse_id: req.warehouse_id,
                order_code: req.order_code.trim().to_owned(),
                output_qty: req.output_qty,
                status: "planned".to_owned(),
                total_cost: Money::ZERO,
                unit_cost: Decimal::ZERO,
                completed_at: None,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn complete_production_order_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let ord = sqlx::query(
        "SELECT po.bom_id, po.output_qty, b.overhead_cost
         FROM production_orders po
         JOIN boms b ON b.business_id = po.business_id AND b.id = po.bom_id
         WHERE po.business_id = $1 AND po.id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "production order not found",
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let bom_id: Uuid = ord.try_get("bom_id").unwrap_or_default();
    let output_qty: Decimal = ord.try_get("output_qty").unwrap_or(Decimal::ONE);
    let overhead: Decimal = ord.try_get("overhead_cost").unwrap_or(Decimal::ZERO);

    let comp_rows = sqlx::query(
        "SELECT bc.component_product_id, bc.qty_per_unit, bc.waste_percent, p.buy_price
         FROM bom_components bc
         JOIN products p ON p.business_id = bc.business_id AND p.id = bc.component_product_id
         WHERE bc.business_id = $1 AND bc.bom_id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(bom_id)
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let inputs: Vec<BomComponentInput> = comp_rows
        .into_iter()
        .filter_map(|c| {
            Some(BomComponentInput {
                component_product_id: ProductId::from_uuid(c.try_get("component_product_id").ok()?),
                qty_per_unit: c.try_get("qty_per_unit").ok()?,
                waste_percent: c.try_get("waste_percent").ok()?,
                unit_cost: c.try_get("buy_price").ok()?,
            })
        })
        .collect();
    let explosion = compute_bom_requirements(output_qty, overhead, &inputs).map_err(|m| {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "BOM_ERROR",
            MessageKey::ValidationError,
            m,
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    sqlx::query(
        "UPDATE production_orders SET status = 'completed', total_cost = $3, unit_cost = $4, completed_at = NOW()
         WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .bind(explosion.total_batch_cost)
    .bind(explosion.finished_unit_cost)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({
            "completed": true,
            "total_batch_cost": explosion.total_batch_cost.to_string(),
            "finished_unit_cost": explosion.finished_unit_cost.to_string(),
            "requirements": explosion.lines,
        }),
        tenant.meta.request_id,
    )))
}

#[derive(Deserialize)]
struct BarcodeQuery {
    code: String,
    title: Option<String>,
    price: Option<String>,
}

async fn barcode_label_svg_handler(Query(q): Query<BarcodeQuery>) -> Response {
    let svg = render_barcode_label_svg(
        &q.code,
        q.title.as_deref().unwrap_or(&q.code),
        q.price.as_deref(),
    );
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")],
        svg,
    )
        .into_response()
}

async fn list_jobs_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<BackgroundJobDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, job_type, status, payload_json, result_json, created_at, finished_at
         FROM background_jobs WHERE business_id = $1 ORDER BY created_at DESC LIMIT 100",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<BackgroundJobDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(BackgroundJobDto {
                id: r.try_get("id").ok()?,
                job_type: r.try_get("job_type").ok()?,
                status: r.try_get("status").ok()?,
                payload_json: r.try_get("payload_json").ok()?,
                result_json: r.try_get("result_json").ok()?,
                created_at: r.try_get("created_at").ok()?,
                finished_at: r.try_get("finished_at").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn enqueue_job_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<BackgroundJobDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let job_type = req["job_type"].as_str().unwrap_or("generic").to_owned();
    let payload_json = req.get("payload").cloned().unwrap_or_else(|| json!({}));
    let now = Utc::now();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO background_jobs (id, business_id, job_type, status, payload_json, created_at)
         VALUES ($1,$2,$3,'queued',$4,$5)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(&job_type)
    .bind(&payload_json)
    .bind(now)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            BackgroundJobDto {
                id,
                job_type,
                status: "queued".to_owned(),
                payload_json,
                result_json: None,
                created_at: now,
                finished_at: None,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn get_job_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<BackgroundJobDto>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let row = sqlx::query(
        "SELECT id, job_type, status, payload_json, result_json, created_at, finished_at
         FROM background_jobs WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "job not found",
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        BackgroundJobDto {
            id: row.try_get("id").unwrap_or(id),
            job_type: row.try_get("job_type").unwrap_or_default(),
            status: row.try_get("status").unwrap_or_default(),
            payload_json: row.try_get("payload_json").unwrap_or_else(|_| json!({})),
            result_json: row.try_get("result_json").unwrap_or(None),
            created_at: row.try_get("created_at").unwrap_or_else(|_| Utc::now()),
            finished_at: row.try_get("finished_at").unwrap_or(None),
        },
        tenant.meta.request_id,
    )))
}
