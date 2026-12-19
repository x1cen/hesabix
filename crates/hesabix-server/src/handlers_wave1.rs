//! Axum handlers for all 18 Wave-1 completion routers (`0010_wave1_complete.sql`).

use crate::branding::{html_escape, resolve_effective_brand_name};
use crate::error::AppError;
use crate::extractors::{AuthUser, Tenant};
use crate::payments::{generate_callback_token, sha256_hex};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{
    DeviceId, DocumentId, DocumentLineId, PersonGroupId, ProductId, ProjectId, UserId, WarehouseId,
};
use hesabix_core::ledger::{DocumentLine, DocumentStatus, DocumentType, JournalDocument};
use hesabix_core::money::{BaseMoney, ExchangeRate, Money, Quantity};
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::{repos, repos_wave1};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::extended::{
    ActivityLogDto, AddMemberRequest, AddProductBundleItemRequest, BusinessInviteDto,
    BusinessMemberDto, CatalogSpecFieldDto, CodeReservationDto, CreateCatalogSpecFieldRequest,
    CreateCodeReservationRequest, CreateGoodsAdjustmentRequest, CreateInviteRequest,
    CreateInviteResponse, CreateLoanFacilityRequest, CreateProductAttributeRequest,
    CreateProjectRequest, FrequentDescriptionDto, GoodsAdjustmentDto, LoanDetailDto,
    LoanFacilityDto, OpeningBalanceResultDto, PayLoanInstallmentRequest, PostOpeningBalanceRequest,
    PriceListDto, PriceListItemDto, ProductAttributeDto, ProductBundleItemDto, ProductInstanceDto,
    ProductVariantDto, ProfileDashboardDto, ProjectDto, ProjectSummaryDto,
    RenderTemplatePreviewRequest, RenderTemplatePreviewResponse, ReportTemplateDto,
    ResolvedPriceDto, SetPriceListItemsRequest, TablePresetDto, UpdateMemberPermissionsRequest,
    UpdateProjectRequest, UpsertFrequentDescriptionRequest, UpsertPriceListRequest,
    UpsertProductInstanceRequest, UpsertProductVariantRequest, UpsertReportTemplateRequest,
    UpsertTablePresetRequest, UpsertWarehouseLocationRequest, WarehouseLocationDto,
};
use hesabix_proto::i18n::MessageKey;
use rust_decimal::Decimal;
use serde::Deserialize;
use uuid::Uuid;

fn now_hlc() -> Hlc {
    let ms = u64::try_from(Utc::now().timestamp_millis().max(0)).unwrap_or(0);
    Hlc::new(ms, 0, 0)
}

fn bad_req(msg: impl Into<String>, tenant: &Tenant) -> AppError {
    AppError::new(
        StatusCode::BAD_REQUEST,
        "VALIDATION_ERROR",
        MessageKey::ValidationError,
        msg,
        &tenant.meta.request_id,
        tenant.meta.locale,
    )
}

fn not_found(entity: &str, tenant: &Tenant) -> AppError {
    AppError::from_db(
        hesabix_db_pg::DbError::NotFound(format!("{entity} not found")),
        &tenant.meta.request_id,
        tenant.meta.locale,
    )
}

/// Renders a report template with strict HTML escaping for all interpolated variables.
#[must_use]
pub fn render_safe_template_html(
    html_body: &str,
    brand: &str,
    title: &str,
    subtitle: &str,
    date: &str,
) -> String {
    html_body
        .replace("{{brand}}", &html_escape(brand))
        .replace("{{title}}", &html_escape(title))
        .replace("{{subtitle}}", &html_escape(subtitle))
        .replace("{{date}}", &html_escape(date))
}

