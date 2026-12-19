//! Wave 4 Axum handlers: CRM, Customer Club, Warranty, Distribution, Repair Shop,
//! Procurement, Fixed Assets (depreciation), Work Centers, Iranian Payroll,
//! Classified Office Automation (`allow_sink` R-14 gate), and Marketplace (`0013`).

use crate::error::AppError;
use crate::extractors::Tenant;
use crate::payments::{generate_callback_token, sha256_hex};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use hesabix_core::depreciation::{DepreciationMethod, compute_monthly_depreciation};
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{DocumentId, DocumentLineId, PersonId, ProductId};
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, ExchangeRate, Money};
use hesabix_core::payroll::{PayrollInput, calculate_iranian_payroll};
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::repos;
use hesabix_db_pg::sqlx::{self, Row};
use hesabix_plugin_sdk::{ClassificationLevel, DataSink, allow_sink};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::i18n::MessageKey;
use hesabix_proto::wave4::{
    CreateCrmLeadRequest, CreateFixedAssetRequest, CreateOaLetterRequest,
    CreatePayrollEmployeeRequest, CreatePayrollRunRequest, CrmLeadDto, DistributionVisitDto,
    ExportOaLetterRequest, FixedAssetDto, OaLetterDto, PayrollEmployeeDto, PayrollRunDto,
    PostPayrollRunRequest, WarrantyDto,
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;

fn now_hlc() -> Hlc {
    let ms = u64::try_from(Utc::now().timestamp_millis().max(0)).unwrap_or(0);
    Hlc::new(ms, 0, 0)
}

fn parse_classification(s: &str) -> ClassificationLevel {
    match s.trim().to_ascii_lowercase().as_str() {
        "public" => ClassificationLevel::Public,
        "confidential" => ClassificationLevel::Confidential,
        "secret" => ClassificationLevel::Secret,
        _ => ClassificationLevel::Internal,
    }
}

fn parse_sink(s: &str) -> DataSink {
    match s.trim().to_ascii_lowercase().as_str() {
        "email" => DataSink::Email,
        "ece_export" => DataSink::EceExport,
        "ai_mcp_summary" => DataSink::AiMcpSummary,
        "webhook" => DataSink::Webhook,
        "search_index" => DataSink::SearchIndex,
        _ => DataSink::UiList,
    }
}

/// Builds the Wave 4 sub-router mounted under `/api/v2`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/crm/leads",
            get(list_crm_leads_handler).post(create_crm_lead_handler),
        )
        .route(
            "/crm/activities",
            get(list_crm_activities_handler).post(create_crm_activity_handler),
        )
        .route(
            "/crm/pipelines",
            get(list_crm_pipelines_handler).post(create_crm_pipeline_handler),
        )
        .route(
            "/crm/deals",
            get(list_crm_deals_handler).post(create_crm_deal_handler),
        )
        .route(
            "/customer-club/tiers",
            get(list_club_tiers_handler).post(create_club_tier_handler),
        )
        .route(
            "/customer-club/points",
            get(list_club_points_handler).post(add_club_points_handler),
        )
        .route(
            "/warranties",
            get(list_warranties_handler).post(create_warranty_handler),
        )
        .route(
            "/distribution/routes",
            get(list_dist_routes_handler).post(create_dist_route_handler),
        )
        .route(
            "/distribution/visits",
            get(list_dist_visits_handler).post(create_dist_visit_handler),
        )
        .route(
            "/repair-shop/tickets",
            get(list_repair_tickets_handler).post(create_repair_ticket_handler),
        )
        .route(
            "/procurement/rfqs",
            get(list_rfqs_handler).post(create_rfq_handler),
        )
        .route(
            "/procurement/orders",
            get(list_po_handler).post(create_po_handler),
        )
        .route("/public/procurement/{token}", get(public_rfq_handler))
        .route(
            "/fixed-assets",
            get(list_fixed_assets_handler).post(create_fixed_asset_handler),
        )
        .route(
            "/fixed-assets/{id}/depreciate",
            post(depreciate_fixed_asset_handler),
        )
        .route(
            "/production/work-centers",
            get(list_work_centers_handler).post(create_work_center_handler),
        )
        .route(
            "/production/routings",
            get(list_routings_handler).post(create_routing_handler),
        )
        .route(
            "/payroll/employees",
            get(list_employees_handler).post(create_employee_handler),
        )
        .route(
            "/payroll/runs",
            get(list_payroll_runs_handler).post(create_payroll_run_handler),
        )
        .route("/payroll/runs/{id}/post", post(post_payroll_run_handler))
        .route(
            "/oa/letters",
            get(list_oa_letters_handler).post(create_oa_letter_handler),
        )
        .route("/oa/letters/{id}/route", post(route_oa_letter_handler))
        .route("/oa/letters/{id}/export", post(export_oa_letter_handler))
        .route(
            "/marketplace/listings",
            get(list_marketplace_listings_handler),
        )
        .route(
            "/marketplace/install/{slug}",
            post(install_marketplace_handler),
        )
}

