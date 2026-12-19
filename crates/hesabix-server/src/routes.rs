//! All `/api/v2/*` REST, Sync, SSE, and OpenAPI routes.

use crate::branding;
use crate::error::AppError;
use crate::extractors::{AuthUser, RequestMeta, Tenant};
use crate::handlers_ext;
use crate::middleware::firewall_and_headers;
use crate::state::AppState;
use crate::sync_apply::apply_push_batch;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use futures_util::stream::Stream;
use hesabix_auth::api_key::create_api_key;
use hesabix_auth::jwt::ACCESS_TOKEN_TTL_SECS;
use hesabix_auth::password::{hash_password_async, verify_password_async};
use hesabix_auth::session::{create_session, rotate_session};
use hesabix_core::entities::{AccountType, InventoryNegativePolicy, InventoryValuationMethod};
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{
    AccountId, BankAccountId, CashRegisterId, CategoryId, CheckId, ConflictId, DeviceId,
    DocumentId, FiscalYearId, PersonGroupId, PersonId, PettyCashId, ProductId, UserId,
    WarehouseDocumentId, WarehouseId,
};
use hesabix_core::inventory::{StockMovement, compute_kardex};
use hesabix_core::invoice::{InvoiceInput, build_invoice_posting};
use hesabix_core::ledger::{JournalDocument, validate_balanced_document};
use hesabix_core::money::{CurrencyRounding, ExchangeRate, Money};
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::{repos, sync_changelog};
use hesabix_proto::accounting::{
    AccountDto, AccountLedgerRowDto, BalanceSheetReportDto, BankAccountDto, BusinessDto,
    CashRegisterDto, CategoryDto, CheckDto, CreateBusinessRequest, CurrencyDto,
    DashboardSummaryDto, DocumentSummaryDto, FiscalYearDto, PersonDto, PersonGroupDto,
    PettyCashDto, PnlReportDto, PostInvoiceRequest, PostInvoiceResponse, ProductDto,
    TrialBalanceRowDto, UpdateCheckStatusRequest, WarehouseDocDto, WarehouseDto,
};
use hesabix_proto::auth::{
    CreateApiKeyRequest, CreateApiKeyResponse, HealthResponse, LoginRequest, RefreshRequest,
    RegisterRequest, TokenPairResponse, UserSummaryDto,
};
use hesabix_proto::envelope::{ApiSuccess, PageRequest};
use hesabix_proto::sync::{
    ResolveConflictRequest, SyncBootstrapResponse, SyncClientStatusDto, SyncConflictDto,
    SyncPullResponse, SyncPushRequest, SyncPushResponse,
};
use secrecy::SecretString;
use serde::Deserialize;
use std::convert::Infallible;
use std::time::Duration;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;
use utoipa::OpenApi;

/// OpenAPI 3.1 schema registry for Hesabix v2.
#[derive(OpenApi)]
#[openapi(
    info(title = "Hesabix v2 API", version = "0.1.0-beta.1"),
    paths(
        health_handler,
        register_handler,
        login_handler,
        refresh_handler,
        list_currencies_handler,
        create_business_handler,
        sync_push_handler,
        sync_pull_handler
    ),
    components(schemas(
        HealthResponse,
        RegisterRequest,
        LoginRequest,
        RefreshRequest,
        TokenPairResponse,
        UserSummaryDto,
        CurrencyDto,
        CreateBusinessRequest,
        BusinessDto,
        FiscalYearDto,
        AccountDto,
        PersonDto,
        ProductDto,
        WarehouseDto,
        TrialBalanceRowDto,
        DashboardSummaryDto,
        CategoryDto,
        PersonGroupDto,
        BankAccountDto,
        CashRegisterDto,
        PettyCashDto,
        CheckDto,
        WarehouseDocDto,
        UpdateCheckStatusRequest,
        PnlReportDto,
        BalanceSheetReportDto,
        hesabix_proto::accounting::InventoryValuationReportDto,
        hesabix_proto::accounting::InventoryValuationRowDto,
        hesabix_proto::accounting::TaxRateDto,
        hesabix_proto::accounting::CreateTaxRateRequest,
        hesabix_proto::accounting::TaxCalculateRequest,
        hesabix_proto::accounting::TaxCalculateResponse,
        hesabix_proto::accounting::PostTreasuryEntryRequest,
        hesabix_proto::accounting::PostTreasuryEntryResponse,
        hesabix_proto::payments::PaymentGatewayDto,
        hesabix_proto::payments::ConfigurePaymentGatewayRequest,
        hesabix_proto::payments::PaymentIntentDto,
        hesabix_proto::payments::InitiatePaymentRequest,
        hesabix_proto::payments::PaymentCallbackResultDto,
        hesabix_proto::branding::BrandingDto,
        hesabix_proto::branding::UpdateBrandingRequest,
        SyncPushRequest,
        SyncPushResponse,
        SyncPullResponse,
        SyncBootstrapResponse,
        SyncClientStatusDto,
        SyncConflictDto,
        ResolveConflictRequest,
    ))
)]
pub struct ApiDoc;