/// Builds the modular sub-router mounted under `/api/v2`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/settings/table-presets", get(list_table_presets_handler))
        .route(
            "/settings/table-presets/{table_key}",
            put(upsert_table_preset_handler),
        )
        .route("/profile/dashboard", get(profile_dashboard_handler))
        .route(
            "/businesses/members",
            get(list_members_handler).post(add_member_handler),
        )
        .route(
            "/businesses/members/{user_id}",
            put(update_member_handler).delete(remove_member_handler),
        )
        .route(
            "/businesses/invites",
            get(list_invites_handler).post(create_invite_handler),
        )
        .route("/businesses/invites/{id}", delete(delete_invite_handler))
        .route(
            "/businesses/invites/{token}/accept",
            post(accept_invite_handler),
        )
        .route(
            "/projects",
            get(list_projects_handler).post(create_project_handler),
        )
        .route(
            "/projects/{id}",
            put(update_project_handler).delete(delete_project_handler),
        )
        .route("/projects/{id}/summary", get(project_summary_handler))
        .route("/activity-logs", get(list_activity_logs_handler))
        .route("/opening-balances", post(post_opening_balance_handler))
        .route(
            "/report-templates",
            get(list_report_templates_handler).post(upsert_report_template_handler),
        )
        .route(
            "/report-templates/{id}",
            delete(delete_report_template_handler),
        )
        .route(
            "/report-templates/{id}/preview",
            post(preview_report_template_handler),
        )
        .route(
            "/frequent-descriptions",
            get(list_frequent_descriptions_handler).post(create_frequent_description_handler),
        )
        .route(
            "/frequent-descriptions/{id}",
            delete(delete_frequent_description_handler),
        )
        .route(
            "/document-codes/reservations",
            get(list_code_reservations_handler).post(create_code_reservation_handler),
        )
        .route(
            "/document-codes/reservations/{id}",
            delete(delete_code_reservation_handler),
        )
        .route(
            "/catalog/attributes",
            get(list_attributes_handler).post(create_attribute_handler),
        )
        .route("/catalog/attributes/{id}", delete(delete_attribute_handler))
        .route(
            "/catalog/spec-fields",
            get(list_spec_fields_handler).post(create_spec_field_handler),
        )
        .route(
            "/catalog/spec-fields/{id}",
            delete(delete_spec_field_handler),
        )
        .route(
            "/products/{id}/variants",
            get(list_variants_handler).post(create_variant_handler),
        )
        .route("/product-variants/{id}", delete(delete_variant_handler))
        .route(
            "/products/{id}/bundles",
            get(list_bundles_handler).post(add_bundle_handler),
        )
        .route("/product-bundles/{id}", delete(delete_bundle_handler))
        .route(
            "/products/{id}/instances",
            get(list_instances_handler).post(create_instance_handler),
        )
        .route("/product-instances/{id}", put(update_instance_handler))
        .route(
            "/warehouses/{id}/locations",
            get(list_warehouse_locations_handler).post(create_warehouse_location_handler),
        )
        .route(
            "/warehouse-locations/{id}",
            delete(delete_warehouse_location_handler),
        )
        .route(
            "/price-lists",
            get(list_price_lists_handler).post(create_price_list_handler),
        )
        .route("/price-lists/{id}", delete(delete_price_list_handler))
        .route(
            "/price-lists/{id}/items",
            get(list_price_list_items_handler).put(set_price_list_items_handler),
        )
        .route("/price-lists/resolve", get(resolve_price_handler))
        .route(
            "/treasury/loans",
            get(list_loans_handler).post(create_loan_handler),
        )
        .route("/treasury/loans/{id}", get(get_loan_handler))
        .route(
            "/treasury/loans/{id}/installments/{installment_id}/pay",
            post(pay_loan_installment_handler),
        )
        .route(
            "/warehouse/goods-adjustments",
            get(list_goods_adjustments_handler).post(create_goods_adjustment_handler),
        )
}