async fn list_crm_leads_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<CrmLeadDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadPersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, full_name, phone, email, source, stage, estimated_value, notes, created_at FROM crm_leads WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<CrmLeadDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(CrmLeadDto {
                id: r.try_get("id").ok()?,
                full_name: r.try_get("full_name").ok()?,
                phone: r.try_get("phone").ok()?,
                email: r.try_get("email").ok()?,
                source: r.try_get("source").ok()?,
                stage: r.try_get("stage").ok()?,
                estimated_value: Money::from_decimal(r.try_get("estimated_value").ok()?),
                notes: r.try_get("notes").ok()?,
                created_at: r.try_get("created_at").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_crm_lead_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateCrmLeadRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<CrmLeadDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WritePersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let stage = req.stage.unwrap_or_else(|| "new".to_owned());
    let est = req.estimated_value.unwrap_or(Money::ZERO);
    let now = Utc::now();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO crm_leads (id, business_id, full_name, phone, email, source, stage, estimated_value, notes, created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req.full_name.trim()).bind(req.phone.as_deref()).bind(req.email.as_deref())
        .bind(req.source.as_deref()).bind(&stage).bind(est.value()).bind(req.notes.as_deref()).bind(now)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            CrmLeadDto {
                id,
                full_name: req.full_name,
                phone: req.phone,
                email: req.email,
                source: req.source,
                stage,
                estimated_value: est,
                notes: req.notes,
                created_at: now,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn list_crm_activities_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, lead_id, person_id, activity_type, summary, created_at FROM crm_activities WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "activity_type": r.try_get::<String,_>("activity_type").unwrap_or_default(), "summary": r.try_get::<String,_>("summary").unwrap_or_default()})).collect(), tenant.meta.request_id)))
}

async fn create_crm_activity_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO crm_activities (id, business_id, activity_type, summary) VALUES ($1,$2,$3,$4)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(req["activity_type"].as_str().unwrap_or("call"))
    .bind(req["summary"].as_str().unwrap_or(""))
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(json!({"id": id}), tenant.meta.request_id)),
    ))
}

async fn list_crm_pipelines_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, name, stages FROM crm_pipelines WHERE business_id = $1")
        .bind(tx.business_id().as_uuid())
        .fetch_all(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "name": r.try_get::<String,_>("name").unwrap_or_default(), "stages": r.try_get::<Value,_>("stages").unwrap_or_else(|_| json!([]))})).collect(), tenant.meta.request_id)))
}

async fn create_crm_pipeline_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO crm_pipelines (id, business_id, name, stages) VALUES ($1,$2,$3,$4)")
        .bind(id)
        .bind(tx.business_id().as_uuid())
        .bind(req["name"].as_str().unwrap_or("Default"))
        .bind(
            req.get("stages")
                .cloned()
                .unwrap_or_else(|| json!(["lead", "qualified", "proposal", "won", "lost"])),
        )
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(json!({"id": id}), tenant.meta.request_id)),
    ))
}

async fn list_crm_deals_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, title, stage, amount FROM crm_deals WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "title": r.try_get::<String,_>("title").unwrap_or_default(), "stage": r.try_get::<String,_>("stage").unwrap_or_default(), "amount": r.try_get::<Decimal,_>("amount").map(|d| d.to_string()).unwrap_or_default()})).collect(), tenant.meta.request_id)))
}

async fn create_crm_deal_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let pipeline_id = req["pipeline_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| {
            AppError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_PIPELINE",
                MessageKey::ValidationError,
                "valid pipeline_id required",
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO crm_deals (id, business_id, pipeline_id, title, stage) VALUES ($1,$2,$3,$4,$5)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(pipeline_id).bind(req["title"].as_str().unwrap_or("Deal")).bind(req["stage"].as_str().unwrap_or("lead"))
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(json!({"id": id}), tenant.meta.request_id)),
    ))
}

async fn list_club_tiers_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, name, min_points, discount_percent FROM customer_club_tiers WHERE business_id = $1 ORDER BY min_points ASC")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "name": r.try_get::<String,_>("name").unwrap_or_default(), "min_points": r.try_get::<i64,_>("min_points").unwrap_or(0)})).collect(), tenant.meta.request_id)))
}