/// Builds the complete Axum router with security middleware and body/timeout limits.
pub fn build_router(state: AppState, max_body_bytes: usize) -> Router {
    let v2 = Router::new()
        .route("/health", get(health_handler))
        .route(
            "/branding",
            get(branding::get_instance_branding_handler)
                .put(branding::update_instance_branding_handler),
        )
        .route("/branding/logo", get(branding::get_instance_logo_handler))
        .route("/auth/register", post(register_handler))
        .route("/auth/login", post(login_handler))
        .route("/auth/refresh", post(refresh_handler))
        .route("/auth/me", get(me_handler))
        .route("/auth/logout", post(logout_handler))
        .route("/auth/api-keys", post(create_api_key_handler))
        .route("/currencies", get(list_currencies_handler))
        .route(
            "/businesses",
            get(list_businesses_handler).post(create_business_handler),
        )
        .route("/businesses/dashboard", get(dashboard_handler))
        .route(
            "/businesses/branding",
            get(branding::get_business_branding_handler)
                .put(branding::update_business_branding_handler),
        )
        .route(
            "/businesses/branding/logo",
            get(branding::get_business_logo_handler),
        )
        .route(
            "/fiscal-years",
            get(list_fiscal_years_handler).post(create_fiscal_year_handler),
        )
        .route(
            "/accounts",
            get(list_accounts_handler).post(create_account_handler),
        )
        .route(
            "/accounts/{id}",
            get(handlers_ext::get_account_handler)
                .put(handlers_ext::update_account_handler)
                .delete(handlers_ext::delete_account_handler),
        )
        .route(
            "/persons",
            get(list_persons_handler).post(create_person_handler),
        )
        .route(
            "/persons/{id}",
            get(handlers_ext::get_person_handler)
                .put(handlers_ext::update_person_handler)
                .delete(handlers_ext::delete_person_handler),
        )
        .route(
            "/products",
            get(list_products_handler).post(create_product_handler),
        )
        .route(
            "/products/{id}",
            get(handlers_ext::get_product_handler)
                .put(handlers_ext::update_product_handler)
                .delete(handlers_ext::delete_product_handler),
        )
        .route(
            "/warehouses",
            get(list_warehouses_handler).post(create_warehouse_handler),
        )
        .route(
            "/warehouses/{id}",
            get(handlers_ext::get_warehouse_handler)
                .put(handlers_ext::update_warehouse_handler)
                .delete(handlers_ext::delete_warehouse_handler),
        )
        .route(
            "/documents",
            get(list_documents_handler).post(post_document_handler),
        )
        .route("/documents/{id}", get(handlers_ext::get_document_handler))
        .route(
            "/documents/{id}/reverse",
            post(handlers_ext::reverse_document_handler),
        )
        .route("/invoices", post(post_invoice_handler))
        .route(
            "/treasury/entries",
            post(handlers_ext::post_treasury_entry_handler),
        )
        .route("/reports/trial-balance", get(trial_balance_handler))
        .route(
            "/reports/trial-balance/export",
            get(handlers_ext::export_trial_balance_handler),
        )
        .route(
            "/reports/account-ledger/{account_id}",
            get(account_ledger_handler),
        )
        .route("/reports/kardex", post(kardex_calc_handler))
        .route(
            "/reports/kardex/{product_id}",
            get(handlers_ext::kardex_product_db_handler),
        )
        .route(
            "/reports/inventory-valuation",
            get(handlers_ext::inventory_valuation_handler),
        )
        .route(
            "/reports/inventory-valuation/export",
            get(handlers_ext::export_inventory_valuation_handler),
        )
        .route("/reports/pnl", get(pnl_report_handler))
        .route("/reports/pnl/export", get(handlers_ext::export_pnl_handler))
        .route("/reports/balance-sheet", get(balance_sheet_report_handler))
        .route(
            "/reports/balance-sheet/export",
            get(handlers_ext::export_balance_sheet_handler),
        )
        .route(
            "/reports/vat-summary/export",
            get(handlers_ext::export_vat_summary_handler),
        )
        .route(
            "/tax/rates",
            get(handlers_ext::list_tax_rates_handler).post(handlers_ext::create_tax_rate_handler),
        )
        .route(
            "/tax/rates/{id}",
            axum::routing::delete(handlers_ext::delete_tax_rate_handler),
        )
        .route("/tax/calculate", post(handlers_ext::calculate_tax_handler))
        .route("/tax/vat-report", get(handlers_ext::vat_report_handler))
        .route(
            "/categories",
            get(list_categories_handler).post(create_category_handler),
        )
        .route(
            "/categories/{id}",
            axum::routing::put(handlers_ext::update_category_handler)
                .delete(handlers_ext::delete_category_handler),
        )
        .route(
            "/person-groups",
            get(list_person_groups_handler).post(create_person_group_handler),
        )
        .route(
            "/person-groups/{id}",
            axum::routing::put(handlers_ext::update_person_group_handler)
                .delete(handlers_ext::delete_person_group_handler),
        )
        .route(
            "/bank-accounts",
            get(list_bank_accounts_handler).post(create_bank_account_handler),
        )
        .route(
            "/bank-accounts/{id}",
            get(handlers_ext::get_bank_account_handler)
                .put(handlers_ext::update_bank_account_handler)
                .delete(handlers_ext::delete_bank_account_handler),
        )
        .route(
            "/cash-registers",
            get(list_cash_registers_handler).post(create_cash_register_handler),
        )
        .route(
            "/cash-registers/{id}",
            get(handlers_ext::get_cash_register_handler)
                .put(handlers_ext::update_cash_register_handler)
                .delete(handlers_ext::delete_cash_register_handler),
        )
        .route(
            "/petty-cash",
            get(list_petty_cash_handler).post(create_petty_cash_handler),
        )
        .route(
            "/petty-cash/{id}",
            get(handlers_ext::get_petty_cash_handler)
                .put(handlers_ext::update_petty_cash_handler)
                .delete(handlers_ext::delete_petty_cash_handler),
        )
        .route(
            "/payment-gateways",
            get(handlers_ext::list_payment_gateways_handler)
                .post(handlers_ext::create_payment_gateway_handler),
        )
        .route(
            "/payment-gateways/{id}",
            axum::routing::delete(handlers_ext::delete_payment_gateway_handler),
        )
        .route(
            "/payments/initiate",
            post(handlers_ext::initiate_payment_handler),
        )
        .route(
            "/payments/intents",
            get(handlers_ext::list_payment_intents_handler),
        )
        .route(
            "/payments/intents/{id}",
            get(handlers_ext::get_payment_intent_handler),
        )
        .route(
            "/payments/callback/{provider}",
            get(handlers_ext::payment_callback_get_handler)
                .post(handlers_ext::payment_callback_post_handler),
        )
        .route(
            "/checks",
            get(list_checks_handler).post(create_check_handler),
        )
        .route("/checks/{id}/status", post(update_check_status_handler))
        .route(
            "/warehouse-documents",
            get(list_warehouse_docs_handler).post(create_warehouse_doc_handler),
        )
        .route("/openapi.json", get(openapi_json_handler))
        .route("/sync/push", post(sync_push_handler))
        .route("/sync/pull", get(sync_pull_handler))
        .route("/sync/bootstrap", post(sync_bootstrap_handler))
        .route("/sync/clients", get(list_sync_clients_handler))
        .route("/sync/clients/me", get(get_my_sync_status_handler))
        .route("/sync/clients/{device_id}", get(get_sync_client_handler))
        .route("/sync/conflicts", get(list_conflicts_handler))
        .route(
            "/sync/conflicts/{id}/resolve",
            post(resolve_conflict_handler),
        )
        .route("/sync/events", get(sync_events_sse))
        .route("/plugins", get(list_plugins_handler))
        .merge(crate::handlers_wave1::router())
        .merge(crate::handlers_plugins::router())
        .merge(crate::handlers_wave3::router())
        .merge(crate::handlers_wave4::router())
        .merge(crate::handlers_wave5::router())
        .merge(crate::handlers_wave6::router());

    Router::new()
        .route("/", get(branding::web_portal_html_handler))
        .route(
            "/assets/web-portal.js",
            get(branding::web_portal_js_handler),
        )
        .nest("/api/v2", v2)
        .layer(RequestBodyLimitLayer::new(max_body_bytes))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(30),
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            firewall_and_headers,
        ))
        .with_state(state)
}