async fn list_table_presets_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<TablePresetDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_table_presets(&mut tx, tenant.ctx.user_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn upsert_table_preset_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(table_key): Path<String>,
    Json(req): Json<UpsertTablePresetRequest>,
) -> Result<Json<ApiSuccess<TablePresetDto>>, AppError> {
    if table_key.trim().is_empty() || table_key.len() > 128 {
        return Err(bad_req("invalid table_key", &tenant));
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::upsert_table_preset(
        &mut tx,
        tenant.ctx.user_id,
        &table_key,
        &req.settings_json,
        now_hlc(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

async fn profile_dashboard_handler(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<ApiSuccess<ProfileDashboardDto>>, AppError> {
    let dash = repos_wave1::profile_dashboard(&state.db, auth.principal.user_id)
        .await
        .map_err(|e| AppError::from_db(e, &auth.meta.request_id, auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(dash, auth.meta.request_id)))
}

async fn list_members_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<BusinessMemberDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageMembers)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_business_members(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn add_member_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<AddMemberRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<BusinessMemberDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageMembers)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let user = repos::find_user_by_identifier(&state.db, req.identifier.trim())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("user", &tenant))?;
    let perm_set = hesabix_core::rbac::PermissionSet::from_flags(req.permissions.iter().copied());
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    repos::upsert_member_permission(&mut tx, user.id, &perm_set, req.membership_expires_at)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    repos_wave1::record_audit_log(
        &mut tx,
        Some(tenant.ctx.user_id),
        "member.added",
        Some("user"),
        Some(user.id.as_uuid()),
        &serde_json::json!({ "permission_count": req.permissions.len() }),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            BusinessMemberDto {
                user_id: user.id,
                email: user.email,
                mobile: user.mobile,
                first_name: user.first_name,
                last_name: user.last_name,
                is_owner: false,
                permissions: req.permissions,
                membership_expires_at: req.membership_expires_at,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn update_member_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(user_id): Path<UserId>,
    Json(req): Json<UpdateMemberPermissionsRequest>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageMembers)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let perm_set = hesabix_core::rbac::PermissionSet::from_flags(req.permissions.iter().copied());
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    repos::upsert_member_permission(&mut tx, user_id, &perm_set, req.membership_expires_at)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    repos_wave1::record_audit_log(
        &mut tx,
        Some(tenant.ctx.user_id),
        "member.permissions_updated",
        Some("user"),
        Some(user_id.as_uuid()),
        &serde_json::json!({ "permission_count": req.permissions.len() }),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "updated": true, "user_id": user_id }),
        tenant.meta.request_id,
    )))
}