async fn create_club_tier_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO customer_club_tiers (id, business_id, name, min_points) VALUES ($1,$2,$3,$4)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(req["name"].as_str().unwrap_or("Tier"))
    .bind(req["min_points"].as_i64().unwrap_or(0))
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(json!({"id": id}), tenant.meta.request_id)),
    ))
}

async fn list_club_points_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, person_id, points_delta, reason, created_at FROM customer_club_points WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "points_delta": r.try_get::<i64,_>("points_delta").unwrap_or(0), "reason": r.try_get::<String,_>("reason").unwrap_or_default()})).collect(), tenant.meta.request_id)))
}

async fn add_club_points_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let person_id = req["person_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| {
            AppError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_PERSON",
                MessageKey::ValidationError,
                "valid person_id required",
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO customer_club_points (id, business_id, person_id, points_delta, reason) VALUES ($1,$2,$3,$4,$5)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(person_id).bind(req["points_delta"].as_i64().unwrap_or(0)).bind(req["reason"].as_str().unwrap_or("loyalty"))
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(json!({"id": id}), tenant.meta.request_id)),
    ))
}

async fn list_warranties_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<WarrantyDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, product_id, person_id, serial_number, starts_on, expires_on, status FROM warranties WHERE business_id = $1 ORDER BY expires_on DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<WarrantyDto> = rows
        .into_iter()
        .filter_map(|r| {
            let p: Option<Uuid> = r.try_get("person_id").ok()?;
            Some(WarrantyDto {
                id: r.try_get("id").ok()?,
                product_id: ProductId::from_uuid(r.try_get("product_id").ok()?),
                person_id: p.map(PersonId::from_uuid),
                serial_number: r.try_get("serial_number").ok()?,
                starts_on: r.try_get("starts_on").ok()?,
                expires_on: r.try_get("expires_on").ok()?,
                status: r.try_get("status").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_warranty_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<WarrantyDto>,
) -> Result<(StatusCode, Json<ApiSuccess<WarrantyDto>>), AppError> {
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO warranties (id, business_id, product_id, person_id, serial_number, starts_on, expires_on, status) VALUES ($1,$2,$3,$4,$5,$6,$7,'active')")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req.product_id.as_uuid()).bind(req.person_id.map(|p| p.as_uuid())).bind(req.serial_number.trim()).bind(req.starts_on).bind(req.expires_on)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            WarrantyDto {
                id,
                status: "active".to_owned(),
                ..req
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn list_dist_routes_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, code, name, region FROM distribution_routes WHERE business_id = $1 ORDER BY code ASC")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "code": r.try_get::<String,_>("code").unwrap_or_default(), "name": r.try_get::<String,_>("name").unwrap_or_default(), "region": r.try_get::<Option<String>,_>("region").unwrap_or(None)})).collect(), tenant.meta.request_id)))
}

async fn create_dist_route_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO distribution_routes (id, business_id, code, name, region) VALUES ($1,$2,$3,$4,$5)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req["code"].as_str().unwrap_or("R1")).bind(req["name"].as_str().unwrap_or("Route")).bind(req["region"].as_str())
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(json!({"id": id}), tenant.meta.request_id)),
    ))
}

async fn list_dist_visits_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<DistributionVisitDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, route_id, person_id, outcome, notes, visited_at FROM distribution_visits WHERE business_id = $1 ORDER BY visited_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<DistributionVisitDto> = rows
        .into_iter()
        .filter_map(|r| {
            let p: Option<Uuid> = r.try_get("person_id").ok()?;
            Some(DistributionVisitDto {
                id: r.try_get("id").ok()?,
                route_id: r.try_get("route_id").ok()?,
                person_id: p.map(PersonId::from_uuid),
                outcome: r.try_get("outcome").ok()?,
                notes: r.try_get("notes").ok()?,
                visited_at: r.try_get("visited_at").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_dist_visit_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<DistributionVisitDto>,
) -> Result<(StatusCode, Json<ApiSuccess<DistributionVisitDto>>), AppError> {
    let id = Uuid::now_v7();
    let now = Utc::now();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO distribution_visits (id, business_id, route_id, person_id, visited_at, outcome, notes) VALUES ($1,$2,$3,$4,$5,$6,$7)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req.route_id).bind(req.person_id.map(|p| p.as_uuid())).bind(now).bind(req.outcome.trim()).bind(req.notes.as_deref())
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            DistributionVisitDto {
                id,
                visited_at: now,
                ..req
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn list_repair_tickets_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, device_name, issue_description, status FROM repair_tickets WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "device_name": r.try_get::<String,_>("device_name").unwrap_or_default(), "status": r.try_get::<String,_>("status").unwrap_or_default()})).collect(), tenant.meta.request_id)))
}