#[utoipa::path(get, path = "/api/v2/health", responses((status = 200, body = HealthResponse)))]
async fn health_handler(meta: RequestMeta) -> Json<ApiSuccess<HealthResponse>> {
    Json(ApiSuccess::new(
        HealthResponse {
            status: "ok".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
        meta.request_id,
    ))
}

fn is_https_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("https")
        })
}

fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        if let Some((k, v)) = part.trim().split_once('=')
            && k.trim() == name
            && !v.trim().is_empty()
        {
            return Some(v.trim().to_owned());
        }
    }
    None
}

fn append_auth_cookies(
    headers: &mut HeaderMap,
    refresh_token: &str,
    device_id: DeviceId,
    secure: bool,
) {
    let sec_attr = if secure { "; Secure" } else { "" };
    let rt_val = format!(
        "hesabix_rt={refresh_token}; HttpOnly; SameSite=Strict; Path=/api/v2/auth; Max-Age=2592000{sec_attr}"
    );
    let dev_val = format!(
        "hesabix_dev={device_id}; HttpOnly; SameSite=Strict; Path=/api/v2/auth; Max-Age=2592000{sec_attr}"
    );
    if let Ok(v) = HeaderValue::from_str(&rt_val) {
        headers.append(header::SET_COOKIE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&dev_val) {
        headers.append(header::SET_COOKIE, v);
    }
}

fn append_clear_auth_cookies(headers: &mut HeaderMap, secure: bool) {
    let sec_attr = if secure { "; Secure" } else { "" };
    for name in ["hesabix_rt", "hesabix_dev"] {
        let val =
            format!("{name}=; HttpOnly; SameSite=Strict; Path=/api/v2/auth; Max-Age=0{sec_attr}");
        if let Ok(v) = HeaderValue::from_str(&val) {
            headers.append(header::SET_COOKIE, v);
        }
    }
}

#[utoipa::path(post, path = "/api/v2/auth/register", request_body = RegisterRequest, responses((status = 201, body = TokenPairResponse)))]
async fn register_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    headers: HeaderMap,
    Json(req): Json<RegisterRequest>,
) -> Result<Response, AppError> {
    if req.password.chars().count() < 8 {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "WEAK_PASSWORD",
            hesabix_proto::i18n::MessageKey::ValidationError,
            "password must be at least 8 characters",
            &meta.request_id,
            meta.locale,
        ));
    }
    if req.email.is_none() && req.mobile.is_none() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "IDENTIFIER_REQUIRED",
            hesabix_proto::i18n::MessageKey::ValidationError,
            "email or mobile is required",
            &meta.request_id,
            meta.locale,
        ));
    }
    let hash = hash_password_async(SecretString::from(req.password))
        .await
        .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;
    let user = repos::create_user(
        &state.db,
        UserId::new_v7(),
        req.email.as_deref(),
        req.mobile.as_deref(),
        req.first_name.as_deref(),
        req.last_name.as_deref(),
        &hash,
    )
    .await
    .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;

    let (fam, rt) = create_session(&state.db, user.id, req.device_id)
        .await
        .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;
    let access = state
        .jwt
        .sign_access_token(user.id, fam, req.device_id)
        .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;

    let mut resp = (
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            TokenPairResponse {
                access_token: access,
                refresh_token: rt.clone(),
                token_type: "Bearer".to_owned(),
                expires_in_secs: ACCESS_TOKEN_TTL_SECS,
                user: UserSummaryDto {
                    id: user.id,
                    email: user.email,
                    mobile: user.mobile,
                    first_name: user.first_name,
                    last_name: user.last_name,
                    created_at: user.created_at,
                },
            },
            meta.request_id,
        )),
    )
        .into_response();
    append_auth_cookies(
        resp.headers_mut(),
        &rt,
        req.device_id,
        is_https_request(&headers),
    );
    Ok(resp)
}