async fn remove_member_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(user_id): Path<UserId>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageMembers)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos_wave1::remove_business_member(&mut tx, user_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("member", &tenant));
    }
    repos_wave1::record_audit_log(
        &mut tx,
        Some(tenant.ctx.user_id),
        "member.removed",
        Some("user"),
        Some(user_id.as_uuid()),
        &serde_json::json!({}),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_invites_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<BusinessInviteDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageMembers)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_business_invites(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_invite_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateInviteRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<CreateInviteResponse>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageMembers)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if req.invitee_identifier.trim().is_empty() {
        return Err(bad_req("invitee_identifier is required", &tenant));
    }
    let (raw_token, digest) = generate_callback_token();
    let expires_at = repos_wave1::clamped_expiry_from_hours(req.expires_in_hours, 168);
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let invite = repos_wave1::create_business_invite(
        &mut tx,
        Uuid::now_v7(),
        &req.invitee_identifier,
        &digest,
        &req.permissions,
        tenant.ctx.user_id,
        expires_at,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    repos_wave1::record_audit_log(
        &mut tx,
        Some(tenant.ctx.user_id),
        "member.invited",
        Some("business_invitation"),
        Some(invite.id),
        &serde_json::json!({ "invitee": invite.invitee_identifier }),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            CreateInviteResponse {
                invite,
                invite_token: raw_token,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn delete_invite_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageMembers)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let deleted = repos_wave1::delete_business_invite(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !deleted {
        return Err(not_found("business_invitation", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn accept_invite_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(token): Path<String>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    let hash = sha256_hex(token.trim());
    let (biz_id, perms) =
        repos_wave1::accept_business_invite_by_hash(&state.db, &hash, auth.principal.user_id)
            .await
            .map_err(|e| AppError::from_db(e, &auth.meta.request_id, auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "accepted": true, "business_id": biz_id, "permissions": perms }),
        auth.meta.request_id,
    )))
}

async fn list_projects_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<ProjectDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_projects(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_project_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateProjectRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<ProjectDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if req.code.trim().is_empty() || req.name.trim().is_empty() {
        return Err(bad_req("code and name are required", &tenant));
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (item, _seq) = repos_wave1::create_project(
        &mut tx,
        ProjectId::new_v7(),
        &req.code,
        &req.name,
        now_hlc(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    repos_wave1::record_audit_log(
        &mut tx,
        Some(tenant.ctx.user_id),
        "project.created",
        Some("project"),
        Some(item.id.as_uuid()),
        &serde_json::json!({ "code": item.code, "name": item.name }),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn update_project_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProjectId>,
    Json(req): Json<UpdateProjectRequest>,
) -> Result<Json<ApiSuccess<ProjectDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::update_project(
        &mut tx,
        id,
        req.code.as_deref(),
        req.name.as_deref(),
        req.is_active,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    .ok_or_else(|| not_found("project", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

async fn delete_project_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProjectId>,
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
    let ok = repos_wave1::delete_project(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !ok {
        return Err(not_found("project", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn project_summary_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProjectId>,
) -> Result<Json<ApiSuccess<ProjectSummaryDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let summary = repos_wave1::project_summary(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("project", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(summary, tenant.meta.request_id)))
}

#[derive(Deserialize)]
struct ActivityLogQueryParams {
    event_type: Option<String>,
    entity_type: Option<String>,
    limit: Option<i64>,
}

async fn list_activity_logs_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ActivityLogQueryParams>,
) -> Result<Json<ApiSuccess<Vec<ActivityLogDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_activity_logs(
        &mut tx,
        q.event_type.as_deref(),
        q.entity_type.as_deref(),
        q.limit.unwrap_or(50),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn post_opening_balance_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<PostOpeningBalanceRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<OpeningBalanceResultDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if req.lines.is_empty() {
        return Err(bad_req(
            "at least one opening balance line is required",
            &tenant,
        ));
    }
    let unit = ExchangeRate::from_decimal(Decimal::ONE);
    let mut lines: Vec<DocumentLine> = req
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
            check_id: None,
            quantity: l.quantity,
            debit: l.debit,
            credit: l.credit,
            exchange_rate: unit,
            debit_base: BaseMoney::from_decimal(l.debit.value()),
            credit_base: BaseMoney::from_decimal(l.credit.value()),
            description: l.description.clone(),
        })
        .collect();
    let dr_sum: Decimal = lines.iter().map(|l| l.debit.value()).sum();
    let cr_sum: Decimal = lines.iter().map(|l| l.credit.value()).sum();
    let diff = dr_sum - cr_sum;
    if diff != Decimal::ZERO {
        let bal_acct = req.balancing_account_id.ok_or_else(|| {
            bad_req(
                "unbalanced opening lines require balancing_account_id",
                &tenant,
            )
        })?;
        let (d, c) = if diff > Decimal::ZERO {
            (Money::ZERO, Money::from_decimal(diff))
        } else {
            (Money::from_decimal(-diff), Money::ZERO)
        };
        lines.push(DocumentLine {
            id: DocumentLineId::new_v7(),
            account_id: bal_acct,
            person_id: None,
            product_id: None,
            bank_account_id: None,
            cash_register_id: None,
            petty_cash_id: None,
            check_id: None,
            quantity: None,
            debit: d,
            credit: c,
            exchange_rate: unit,
            debit_base: BaseMoney::from_decimal(d.value()),
            credit_base: BaseMoney::from_decimal(c.value()),
            description: Some("Opening balance equity offset".to_owned()),
        });
    }
    let total_dr: Decimal = lines.iter().map(|l| l.debit.value()).sum();
    let total_cr: Decimal = lines.iter().map(|l| l.credit.value()).sum();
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
        document_date: req.document_date,
        registered_at: Utc::now(),
        document_type: DocumentType::OpeningBalance,
        status: DocumentStatus::Posted,
        is_proforma: false,
        description: req
            .description
            .or_else(|| Some("Opening Balance".to_owned())),
        lines,
    };
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (code, _seq) = repos::insert_posted_document(&mut tx, &doc, now_hlc())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    repos_wave1::record_audit_log(
        &mut tx,
        Some(tenant.ctx.user_id),
        "opening_balance.posted",
        Some("document"),
        Some(doc_id.as_uuid()),
        &serde_json::json!({ "code": code, "total": total_dr.to_string() }),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            OpeningBalanceResultDto {
                document_id: doc_id,
                code,
                total_debit: Money::from_decimal(total_dr),
                total_credit: Money::from_decimal(total_cr),
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn list_report_templates_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<ReportTemplateDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_report_templates(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn upsert_report_template_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<UpsertReportTemplateRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<ReportTemplateDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if req.slug.trim().is_empty() || req.name.trim().is_empty() || req.html_body.len() > 131_072 {
        return Err(bad_req("invalid report template payload", &tenant));
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::upsert_report_template(
        &mut tx,
        Uuid::now_v7(),
        &req.slug,
        &req.name,
        &req.template_kind,
        &req.html_body,
        req.is_default,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_report_template_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    if !repos_wave1::delete_report_template(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("report_template", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn preview_report_template_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
    Json(req): Json<RenderTemplatePreviewRequest>,
) -> Result<Json<ApiSuccess<RenderTemplatePreviewResponse>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let tpl = repos_wave1::get_report_template(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("report_template", &tenant))?;
    let brand = resolve_effective_brand_name(&state, &mut tx).await;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rendered_html = render_safe_template_html(
        &tpl.html_body,
        &brand,
        req.title.as_deref().unwrap_or(&tpl.name),
        req.subtitle.as_deref().unwrap_or(""),
        req.date
            .as_deref()
            .unwrap_or(&Utc::now().date_naive().to_string()),
    );
    Ok(Json(ApiSuccess::new(
        RenderTemplatePreviewResponse { rendered_html },
        tenant.meta.request_id,
    )))
}

#[derive(Deserialize)]
struct ScopeQuery {
    scope: Option<String>,
}

async fn list_frequent_descriptions_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<ApiSuccess<Vec<FrequentDescriptionDto>>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_frequent_descriptions(&mut tx, q.scope.as_deref())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_frequent_description_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<UpsertFrequentDescriptionRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<FrequentDescriptionDto>>), AppError> {
    if req.label.trim().is_empty() || req.text.trim().is_empty() {
        return Err(bad_req("label and text are required", &tenant));
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (item, _seq) = repos_wave1::create_frequent_description(
        &mut tx,
        Uuid::now_v7(),
        &req.scope,
        &req.label,
        &req.text,
        now_hlc(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_frequent_description_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !repos_wave1::delete_frequent_description(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("frequent_description", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_code_reservations_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<CodeReservationDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_code_reservations(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_code_reservation_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateCodeReservationRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<CodeReservationDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let device_id = tenant.device_id.unwrap_or_else(DeviceId::new_v7);
    let expires_at = repos_wave1::clamped_expiry_from_hours(req.expires_in_hours, 720);
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::reserve_document_code_block(
        &mut tx,
        req.document_type.trim(),
        req.reference_date,
        device_id,
        req.count,
        expires_at,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_code_reservation_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    if !repos_wave1::delete_code_reservation(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("code_reservation", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_attributes_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<ProductAttributeDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_product_attributes(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_attribute_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateProductAttributeRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<ProductAttributeDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item =
        repos_wave1::create_product_attribute(&mut tx, &req.code, &req.name, &req.allowed_values)
            .await
            .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_attribute_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    if !repos_wave1::delete_product_attribute(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("product_attribute", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_spec_fields_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<CatalogSpecFieldDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_spec_fields(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_spec_field_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateCatalogSpecFieldRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<CatalogSpecFieldDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::create_spec_field(
        &mut tx,
        req.category_id,
        &req.field_code,
        &req.label,
        &req.data_type,
        req.is_required,
        &req.options,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_spec_field_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    if !repos_wave1::delete_spec_field(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("catalog_spec_field", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_variants_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
) -> Result<Json<ApiSuccess<Vec<ProductVariantDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_product_variants(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_variant_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
    Json(req): Json<UpsertProductVariantRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<ProductVariantDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::create_product_variant(
        &mut tx,
        id,
        &req.sku,
        req.barcode.as_deref(),
        &req.attributes_json,
        req.price_override,
        req.is_active.unwrap_or(true),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_variant_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    if !repos_wave1::delete_product_variant(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("product_variant", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_bundles_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
) -> Result<Json<ApiSuccess<Vec<ProductBundleItemDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_product_bundle_items(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn add_bundle_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
    Json(req): Json<AddProductBundleItemRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<ProductBundleItemDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item =
        repos_wave1::add_product_bundle_item(&mut tx, id, req.component_product_id, req.quantity)
            .await
            .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_bundle_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    if !repos_wave1::delete_product_bundle_item(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("product_bundle", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_instances_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
) -> Result<Json<ApiSuccess<Vec<ProductInstanceDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_product_instances(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_instance_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ProductId>,
    Json(req): Json<UpsertProductInstanceRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<ProductInstanceDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::create_product_instance(
        &mut tx,
        id,
        req.warehouse_id,
        &req.serial_number,
        req.status.as_deref().unwrap_or("in_stock"),
        req.warranty_until,
        req.notes.as_deref(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn update_instance_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
    Json(req): Json<UpsertProductInstanceRequest>,
) -> Result<Json<ApiSuccess<ProductInstanceDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::update_product_instance(
        &mut tx,
        id,
        req.warehouse_id,
        req.status.as_deref(),
        req.warranty_until,
        req.notes.as_deref(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    .ok_or_else(|| not_found("product_instance", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

async fn list_warehouse_locations_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<WarehouseId>,
) -> Result<Json<ApiSuccess<Vec<WarehouseLocationDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_warehouse_locations(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_warehouse_location_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<WarehouseId>,
    Json(req): Json<UpsertWarehouseLocationRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<WarehouseLocationDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (item, _seq) = repos_wave1::create_warehouse_location(
        &mut tx,
        Uuid::now_v7(),
        id,
        &req.code,
        &req.name,
        now_hlc(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_warehouse_location_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    if !repos_wave1::delete_warehouse_location(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("warehouse_location", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_price_lists_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<PriceListDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_price_lists(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_price_list_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<UpsertPriceListRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<PriceListDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (item, _seq) = repos_wave1::create_price_list(
        &mut tx,
        Uuid::now_v7(),
        &req.code,
        &req.name,
        req.person_group_id,
        req.valid_from,
        req.valid_until,
        now_hlc(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

async fn delete_price_list_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    if !repos_wave1::delete_price_list(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
    {
        return Err(not_found("price_list", &tenant));
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "deleted": true }),
        tenant.meta.request_id,
    )))
}

async fn list_price_list_items_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Vec<PriceListItemDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_price_list_items(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn set_price_list_items_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
    Json(req): Json<SetPriceListItemsRequest>,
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
    repos_wave1::set_price_list_items(&mut tx, id, &req.items)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "updated": true, "count": req.items.len() }),
        tenant.meta.request_id,
    )))
}

#[derive(Deserialize)]
struct ResolvePriceQuery {
    product_id: ProductId,
    qty: Option<Decimal>,
    date: Option<NaiveDate>,
    person_group_id: Option<PersonGroupId>,
}

async fn resolve_price_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ResolvePriceQuery>,
) -> Result<Json<ApiSuccess<ResolvedPriceDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let res = repos_wave1::resolve_price(
        &mut tx,
        q.product_id,
        Quantity::from_decimal(q.qty.unwrap_or(Decimal::ONE)),
        q.date.unwrap_or_else(|| Utc::now().date_naive()),
        q.person_group_id,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(res, tenant.meta.request_id)))
}

async fn list_loans_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<LoanFacilityDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_loans(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_loan_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateLoanFacilityRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<LoanDetailDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let detail = repos_wave1::create_loan_facility(
        &mut tx,
        req.bank_account_id,
        req.liability_account_id,
        req.interest_account_id,
        &req.title,
        req.principal_amount,
        req.annual_interest_percent,
        req.installment_count,
        req.first_due_date,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(detail, tenant.meta.request_id)),
    ))
}

async fn get_loan_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<LoanDetailDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let detail = repos_wave1::get_loan_detail(&mut tx, id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| not_found("loan_facility", &tenant))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(detail, tenant.meta.request_id)))
}

async fn pay_loan_installment_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path((loan_id, installment_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<PayLoanInstallmentRequest>,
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
    let (doc_id, code) = repos_wave1::pay_loan_installment(
        &mut tx,
        loan_id,
        installment_id,
        req.fiscal_year_id,
        req.currency_id,
        req.payment_account_id,
        req.bank_account_id,
        req.payment_date,
        tenant.ctx.user_id,
        req.description.as_deref(),
        now_hlc(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "document_id": doc_id, "code": code, "paid": true }),
        tenant.meta.request_id,
    )))
}

async fn list_goods_adjustments_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<GoodsAdjustmentDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos_wave1::list_goods_adjustments(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_goods_adjustment_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<CreateGoodsAdjustmentRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<GoodsAdjustmentDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos_wave1::create_goods_adjustment(
        &mut tx,
        &req.kind,
        req.fiscal_year_id,
        req.currency_id,
        req.product_id,
        req.inventory_account_id,
        req.offset_account_id,
        req.quantity,
        req.amount,
        req.entry_date,
        tenant.ctx.user_id,
        req.description.as_deref(),
        now_hlc(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(item, tenant.meta.request_id)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_preview_escapes_html_injection() {
        let out = render_safe_template_html(
            "<h1>{{brand}}</h1><p>{{title}}</p><span>{{subtitle}} {{date}}</span>",
            "<script>alert(1)</script>",
            "گزارش \"مالی\"",
            "a & b",
            "1405/09/28",
        );
        assert!(out.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!out.contains("<script>"));
        assert!(out.contains("&quot;مالی&quot;"));
        assert!(out.contains("a &amp; b"));
        assert!(out.contains("1405/09/28"));
    }
}