async fn create_repair_ticket_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO repair_tickets (id, business_id, device_name, issue_description) VALUES ($1,$2,$3,$4)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req["device_name"].as_str().unwrap_or("Device")).bind(req["issue_description"].as_str().unwrap_or(""))
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "status": "received"}),
            tenant.meta.request_id,
        )),
    ))
}

async fn list_rfqs_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, title, status, deadline FROM procurement_rfqs WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "title": r.try_get::<String,_>("title").unwrap_or_default(), "status": r.try_get::<String,_>("status").unwrap_or_default()})).collect(), tenant.meta.request_id)))
}

async fn create_rfq_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let (raw_token, hash) = generate_callback_token();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO procurement_rfqs (id, business_id, title, public_token_sha256, items_json) VALUES ($1,$2,$3,$4,$5)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req["title"].as_str().unwrap_or("RFQ")).bind(&hash).bind(req.get("items").cloned().unwrap_or_else(|| json!([])))
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO public_token_routes (route_kind, lookup_key, business_id, target_id) VALUES ('rfq',$1,$2,$3)")
        .bind(&hash).bind(tx.business_id().as_uuid()).bind(id)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "public_token": raw_token}),
            tenant.meta.request_id,
        )),
    ))
}

async fn public_rfq_handler(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let hash = sha256_hex(token.trim());
    let biz_id: Uuid = sqlx::query_scalar(
        "SELECT business_id FROM public_token_routes WHERE route_kind = 'rfq' AND lookup_key = $1",
    )
    .bind(&hash)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| AppError::from_db(e.into(), "pub-rfq", hesabix_proto::i18n::Locale::Fa))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "rfq not found",
            "pub-rfq",
            hesabix_proto::i18n::Locale::Fa,
        )
    })?;
    let mut tx =
        hesabix_db_pg::TenantTx::begin(&state.db, hesabix_core::ids::BusinessId::from_uuid(biz_id))
            .await
            .map_err(|e| AppError::from_db(e, "pub-rfq", hesabix_proto::i18n::Locale::Fa))?;
    let row = sqlx::query("SELECT id, title, items_json, status FROM procurement_rfqs WHERE business_id = $1 AND public_token_sha256 = $2")
        .bind(biz_id).bind(&hash).fetch_optional(tx.conn()).await
        .map_err(|e| AppError::from_db(e.into(), "pub-rfq", hesabix_proto::i18n::Locale::Fa))?
        .ok_or_else(|| AppError::new(StatusCode::NOT_FOUND, "NOT_FOUND", MessageKey::NotFound, "rfq not found", "pub-rfq", hesabix_proto::i18n::Locale::Fa))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, "pub-rfq", hesabix_proto::i18n::Locale::Fa))?;
    Ok(Json(ApiSuccess::new(
        json!({"id": row.try_get::<Uuid,_>("id").ok(), "title": row.try_get::<String,_>("title").unwrap_or_default(), "items": row.try_get::<Value,_>("items_json").unwrap_or_else(|_| json!([]))}),
        "pub-rfq".to_owned(),
    )))
}

async fn list_po_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, order_code, total_amount, status FROM procurement_orders WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "order_code": r.try_get::<String,_>("order_code").unwrap_or_default(), "status": r.try_get::<String,_>("status").unwrap_or_default()})).collect(), tenant.meta.request_id)))
}

async fn create_po_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let code = req["order_code"].as_str().unwrap_or("PO-1");
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO procurement_orders (id, business_id, order_code) VALUES ($1,$2,$3)")
        .bind(id)
        .bind(tx.business_id().as_uuid())
        .bind(code)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "order_code": code}),
            tenant.meta.request_id,
        )),
    ))
}