#[utoipa::path(post, path = "/api/v2/auth/login", request_body = LoginRequest, responses((status = 200, body = TokenPairResponse)))]
async fn login_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Result<Response, AppError> {
    let user = repos::find_user_by_identifier(&state.db, &req.identifier)
        .await
        .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?
        .ok_or_else(|| {
            AppError::from_auth(
                hesabix_auth::AuthError::InvalidCredentials,
                &meta.request_id,
                meta.locale,
            )
        })?;
    if !user.is_active {
        return Err(AppError::from_auth(
            hesabix_auth::AuthError::InvalidCredentials,
            &meta.request_id,
            meta.locale,
        ));
    }
    let ok = verify_password_async(SecretString::from(req.password), user.password_hash.clone())
        .await
        .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;
    if !ok {
        return Err(AppError::from_auth(
            hesabix_auth::AuthError::InvalidCredentials,
            &meta.request_id,
            meta.locale,
        ));
    }
    let (fam, rt) = create_session(&state.db, user.id, req.device_id)
        .await
        .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;
    let access = state
        .jwt
        .sign_access_token(user.id, fam, req.device_id)
        .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;
    let mut resp = Json(ApiSuccess::new(
        TokenPairResponse {
            access_token: access,
            refresh_token: rt.clone(),
            token_type: "Bearer".to_owned(),
            expires_in_secs: ACCESS_TOKEN_TTL_SECS,
            user: UserSummaryDto {
                id: user.id,
                email: user.email,
                mobile: user.mobile,
                first_name: user.first_name,
                last_name: user.last_name,
                created_at: user.created_at,
            },
        },
        meta.request_id,
    ))
    .into_response();
    append_auth_cookies(
        resp.headers_mut(),
        &rt,
        req.device_id,
        is_https_request(&headers),
    );
    Ok(resp)
}

#[utoipa::path(post, path = "/api/v2/auth/refresh", request_body = RefreshRequest, responses((status = 200, body = TokenPairResponse)))]
async fn refresh_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    headers: HeaderMap,
    body: Option<Json<serde_json::Value>>,
) -> Result<Response, AppError> {
    let val = body.map(|Json(v)| v);
    let refresh_token = val
        .as_ref()
        .and_then(|v| v.get("refresh_token").and_then(serde_json::Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| extract_cookie(&headers, "hesabix_rt"))
        .ok_or_else(|| {
            AppError::from_auth(
                hesabix_auth::AuthError::InvalidToken,
                &meta.request_id,
                meta.locale,
            )
        })?;
    let dev_raw = val
        .as_ref()
        .and_then(|v| v.get("device_id").and_then(serde_json::Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| extract_cookie(&headers, "hesabix_dev"))
        .ok_or_else(|| {
            AppError::from_auth(
                hesabix_auth::AuthError::InvalidToken,
                &meta.request_id,
                meta.locale,
            )
        })?;
    let device_id: DeviceId = dev_raw.parse().map_err(|_| {
        AppError::from_auth(
            hesabix_auth::AuthError::InvalidToken,
            &meta.request_id,
            meta.locale,
        )
    })?;

    let (uid, fam, new_rt) = rotate_session(&state.db, &refresh_token, device_id)
        .await
        .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;
    let user = repos::find_user_by_id(&state.db, uid)
        .await
        .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?
        .ok_or_else(|| {
            AppError::from_auth(
                hesabix_auth::AuthError::InvalidToken,
                &meta.request_id,
                meta.locale,
            )
        })?;
    let access = state
        .jwt
        .sign_access_token(uid, fam, device_id)
        .map_err(|e| AppError::from_auth(e, &meta.request_id, meta.locale))?;
    let mut resp = Json(ApiSuccess::new(
        TokenPairResponse {
            access_token: access,
            refresh_token: new_rt.clone(),
            token_type: "Bearer".to_owned(),
            expires_in_secs: ACCESS_TOKEN_TTL_SECS,
            user: UserSummaryDto {
                id: user.id,
                email: user.email,
                mobile: user.mobile,
                first_name: user.first_name,
                last_name: user.last_name,
                created_at: user.created_at,
            },
        },
        meta.request_id,
    ))
    .into_response();
    append_auth_cookies(
        resp.headers_mut(),
        &new_rt,
        device_id,
        is_https_request(&headers),
    );
    Ok(resp)
}

async fn create_api_key_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<CreateApiKeyRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<CreateApiKeyResponse>>), AppError> {
    let (id, plaintext) = create_api_key(
        &state.db,
        auth.principal.user_id,
        &req.name,
        &req.key_type,
        req.business_id,
        req.expires_at,
    )
    .await
    .map_err(|e| AppError::from_auth(e, &auth.meta.request_id, auth.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            CreateApiKeyResponse {
                id,
                api_key: plaintext,
                key_type: req.key_type,
                business_id: req.business_id,
            },
            auth.meta.request_id,
        )),
    ))
}

#[utoipa::path(get, path = "/api/v2/currencies", responses((status = 200, body = Vec<CurrencyDto>)))]
async fn list_currencies_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
) -> Result<Json<ApiSuccess<Vec<CurrencyDto>>>, AppError> {
    let items = repos::list_currencies(&state.db)
        .await
        .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
    Ok(Json(ApiSuccess::new(items, meta.request_id)))
}

#[utoipa::path(post, path = "/api/v2/businesses", request_body = CreateBusinessRequest, responses((status = 201, body = BusinessDto)))]
async fn create_business_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<CreateBusinessRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<BusinessDto>>), AppError> {
    let biz = repos::create_business(
        &state.db,
        repos::NewBusiness {
            owner_id: auth.principal.user_id,
            name: &req.name,
            business_type: req.business_type,
            business_field: req.business_field,
            default_currency_id: req.default_currency_id,
            national_id: req.national_id.as_deref(),
            economic_id: req.economic_id.as_deref(),
            negative_policy: req
                .inventory_negative_policy
                .unwrap_or(InventoryNegativePolicy::Block),
        },
    )
    .await
    .map_err(|e| AppError::from_db(e, &auth.meta.request_id, auth.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(biz, auth.meta.request_id)),
    ))
}

async fn dashboard_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<DashboardSummaryDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let summary = repos::dashboard_summary(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(summary, tenant.meta.request_id)))
}

#[derive(Deserialize)]
struct CreateFiscalYearBody {
    title: String,
    start_date: chrono::NaiveDate,
    end_date: chrono::NaiveDate,
    inventory_valuation_method: Option<InventoryValuationMethod>,
}