async fn list_fixed_assets_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<FixedAssetDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, code, name, acquisition_date, cost, salvage_value, accumulated_depreciation, method, useful_months, annual_rate_percent FROM fixed_assets WHERE business_id = $1 ORDER BY code ASC")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<FixedAssetDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(FixedAssetDto {
                id: r.try_get("id").ok()?,
                code: r.try_get("code").ok()?,
                name: r.try_get("name").ok()?,
                acquisition_date: r.try_get("acquisition_date").ok()?,
                cost: Money::from_decimal(r.try_get("cost").ok()?),
                salvage_value: Money::from_decimal(r.try_get("salvage_value").ok()?),
                accumulated_depreciation: Money::from_decimal(
                    r.try_get("accumulated_depreciation").ok()?,
                ),
                method: r.try_get("method").ok()?,
                useful_months: r.try_get("useful_months").ok()?,
                annual_rate_percent: Money::from_decimal(r.try_get("annual_rate_percent").ok()?),
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_fixed_asset_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateFixedAssetRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<FixedAssetDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO fixed_assets (id, business_id, code, name, acquisition_date, cost, salvage_value, accumulated_depreciation, method, useful_months, annual_rate_percent) VALUES ($1,$2,$3,$4,$5,$6,$7,0,$8,$9,$10)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req.code.trim()).bind(req.name.trim()).bind(req.acquisition_date)
        .bind(req.cost.value()).bind(req.salvage_value.value()).bind(req.method.trim()).bind(req.useful_months).bind(req.annual_rate_percent.value())
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            FixedAssetDto {
                id,
                code: req.code,
                name: req.name,
                acquisition_date: req.acquisition_date,
                cost: req.cost,
                salvage_value: req.salvage_value,
                accumulated_depreciation: Money::ZERO,
                method: req.method,
                useful_months: req.useful_months,
                annual_rate_percent: req.annual_rate_percent,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn depreciate_fixed_asset_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let r = sqlx::query("SELECT cost, salvage_value, accumulated_depreciation, method, useful_months, annual_rate_percent FROM fixed_assets WHERE business_id = $1 AND id = $2 FOR UPDATE")
        .bind(tx.business_id().as_uuid()).bind(id).fetch_optional(tx.conn()).await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| AppError::new(StatusCode::NOT_FOUND, "NOT_FOUND", MessageKey::NotFound, "fixed asset not found", &tenant.meta.request_id, tenant.meta.locale))?;
    let method = if r.try_get::<String, _>("method").unwrap_or_default() == "declining_balance" {
        DepreciationMethod::DecliningBalance
    } else {
        DepreciationMethod::StraightLine
    };
    let acc: Decimal = r
        .try_get("accumulated_depreciation")
        .unwrap_or(Decimal::ZERO);
    let charge = compute_monthly_depreciation(
        method,
        r.try_get("cost").unwrap_or(Decimal::ZERO),
        r.try_get("salvage_value").unwrap_or(Decimal::ZERO),
        acc,
        u32::try_from(r.try_get::<i32, _>("useful_months").unwrap_or(0).max(0)).unwrap_or(0),
        r.try_get("annual_rate_percent").unwrap_or(Decimal::ZERO),
    );
    sqlx::query(
        "UPDATE fixed_assets SET accumulated_depreciation = $3 WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .bind(acc + charge)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"monthly_charge": charge.to_string(), "accumulated_depreciation": (acc + charge).to_string()}),
        tenant.meta.request_id,
    )))
}

async fn list_work_centers_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, code, name, hourly_cost FROM work_centers WHERE business_id = $1 ORDER BY code ASC")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "code": r.try_get::<String,_>("code").unwrap_or_default(), "name": r.try_get::<String,_>("name").unwrap_or_default()})).collect(), tenant.meta.request_id)))
}

async fn create_work_center_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO work_centers (id, business_id, code, name) VALUES ($1,$2,$3,$4)")
        .bind(id)
        .bind(tx.business_id().as_uuid())
        .bind(req["code"].as_str().unwrap_or("WC1"))
        .bind(req["name"].as_str().unwrap_or("Work Center"))
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(json!({"id": id}), tenant.meta.request_id)),
    ))
}

async fn list_routings_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, bom_id, step_order, operation_name, estimated_minutes FROM production_routings WHERE business_id = $1 ORDER BY step_order ASC")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({"id": r.try_get::<Uuid,_>("id").ok(), "operation_name": r.try_get::<String,_>("operation_name").unwrap_or_default()})).collect(), tenant.meta.request_id)))
}

async fn create_routing_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let bom_id = req["bom_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| {
            AppError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_BOM",
                MessageKey::ValidationError,
                "valid bom_id required",
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO production_routings (id, business_id, bom_id, step_order, operation_name, estimated_minutes) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(bom_id).bind(req["step_order"].as_i64().unwrap_or(1) as i32).bind(req["operation_name"].as_str().unwrap_or("Assemble")).bind(req["estimated_minutes"].as_i64().unwrap_or(30) as i32)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(json!({"id": id}), tenant.meta.request_id)),
    ))
}