async fn create_fiscal_year_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(body): Json<CreateFiscalYearBody>,
) -> Result<(StatusCode, Json<ApiSuccess<FiscalYearDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let fy = repos::create_fiscal_year(
        &mut tx,
        FiscalYearId::new_v7(),
        &body.title,
        body.start_date,
        body.end_date,
        body.inventory_valuation_method
            .unwrap_or(InventoryValuationMethod::Fifo),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(fy, tenant.meta.request_id)),
    ))
}

#[derive(Deserialize)]
struct CreateAccountBody {
    parent_id: Option<AccountId>,
    code: String,
    name: String,
    account_type: AccountType,
}

async fn create_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(body): Json<CreateAccountBody>,
) -> Result<(StatusCode, Json<ApiSuccess<AccountDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let hlc = server_hlc();
    let acc = repos::create_account(
        &mut tx,
        AccountId::new_v7(),
        body.parent_id,
        &body.code,
        &body.name,
        body.account_type,
        hlc,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(acc, tenant.meta.request_id)),
    ))
}

async fn list_accounts_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<AccountDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let list = repos::list_accounts(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(list, tenant.meta.request_id)))
}

async fn create_person_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<PersonDto>,
) -> Result<(StatusCode, Json<ApiSuccess<PersonDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WritePersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = PersonId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (created, _seq) = repos::create_person(&mut tx, &dto, server_hlc())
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

async fn list_persons_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(page): Query<PageRequest>,
) -> Result<Json<ApiSuccess<Vec<PersonDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadPersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let list = repos::list_persons(&mut tx, page.limit.unwrap_or(50), page.offset.unwrap_or(0))
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(list, tenant.meta.request_id)))
}

async fn create_product_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<ProductDto>,
) -> Result<(StatusCode, Json<ApiSuccess<ProductDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = ProductId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (created, _seq) = repos::create_product(&mut tx, &dto, server_hlc())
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

async fn list_products_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(page): Query<PageRequest>,
) -> Result<Json<ApiSuccess<Vec<ProductDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let list = repos::list_products(&mut tx, page.limit.unwrap_or(50), page.offset.unwrap_or(0))
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(list, tenant.meta.request_id)))
}

async fn create_warehouse_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<WarehouseDto>,
) -> Result<(StatusCode, Json<ApiSuccess<WarehouseDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = WarehouseId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_warehouse(&mut tx, &dto, server_hlc())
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

async fn post_document_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut doc): Json<JournalDocument>,
) -> Result<(StatusCode, Json<ApiSuccess<serde_json::Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    doc.business_id = tenant.ctx.business_id;
    doc.created_by_user_id = tenant.ctx.user_id;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let fy = repos::find_fiscal_year_by_id(&mut tx, doc.fiscal_year_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| {
            AppError::from_db(
                hesabix_db_pg::DbError::NotFound("fiscal year not found".to_owned()),
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    validate_balanced_document(&doc, &fy, true)
        .map_err(|e| AppError::from_domain(e, &tenant.meta.request_id, tenant.meta.locale))?;
    crate::handlers_plugins::dispatch_tenant_event(
        &state,
        &mut tx,
        hesabix_plugin_sdk::PluginEvent {
            event_name: "before_document_post".to_owned(),
            business_id: tenant.ctx.business_id.as_uuid(),
            entity_id: Some(doc.id.as_uuid()),
            classification: hesabix_plugin_sdk::ClassificationLevel::Internal,
            sink: hesabix_plugin_sdk::DataSink::UiList,
            payload: serde_json::json!({ "doc_type": format!("{:?}", doc.document_type) }),
        },
        &tenant.meta.request_id,
        tenant.meta.locale,
    )
    .await?;
    let (canonical_code, server_seq) = repos::insert_posted_document(&mut tx, &doc, server_hlc())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    crate::handlers_plugins::dispatch_tenant_event(
        &state,
        &mut tx,
        hesabix_plugin_sdk::PluginEvent {
            event_name: "after_document_post".to_owned(),
            business_id: tenant.ctx.business_id.as_uuid(),
            entity_id: Some(doc.id.as_uuid()),
            classification: hesabix_plugin_sdk::ClassificationLevel::Internal,
            sink: hesabix_plugin_sdk::DataSink::UiList,
            payload: serde_json::json!({ "code": canonical_code, "server_seq": server_seq }),
        },
        &tenant.meta.request_id,
        tenant.meta.locale,
    )
    .await?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            serde_json::json!({ "id": doc.id, "code": canonical_code, "server_seq": server_seq }),
            tenant.meta.request_id,
        )),
    ))
}

async fn trial_balance_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<TrialBalanceRowDto>>>, AppError> {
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
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows, tenant.meta.request_id)))
}
#[derive(Deserialize)]
struct KardexCalcRequest {
    product_id: ProductId,
    method: InventoryValuationMethod,
    negative_policy: Option<InventoryNegativePolicy>,
    movements: Vec<StockMovement>,
}

async fn kardex_calc_handler(
    tenant: Tenant,
    Json(req): Json<KardexCalcRequest>,
) -> Result<Json<ApiSuccess<hesabix_core::inventory::KardexResult>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let res = compute_kardex(
        req.product_id,
        req.method,
        req.negative_policy
            .unwrap_or(InventoryNegativePolicy::Block),
        2,
        CurrencyRounding::HalfAwayFromZero,
        &req.movements,
    )
    .map_err(|e| AppError::from_domain(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(res, tenant.meta.request_id)))
}

#[utoipa::path(post, path = "/api/v2/sync/push", request_body = SyncPushRequest, responses((status = 200, body = SyncPushResponse)))]
async fn sync_push_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<SyncPushRequest>,
) -> Result<Json<ApiSuccess<SyncPushResponse>>, AppError> {
    let dev_id = req.device_id;
    let mut res = apply_push_batch(
        &state,
        &tenant.ctx,
        req,
        &tenant.meta.request_id,
        tenant.meta.locale,
    )
    .await?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let synced_at = repos::record_sync_client_heartbeat(
        &mut tx,
        repos::SyncClientHeartbeat {
            device_id: dev_id,
            user_id: tenant.ctx.user_id,
            client_name: tenant.client_name.as_deref(),
            platform: tenant.client_platform.as_deref(),
            server_seq: res.head_seq,
            is_push: true,
            is_pull: false,
        },
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    res.last_sync_at = Some(synced_at);
    Ok(Json(ApiSuccess::new(res, tenant.meta.request_id)))
}

#[derive(Deserialize)]
struct PullQuery {
    after_seq: Option<i64>,
    limit: Option<i64>,
    device_id: Option<DeviceId>,
}

#[utoipa::path(get, path = "/api/v2/sync/pull", responses((status = 200, body = SyncPullResponse)))]
async fn sync_pull_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<PullQuery>,
) -> Result<Json<ApiSuccess<SyncPullResponse>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (events, next_seq, has_more) =
        sync_changelog::pull_events(&mut tx, q.after_seq.unwrap_or(0), q.limit.unwrap_or(500))
            .await
            .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let last_sync_at = if let Some(dev_id) = q.device_id.or(tenant.device_id) {
        Some(
            repos::record_sync_client_heartbeat(
                &mut tx,
                repos::SyncClientHeartbeat {
                    device_id: dev_id,
                    user_id: tenant.ctx.user_id,
                    client_name: tenant.client_name.as_deref(),
                    platform: tenant.client_platform.as_deref(),
                    server_seq: next_seq,
                    is_push: false,
                    is_pull: true,
                },
            )
            .await
            .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?,
        )
    } else {
        None
    };
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        SyncPullResponse {
            events,
            next_seq,
            has_more,
            server_time: Utc::now(),
            last_sync_at,
        },
        tenant.meta.request_id,
    )))
}

async fn sync_bootstrap_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<SyncBootstrapResponse>>, AppError> {
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let (snapshot_seq, collections) = repos::bootstrap_snapshot(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if let Some(dev_id) = tenant.device_id {
        let _ = repos::record_sync_client_heartbeat(
            &mut tx,
            repos::SyncClientHeartbeat {
                device_id: dev_id,
                user_id: tenant.ctx.user_id,
                client_name: tenant.client_name.as_deref(),
                platform: tenant.client_platform.as_deref(),
                server_seq: snapshot_seq,
                is_push: false,
                is_pull: true,
            },
        )
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        SyncBootstrapResponse {
            business_id: tenant.ctx.business_id,
            snapshot_seq,
            collections,
            server_time: Utc::now(),
        },
        tenant.meta.request_id,
    )))
}

async fn list_sync_clients_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<SyncClientStatusDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageSync)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let list = repos::list_sync_clients(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(list, tenant.meta.request_id)))
}

async fn get_my_sync_status_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<SyncClientStatusDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let Some(dev_id) = tenant.device_id else {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "DEVICE_ID_REQUIRED",
            hesabix_proto::i18n::MessageKey::ValidationError,
            "device ID is required (JWT dev claim or X-Device-Id header)",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    };
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_sync_client(&mut tx, dev_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| {
            AppError::from_db(
                hesabix_db_pg::DbError::NotFound("client device has not synced yet".to_owned()),
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

async fn get_sync_client_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(device_id): Path<DeviceId>,
) -> Result<Json<ApiSuccess<SyncClientStatusDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let item = repos::get_sync_client(&mut tx, device_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| {
            AppError::from_db(
                hesabix_db_pg::DbError::NotFound("client device not found".to_owned()),
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(item, tenant.meta.request_id)))
}

async fn list_conflicts_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<SyncConflictDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageSync)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let list = repos::list_open_conflicts(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(list, tenant.meta.request_id)))
}

async fn resolve_conflict_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<ConflictId>,
    Json(body): Json<ResolveConflictRequest>,
) -> Result<Json<ApiSuccess<serde_json::Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageSync)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let ok = repos::resolve_conflict(
        &mut tx,
        id,
        tenant.ctx.user_id,
        body.resolution,
        body.note.as_deref(),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !ok {
        return Err(AppError::from_db(
            hesabix_db_pg::DbError::NotFound("conflict not found or already resolved".to_owned()),
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "resolved": true, "id": id }),
        tenant.meta.request_id,
    )))
}