async fn list_employees_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<PayrollEmployeeDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, employee_code, full_name, national_id, insurance_number, base_salary_rial, housing_allowance_rial, grocery_allowance_rial, child_allowance_rial, is_active FROM payroll_employees WHERE business_id = $1 ORDER BY employee_code ASC")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<PayrollEmployeeDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(PayrollEmployeeDto {
                id: r.try_get("id").ok()?,
                employee_code: r.try_get("employee_code").ok()?,
                full_name: r.try_get("full_name").ok()?,
                national_id: r.try_get("national_id").ok()?,
                insurance_number: r.try_get("insurance_number").ok()?,
                base_salary_rial: Money::from_decimal(r.try_get("base_salary_rial").ok()?),
                housing_allowance_rial: Money::from_decimal(
                    r.try_get("housing_allowance_rial").ok()?,
                ),
                grocery_allowance_rial: Money::from_decimal(
                    r.try_get("grocery_allowance_rial").ok()?,
                ),
                child_allowance_rial: Money::from_decimal(r.try_get("child_allowance_rial").ok()?),
                is_active: r.try_get("is_active").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_employee_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreatePayrollEmployeeRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<PayrollEmployeeDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO payroll_employees (id, business_id, employee_code, full_name, national_id, insurance_number, base_salary_rial, housing_allowance_rial, grocery_allowance_rial, child_allowance_rial) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req.employee_code.trim()).bind(req.full_name.trim())
        .bind(req.national_id.as_deref()).bind(req.insurance_number.as_deref())
        .bind(req.base_salary_rial.value()).bind(req.housing_allowance_rial.value())
        .bind(req.grocery_allowance_rial.value()).bind(req.child_allowance_rial.value())
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            PayrollEmployeeDto {
                id,
                employee_code: req.employee_code,
                full_name: req.full_name,
                national_id: req.national_id,
                insurance_number: req.insurance_number,
                base_salary_rial: req.base_salary_rial,
                housing_allowance_rial: req.housing_allowance_rial,
                grocery_allowance_rial: req.grocery_allowance_rial,
                child_allowance_rial: req.child_allowance_rial,
                is_active: true,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn list_payroll_runs_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<PayrollRunDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, period_label, total_gross_rial, total_net_rial, total_sso_rial, total_tax_rial, status, voucher_document_id, created_at FROM payroll_runs WHERE business_id = $1 ORDER BY created_at DESC LIMIT 100")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<PayrollRunDto> = rows
        .into_iter()
        .filter_map(|r| {
            let vid: Option<Uuid> = r.try_get("voucher_document_id").ok()?;
            Some(PayrollRunDto {
                id: r.try_get("id").ok()?,
                period_label: r.try_get("period_label").ok()?,
                total_gross_rial: Money::from_decimal(r.try_get("total_gross_rial").ok()?),
                total_net_rial: Money::from_decimal(r.try_get("total_net_rial").ok()?),
                total_sso_rial: Money::from_decimal(r.try_get("total_sso_rial").ok()?),
                total_tax_rial: Money::from_decimal(r.try_get("total_tax_rial").ok()?),
                status: r.try_get("status").ok()?,
                voucher_document_id: vid.map(DocumentId::from_uuid),
                created_at: r.try_get("created_at").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_payroll_run_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreatePayrollRunRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<PayrollRunDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let run_id = Uuid::now_v7();
    let now = Utc::now();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let emps = sqlx::query("SELECT id, base_salary_rial, housing_allowance_rial, grocery_allowance_rial, child_allowance_rial FROM payroll_employees WHERE business_id = $1 AND is_active = TRUE")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let (mut t_gross, mut t_net, mut t_sso, mut t_tax) =
        (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, Decimal::ZERO);
    let mut slips = Vec::new();
    for e in emps {
        let emp_id: Uuid = e.try_get("id").unwrap_or_default();
        let ot = req
            .overtime_by_employee
            .as_ref()
            .and_then(|m| m.get(emp_id.to_string()))
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<Decimal>().ok())
            .unwrap_or(Decimal::ZERO);
        let calc = calculate_iranian_payroll(&PayrollInput {
            base_salary_rial: e.try_get("base_salary_rial").unwrap_or(Decimal::ZERO),
            housing_allowance_rial: e.try_get("housing_allowance_rial").unwrap_or(Decimal::ZERO),
            grocery_allowance_rial: e.try_get("grocery_allowance_rial").unwrap_or(Decimal::ZERO),
            child_allowance_rial: e.try_get("child_allowance_rial").unwrap_or(Decimal::ZERO),
            overtime_rial: ot,
            bonus_rial: Decimal::ZERO,
            other_deductions_rial: Decimal::ZERO,
            monthly_tax_exempt_rial: None,
        });
        t_gross += calc.gross_rial;
        t_net += calc.net_payable_rial;
        t_sso += calc.employee_sso_rial + calc.employer_sso_rial + calc.unemployment_insurance_rial;
        t_tax += calc.income_tax_rial;
        slips.push((emp_id, calc));
    }
    sqlx::query("INSERT INTO payroll_runs (id, business_id, period_label, total_gross_rial, total_net_rial, total_sso_rial, total_tax_rial, status, created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,'draft',$8)")
        .bind(run_id).bind(tx.business_id().as_uuid()).bind(req.period_label.trim()).bind(t_gross).bind(t_net).bind(t_sso).bind(t_tax).bind(now)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    for (emp_id, calc) in slips {
        sqlx::query("INSERT INTO payroll_slips (id, business_id, run_id, employee_id, gross_rial, employee_sso_rial, employer_sso_rial, unemployment_insurance_rial, income_tax_rial, net_payable_rial) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
            .bind(Uuid::now_v7()).bind(tx.business_id().as_uuid()).bind(run_id).bind(emp_id)
            .bind(calc.gross_rial).bind(calc.employee_sso_rial).bind(calc.employer_sso_rial)
            .bind(calc.unemployment_insurance_rial).bind(calc.income_tax_rial).bind(calc.net_payable_rial)
            .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            PayrollRunDto {
                id: run_id,
                period_label: req.period_label,
                total_gross_rial: Money::from_decimal(t_gross),
                total_net_rial: Money::from_decimal(t_net),
                total_sso_rial: Money::from_decimal(t_sso),
                total_tax_rial: Money::from_decimal(t_tax),
                status: "draft".to_owned(),
                voucher_document_id: None,
                created_at: now,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn post_payroll_run_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(run_id): Path<Uuid>,
    Json(req): Json<PostPayrollRunRequest>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let r = sqlx::query("SELECT period_label, total_net_rial, total_sso_rial, total_tax_rial, status FROM payroll_runs WHERE business_id = $1 AND id = $2 FOR UPDATE")
        .bind(tx.business_id().as_uuid()).bind(run_id).fetch_optional(tx.conn()).await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| AppError::new(StatusCode::NOT_FOUND, "NOT_FOUND", MessageKey::NotFound, "payroll run not found", &tenant.meta.request_id, tenant.meta.locale))?;
    if r.try_get::<String, _>("status").unwrap_or_default() == "posted" {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "ALREADY_POSTED",
            MessageKey::Conflict,
            "payroll run already posted",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let net: Decimal = r.try_get("total_net_rial").unwrap_or(Decimal::ZERO);
    let sso: Decimal = r.try_get("total_sso_rial").unwrap_or(Decimal::ZERO);
    let tax: Decimal = r.try_get("total_tax_rial").unwrap_or(Decimal::ZERO);
    let total_cost = net + sso + tax;
    let unit = ExchangeRate::from_decimal(Decimal::ONE);
    let doc_id = DocumentId::new_v7();
    let doc = JournalDocument {
        id: doc_id,
        business_id: tenant.ctx.business_id,
        fiscal_year_id: req.fiscal_year_id,
        currency_id: req.currency_id,
        created_by_user_id: tenant.ctx.user_id,
        project_id: None,
        code: None,
        provisional_code: None,
        document_date: req.posting_date,
        registered_at: Utc::now(),
        document_type: DocumentType::Journal,
        status: DocumentStatus::Posted,
        is_proforma: false,
        description: Some(format!(
            "Payroll {}",
            r.try_get::<String, _>("period_label").unwrap_or_default()
        )),
        lines: vec![
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: req.expense_account_id,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: Money::from_decimal(total_cost),
                credit: Money::ZERO,
                exchange_rate: unit,
                debit_base: BaseMoney::from_decimal(total_cost),
                credit_base: BaseMoney::ZERO,
                description: Some("Total payroll expense".to_owned()),
            },
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: req.salary_payable_account_id,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: Money::ZERO,
                credit: Money::from_decimal(net),
                exchange_rate: unit,
                debit_base: BaseMoney::ZERO,
                credit_base: BaseMoney::from_decimal(net),
                description: Some("Net salaries payable".to_owned()),
            },
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: req.sso_payable_account_id,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: Money::ZERO,
                credit: Money::from_decimal(sso),
                exchange_rate: unit,
                debit_base: BaseMoney::ZERO,
                credit_base: BaseMoney::from_decimal(sso),
                description: Some("SSO payable".to_owned()),
            },
            DocumentLine {
                id: DocumentLineId::new_v7(),
                account_id: req.tax_payable_account_id,
                person_id: None,
                product_id: None,
                bank_account_id: None,
                cash_register_id: None,
                petty_cash_id: None,
                check_id: None,
                quantity: None,
                debit: Money::ZERO,
                credit: Money::from_decimal(tax),
                exchange_rate: unit,
                debit_base: BaseMoney::ZERO,
                credit_base: BaseMoney::from_decimal(tax),
                description: Some("Salary tax payable".to_owned()),
            },
        ],
    };
    let (code, _seq) = repos::insert_posted_document(&mut tx, &doc, now_hlc())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("UPDATE payroll_runs SET status = 'posted', voucher_document_id = $3 WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid()).bind(run_id).bind(doc_id.as_uuid())
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"posted": true, "document_id": doc_id, "code": code}),
        tenant.meta.request_id,
    )))
}