/// Lightweight tenant-scoped SSE wake stream carrying ONLY `{ business_id, server_seq }`.
async fn sync_events_sse(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let biz_id = tenant.ctx.business_id;
    let rx = state.wake_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(move |item| match item {
        Ok(hint) if hint.business_id == biz_id => serde_json::to_string(&hint)
            .ok()
            .map(|data| Ok(Event::default().event("sync_available").data(data))),
        _ => None,
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

fn server_hlc() -> Hlc {
    let ms = u64::try_from(Utc::now().timestamp_millis().max(0)).unwrap_or(0);
    Hlc::new(ms, 0, 0)
}

async fn list_plugins_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
) -> Json<ApiSuccess<Vec<hesabix_plugin_sdk::PluginManifest>>> {
    Json(ApiSuccess::new((*state.plugins).clone(), meta.request_id))
}

async fn openapi_json_handler() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

async fn me_handler(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<ApiSuccess<UserSummaryDto>>, AppError> {
    let user = repos::find_user_by_id(&state.db, auth.principal.user_id)
        .await
        .map_err(|e| AppError::from_db(e, &auth.meta.request_id, auth.meta.locale))?
        .ok_or_else(|| {
            AppError::from_auth(
                hesabix_auth::AuthError::InvalidToken,
                &auth.meta.request_id,
                auth.meta.locale,
            )
        })?;
    Ok(Json(ApiSuccess::new(
        UserSummaryDto {
            id: user.id,
            email: user.email,
            mobile: user.mobile,
            first_name: user.first_name,
            last_name: user.last_name,
            created_at: user.created_at,
        },
        auth.meta.request_id,
    )))
}

async fn logout_handler(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if let Some(fam) = auth.session_family_id {
        repos::revoke_refresh_family(&state.db, fam)
            .await
            .map_err(|e| AppError::from_db(e, &auth.meta.request_id, auth.meta.locale))?;
    }
    let mut resp = Json(ApiSuccess::new(
        serde_json::json!({ "logged_out": true }),
        auth.meta.request_id,
    ))
    .into_response();
    append_clear_auth_cookies(resp.headers_mut(), is_https_request(&headers));
    Ok(resp)
}

async fn list_businesses_handler(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<ApiSuccess<Vec<BusinessDto>>>, AppError> {
    let items = repos::list_user_businesses(&state.db, auth.principal.user_id)
        .await
        .map_err(|e| AppError::from_db(e, &auth.meta.request_id, auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, auth.meta.request_id)))
}

async fn list_fiscal_years_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<FiscalYearDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_fiscal_years(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn list_warehouses_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<WarehouseDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_warehouses(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

#[derive(Deserialize)]
struct ListDocumentsQuery {
    code: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn list_documents_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<ListDocumentsQuery>,
) -> Result<Json<ApiSuccess<Vec<DocumentSummaryDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadAccounting)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_documents(
        &mut tx,
        q.code.as_deref(),
        q.limit.unwrap_or(50),
        q.offset.unwrap_or(0),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn post_invoice_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<PostInvoiceRequest>,
) -> Result<(StatusCode, Json<ApiSuccess<PostInvoiceResponse>>), AppError> {
    if tenant.ctx.require(PermissionFlag::WriteInvoices).is_err() {
        tenant
            .ctx
            .require(PermissionFlag::WriteAccounting)
            .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    }
    let currency = repos::find_currency_by_id(&state.db, req.currency_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| {
            AppError::from_db(
                hesabix_db_pg::DbError::NotFound("currency not found".to_owned()),
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let fy = repos::find_fiscal_year_by_id(&mut tx, req.fiscal_year_id)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| {
            AppError::from_db(
                hesabix_db_pg::DbError::NotFound("fiscal year not found".to_owned()),
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let mut resolved_lines = req.lines;
    if let Some(tax_pct) = req.default_tax_rate_percent {
        let mode = req
            .default_tax_mode
            .unwrap_or(hesabix_core::tax::TaxMode::Exclusive);
        for line in &mut resolved_lines {
            if line.tax.value().is_zero() {
                let calc =
                    hesabix_core::tax::compute_line_tax(&hesabix_core::tax::TaxCalculationInput {
                        quantity: line.quantity,
                        unit_price: line.unit_price,
                        discount: line.discount,
                        tax_rate_percent: tax_pct,
                        mode,
                        decimal_places: currency.decimal_places,
                        rounding: currency.rounding_strategy,
                    })
                    .map_err(|e| {
                        AppError::from_domain(e, &tenant.meta.request_id, tenant.meta.locale)
                    })?;
                line.tax = calc.tax_amount;
                if mode == hesabix_core::tax::TaxMode::Inclusive {
                    let net_unit = calc
                        .taxable_base
                        .value()
                        .checked_add(calc.discount_amount.value())
                        .and_then(|v| v.checked_div(line.quantity.value()))
                        .unwrap_or(line.unit_price.value());
                    line.unit_price = Money::from_decimal(net_unit)
                        .round_dp_with(currency.decimal_places, currency.rounding_strategy);
                }
            }
        }
    }

    let input = InvoiceInput {
        document_id: req.document_id.unwrap_or_else(DocumentId::new_v7),
        business_id: tenant.ctx.business_id,
        fiscal_year_id: req.fiscal_year_id,
        base_decimal_places: currency.decimal_places,
        currency,
        is_multi_currency: req.is_multi_currency.unwrap_or(false),
        exchange_rate: req.exchange_rate.unwrap_or(ExchangeRate::ONE),
        created_by_user_id: tenant.ctx.user_id,
        person_id: req.person_id,
        salesperson_id: req.salesperson_id,
        project_id: req.project_id,
        kind: req.kind,
        document_date: req.document_date,
        provisional_code: req.provisional_code,
        lines: resolved_lines,
        installment_interest: req.installment_interest.unwrap_or(Money::ZERO),
        commission_amount: req.commission_amount.unwrap_or(Money::ZERO),
        description: req.description,
    };
    let (doc, totals) = build_invoice_posting(&input, &req.accounts, &fy)
        .map_err(|e| AppError::from_domain(e, &tenant.meta.request_id, tenant.meta.locale))?;
    crate::handlers_plugins::dispatch_tenant_event(
        &state,
        &mut tx,
        hesabix_plugin_sdk::PluginEvent {
            event_name: "before_invoice_post".to_owned(),
            business_id: tenant.ctx.business_id.as_uuid(),
            entity_id: Some(doc.id.as_uuid()),
            classification: hesabix_plugin_sdk::ClassificationLevel::Internal,
            sink: hesabix_plugin_sdk::DataSink::UiList,
            payload: serde_json::json!({ "kind": format!("{:?}", req.kind), "payable": totals.total_payable.to_string() }),
        },
        &tenant.meta.request_id,
        tenant.meta.locale,
    )
    .await?;
    let (code, server_seq) = repos::insert_posted_document(&mut tx, &doc, server_hlc())
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;

    let rate = input.exchange_rate.value();
    let taxable_base = (totals.net.value() * rate).normalize().to_string();
    let tax_base_str = (totals.tax.value() * rate).normalize().to_string();
    let (out_vat, in_vat) = match req.kind {
        hesabix_core::invoice::InvoiceKind::Sales
        | hesabix_core::invoice::InvoiceKind::SalesReturn => (tax_base_str.as_str(), "0"),
        hesabix_core::invoice::InvoiceKind::Purchase
        | hesabix_core::invoice::InvoiceKind::PurchaseReturn => ("0", tax_base_str.as_str()),
        _ => ("0", "0"),
    };
    let extra = serde_json::json!({
        "taxable_base": taxable_base,
        "output_vat_base": out_vat,
        "input_vat_base": in_vat,
    });
    repos::update_document_extra_info(&mut tx, doc.id, &extra)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    crate::handlers_plugins::dispatch_tenant_event(
        &state,
        &mut tx,
        hesabix_plugin_sdk::PluginEvent {
            event_name: "after_invoice_post".to_owned(),
            business_id: tenant.ctx.business_id.as_uuid(),
            entity_id: Some(doc.id.as_uuid()),
            classification: hesabix_plugin_sdk::ClassificationLevel::Internal,
            sink: hesabix_plugin_sdk::DataSink::UiList,
            payload: serde_json::json!({ "code": code, "server_seq": server_seq }),
        },
        &tenant.meta.request_id,
        tenant.meta.locale,
    )
    .await?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            PostInvoiceResponse {
                document_id: doc.id,
                code,
                server_seq,
                totals,
            },
            tenant.meta.request_id,
        )),
    ))
}

async fn account_ledger_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(account_id): Path<AccountId>,
    Query(page): Query<PageRequest>,
) -> Result<Json<ApiSuccess<Vec<AccountLedgerRowDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = repos::account_ledger(
        &mut tx,
        account_id,
        page.limit.unwrap_or(100),
        page.offset.unwrap_or(0),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows, tenant.meta.request_id)))
}

async fn list_categories_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<CategoryDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_categories(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_category_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<CategoryDto>,
) -> Result<(StatusCode, Json<ApiSuccess<CategoryDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = CategoryId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_category(&mut tx, &dto)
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

async fn list_person_groups_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<PersonGroupDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadPersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_person_groups(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_person_group_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<PersonGroupDto>,
) -> Result<(StatusCode, Json<ApiSuccess<PersonGroupDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WritePersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = PersonGroupId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_person_group(&mut tx, &dto)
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

async fn list_bank_accounts_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<BankAccountDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_bank_accounts(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_bank_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<BankAccountDto>,
) -> Result<(StatusCode, Json<ApiSuccess<BankAccountDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = BankAccountId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_bank_account(&mut tx, &dto)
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

async fn list_cash_registers_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<CashRegisterDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_cash_registers(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_cash_register_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<CashRegisterDto>,
) -> Result<(StatusCode, Json<ApiSuccess<CashRegisterDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = CashRegisterId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_cash_register(&mut tx, &dto)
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

async fn list_petty_cash_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<PettyCashDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_petty_cash(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_petty_cash_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<PettyCashDto>,
) -> Result<(StatusCode, Json<ApiSuccess<PettyCashDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = PettyCashId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_petty_cash(&mut tx, &dto)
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

async fn list_checks_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<CheckDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_checks(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_check_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<CheckDto>,
) -> Result<(StatusCode, Json<ApiSuccess<CheckDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = CheckId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let created = repos::create_check(&mut tx, &dto)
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

async fn update_check_status_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<CheckId>,
    Json(req): Json<UpdateCheckStatusRequest>,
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
    let ok = repos::update_check_status(&mut tx, id, req.status)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !ok {
        return Err(AppError::from_db(
            hesabix_db_pg::DbError::NotFound("check not found".to_owned()),
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    Ok(Json(ApiSuccess::new(
        serde_json::json!({ "updated": true, "id": id }),
        tenant.meta.request_id,
    )))
}

async fn list_warehouse_docs_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(page): Query<PageRequest>,
) -> Result<Json<ApiSuccess<Vec<WarehouseDocDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let items = repos::list_warehouse_documents(&mut tx, page.limit.unwrap_or(50))
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(items, tenant.meta.request_id)))
}

async fn create_warehouse_doc_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(mut dto): Json<WarehouseDocDto>,
) -> Result<(StatusCode, Json<ApiSuccess<WarehouseDocDto>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteInventory)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if dto.id.as_uuid().is_nil() {
        dto.id = WarehouseDocumentId::new_v7();
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;

    // Enforce InventoryNegativePolicy::Block via DB-backed FIFO/LIFO/WA Kardex for outbound docs.
    if matches!(
        dto.doc_type,
        hesabix_core::entities::WarehouseDocType::Issue
            | hesabix_core::entities::WarehouseDocType::ProductionOut
    ) {
        let (neg_policy, method) = repos::get_inventory_policy_and_method(&mut tx)
            .await
            .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
        if neg_policy == InventoryNegativePolicy::Block {
            let mut lines_by_product: std::collections::BTreeMap<
                hesabix_core::ids::ProductId,
                Vec<&hesabix_proto::accounting::WarehouseDocLineDto>,
            > = std::collections::BTreeMap::new();
            for line in &dto.lines {
                lines_by_product
                    .entry(line.product_id)
                    .or_default()
                    .push(line);
            }
            for (product_id, product_lines) in lines_by_product {
                repos::lock_product_for_stock(&mut tx, product_id)
                    .await
                    .map_err(|e| {
                        AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale)
                    })?;
                let mut moves =
                    repos::list_product_stock_movements(&mut tx, product_id, dto.warehouse_id_from)
                        .await
                        .map_err(|e| {
                            AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale)
                        })?;
                for line in product_lines {
                    moves.push(StockMovement {
                        date: dto.document_date,
                        product_id: line.product_id,
                        quantity_delta: hesabix_core::money::Quantity::from_decimal(
                            -line.quantity.value(),
                        ),
                        unit_cost_base: line.unit_cost_base,
                        reference: "PENDING".to_owned(),
                    });
                }
                compute_kardex(
                    product_id,
                    method,
                    neg_policy,
                    2,
                    CurrencyRounding::HalfAwayFromZero,
                    &moves,
                )
                .map_err(|e| {
                    AppError::from_domain(e, &tenant.meta.request_id, tenant.meta.locale)
                })?;
            }
        }
    }

    let created = repos::create_warehouse_document(&mut tx, tenant.ctx.user_id, &dto)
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

async fn pnl_report_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<PnlReportDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let report = repos::pnl_report(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(report, tenant.meta.request_id)))
}

async fn balance_sheet_report_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<BalanceSheetReportDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let report = repos::balance_sheet_report(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(report, tenant.meta.request_id)))
}