async fn list_oa_letters_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<OaLetterDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, letter_no, subject, body, direction, classification_level, status, created_at FROM oa_letters WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let items: Vec<OaLetterDto> = rows
        .into_iter()
        .filter_map(|r| {
            Some(OaLetterDto {
                id: r.try_get("id").ok()?,
                letter_no: r.try_get("letter_no").ok()?,
                subject: r.try_get("subject").ok()?,
                body: r.try_get("body").ok()?,
                direction: r.try_get("direction").ok()?,
                classification_level: r.try_get("classification_level").ok()?,
                status: r.try_get("status").ok()?,
                created_at: r.try_get("created_at").ok()?,
            })
        })
        .collect();
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_oa_letter_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateOaLetterRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<OaLetterDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let now = Utc::now();
    let level = req.classification_level.trim().to_ascii_lowercase();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO oa_letters (id, business_id, letter_no, subject, body, direction, classification_level, status, created_by_user_id, created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,'draft',$8,$9)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(req.letter_no.trim()).bind(req.subject.trim())
        .bind(&req.body).bind(req.direction.trim()).bind(&level).bind(tenant.ctx.user_id.as_uuid()).bind(now)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            OaLetterDto {
                id,
                letter_no: req.letter_no,
                subject: req.subject,
                body: req.body,
                direction: req.direction,
                classification_level: level,
                status: "draft".to_owned(),
                created_at: now,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn route_oa_letter_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(letter_id): Path<Uuid>,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let to_user = req["to_user_id"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| {
            AppError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_USER",
                MessageKey::ValidationError,
                "valid to_user_id required",
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO oa_letter_routes (id, business_id, letter_id, to_user_id, instruction) VALUES ($1,$2,$3,$4,$5)")
        .bind(Uuid::now_v7()).bind(tx.business_id().as_uuid()).bind(letter_id).bind(to_user).bind(req["instruction"].as_str())
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"routed": true}),
        tenant.meta.request_id,
    )))
}

/// Checks `hesabix_plugin_sdk::classification::allow_sink` before allowing export (`R-14`).
async fn export_oa_letter_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(letter_id): Path<Uuid>,
    Json(req): Json<ExportOaLetterRequest>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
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
        "SELECT subject, classification_level FROM oa_letters WHERE business_id = $1 AND id = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(letter_id)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "oa letter not found",
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let level_s: String = row.try_get("classification_level").unwrap_or_default();
    let level = parse_classification(&level_s);
    let sink = parse_sink(&req.sink);
    if !allow_sink(level, ClassificationLevel::Secret, sink) {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "CLASSIFICATION_BLOCKED",
            MessageKey::Forbidden,
            "confidential/secret records are blocked from external and AI/MCP sinks",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    Ok(Json(ApiSuccess::new(
        json!({"exported": true, "sink": req.sink, "classification": level_s}),
        tenant.meta.request_id,
    )))
}

async fn list_marketplace_listings_handler(
    State(state): State<AppState>,
) -> Json<ApiSuccess<Vec<Value>>> {
    let items: Vec<Value> = state
        .plugin_registry
        .manifests()
        .iter()
        .map(|m| json!({"slug": m.id, "name": m.name, "version": m.version, "offline_capability": m.offline_capability}))
        .collect();
    Json(ApiSuccess::new(items, "marketplace".to_owned()))
}

async fn install_marketplace_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(slug): Path<String>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO marketplace_installs (business_id, listing_slug) VALUES ($1,$2) ON CONFLICT DO NOTHING")
        .bind(tx.business_id().as_uuid()).bind(slug.trim())
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"installed": true, "slug": slug}),
        tenant.meta.request_id,
    )))
}
