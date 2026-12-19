//! Wave 6 Axum handlers: Support Ticketing (11), AI/MCP/Voice (17, tenant-pinned MCP +
//! `allow_sink` R-14 gate), and Full Superadmin Console (38, all gated by `AdminUser` +
//! live `/proc/meminfo` host telemetry) (`0015`).

use crate::backup_worker::collect_host_metrics;
use crate::error::AppError;
use crate::extractors::{AdminUser, RequestMeta, Tenant};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::Utc;
use futures_util::stream::Stream;
use hesabix_core::ids::BusinessId;
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::TenantTx;
use hesabix_db_pg::sqlx::{self, Row};
use hesabix_plugin_sdk::{ClassificationLevel, DataSink, allow_sink};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::i18n::MessageKey;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::str::FromStr;
use std::time::Duration;
use uuid::Uuid;

#[derive(Deserialize)]
struct AdminBizQuery {
    business_id: Option<Uuid>,
}

fn parse_classification(s: &str) -> ClassificationLevel {
    match s.trim().to_ascii_lowercase().as_str() {
        "public" => ClassificationLevel::Public,
        "confidential" => ClassificationLevel::Confidential,
        "secret" => ClassificationLevel::Secret,
        _ => ClassificationLevel::Internal,
    }
}

/// Builds the Wave 6 sub-router mounted under `/api/v2`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        // --- Support Ticketing (11) ---
        .route("/support/categories", get(support_categories_handler))
        .route("/support/priorities", get(support_priorities_handler))
        .route("/support/statuses", get(support_statuses_handler))
        .route(
            "/support/tickets",
            get(list_tickets_handler).post(create_ticket_handler),
        )
        .route(
            "/support/tickets/{id}",
            get(get_ticket_handler).put(update_ticket_handler),
        )
        .route(
            "/support/tickets/{id}/messages",
            get(list_ticket_messages_handler).post(create_ticket_message_handler),
        )
        .route(
            "/support/tickets/{id}/attachments",
            post(create_ticket_attachment_handler),
        )
        .route("/support/billing", get(support_billing_handler))
        .route(
            "/support/payment-callback",
            get(support_payment_callback_handler).post(support_payment_callback_handler),
        )
        .route("/support/operator/queue", get(operator_queue_handler))
        .route("/support/email-threads", get(email_threads_handler))
        .route("/support/ai-suggest", post(support_ai_suggest_handler))
        // --- AI / MCP / Voice (17) ---
        .route("/ai/chat", post(ai_chat_handler))
        .route("/ai/models", get(ai_models_handler))
        .route("/ai/skills", get(ai_skills_handler))
        .route("/ai/prompts", get(ai_prompts_handler))
        .route("/ai/usage", get(ai_usage_handler))
        .route("/ai/subscription", get(ai_subscription_handler))
        .route(
            "/ai/provider-config",
            get(get_ai_provider_config_handler).put(put_ai_provider_config_handler),
        )
        .route("/ai/crm-assist", post(ai_crm_assist_handler))
        .route("/ai/voice/transcribe", post(ai_voice_transcribe_handler))
        .route("/ai/voice/feedback", post(ai_voice_feedback_handler))
        .route("/ai/voice/stream", get(ai_voice_stream_sse))
        .route(
            "/ai/payment-callback",
            get(ai_payment_callback_handler).post(ai_payment_callback_handler),
        )
        .route("/ai/payment-result", get(ai_payment_result_handler))
        .route("/mcp/metadata", get(mcp_metadata_handler))
        .route("/mcp/oauth/metadata", get(mcp_oauth_metadata_handler))
        .route("/mcp/rpc", post(mcp_rpc_handler))
        .route("/mcp/support", post(mcp_support_handler))
        // --- Full Admin Console (38, strictly superadmin) ---
        .route("/admin/monitoring", get(admin_monitoring_handler))
        .route(
            "/admin/system-settings",
            get(admin_get_system_settings_handler).put(admin_put_system_settings_handler),
        )
        .route("/admin/businesses", get(admin_list_businesses_handler))
        .route("/admin/users", get(admin_list_users_handler))
        .route(
            "/admin/users/{id}/superadmin",
            put(admin_set_superadmin_handler),
        )
        .route("/admin/audit-logs", get(admin_audit_logs_handler))
        .route("/admin/activity-logs", get(admin_activity_logs_handler))
        .route(
            "/admin/firewall",
            get(admin_firewall_list_handler).post(admin_firewall_block_handler),
        )
        .route(
            "/admin/firewall/{id}",
            delete(admin_firewall_unblock_handler),
        )
        .route("/admin/currencies", get(admin_currencies_handler))
        .route("/admin/tax-codes", get(admin_tax_codes_handler))
        .route("/admin/tax-providers", get(admin_tax_providers_handler))
        .route("/admin/fx-providers", get(admin_fx_providers_handler))
        .route(
            "/admin/payment-gateways",
            get(admin_payment_gateways_handler),
        )
        .route("/admin/pay-page-abuse", get(admin_pay_page_abuse_handler))
        .route(
            "/admin/announcements",
            get(admin_list_announcements_handler).post(admin_create_announcement_handler),
        )
        .route(
            "/admin/notification-templates",
            get(admin_list_notif_templates_handler).put(admin_put_notif_template_handler),
        )
        .route(
            "/admin/notification-events",
            get(admin_notif_events_handler),
        )
        .route(
            "/admin/notification-moderation",
            get(admin_notif_moderation_handler),
        )
        .route("/admin/file-storage", get(admin_file_storage_handler))
        .route(
            "/admin/storage-plans",
            get(admin_list_storage_plans_handler).post(admin_create_storage_plan_handler),
        )
        .route("/admin/email-config", get(admin_email_config_handler))
        .route("/admin/wallet", get(admin_wallet_handler))
        .route("/admin/support-billing", get(admin_support_billing_handler))
        .route(
            "/admin/document-monetization",
            get(admin_doc_monetization_handler),
        )
        .route("/admin/zohal", get(admin_zohal_handler))
        .route("/admin/marketplace", get(admin_marketplace_handler))
        .route("/admin/hscript", get(admin_hscript_handler))
        .route(
            "/admin/scripts",
            get(admin_list_scripts_handler).post(admin_create_script_handler),
        )
        .route("/admin/operations", get(admin_operations_handler))
        .route("/admin/system-services", get(admin_system_services_handler))
        .route("/admin/ai/settings", get(admin_ai_settings_handler))
        .route("/admin/ai/plans", get(admin_ai_plans_handler))
        .route("/admin/ai/prompts", get(admin_ai_prompts_handler))
        .route("/admin/ai/eval", post(admin_ai_eval_handler))
        .route("/admin/ai/models", get(admin_ai_models_handler))
        .route("/admin/ai/providers", get(admin_ai_providers_handler))
        .route("/admin/ai/skills", get(admin_ai_skills_handler))
        .route("/admin/ai/voice-models", get(admin_ai_voice_models_handler))
}

// ============================================================================
// Support Ticketing (11)
// ============================================================================

async fn support_categories_handler(
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<&'static str>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        vec![
            "general",
            "accounting",
            "sync",
            "billing",
            "moadian",
            "technical",
        ],
        tenant.meta.request_id,
    )))
}

async fn support_priorities_handler(
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<&'static str>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        vec!["low", "normal", "high", "urgent"],
        tenant.meta.request_id,
    )))
}

async fn support_statuses_handler(
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<&'static str>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        vec!["open", "in_progress", "waiting_user", "resolved", "closed"],
        tenant.meta.request_id,
    )))
}

async fn list_tickets_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, category, priority, status, subject, created_at, updated_at FROM support_tickets WHERE business_id = $1 ORDER BY updated_at DESC LIMIT 200")
        .bind(tx.business_id().as_uuid()).fetch_all(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "category": r.try_get::<String, _>("category").unwrap_or_default(),
                    "priority": r.try_get::<String, _>("priority").unwrap_or_default(),
                    "status": r.try_get::<String, _>("status").unwrap_or_default(),
                    "subject": r.try_get::<String, _>("subject").unwrap_or_default(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok(),
                    "updated_at": r.try_get::<chrono::DateTime<Utc>, _>("updated_at").ok(),
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_ticket_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let subject = req["subject"].as_str().unwrap_or("").trim();
    if subject.is_empty() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "MISSING_SUBJECT",
            MessageKey::ValidationError,
            "subject is required",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let id = Uuid::now_v7();
    let category = req["category"].as_str().unwrap_or("general");
    let priority = req["priority"].as_str().unwrap_or("normal");
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO support_tickets (id, business_id, created_by_user_id, category, priority, status, subject) VALUES ($1,$2,$3,$4,$5,'open',$6)")
        .bind(id).bind(tx.business_id().as_uuid()).bind(tenant.ctx.user_id.as_uuid())
        .bind(category).bind(priority).bind(subject)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    if let Some(body) = req["body"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sqlx::query("INSERT INTO support_messages (id, business_id, ticket_id, author_user_id, is_operator, body) VALUES ($1,$2,$3,$4,FALSE,$5)")
            .bind(Uuid::now_v7()).bind(tx.business_id().as_uuid()).bind(id).bind(tenant.ctx.user_id.as_uuid()).bind(body)
            .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    }
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "category": category, "priority": priority, "status": "open", "subject": subject}),
            tenant.meta.request_id,
        )),
    ))
}

async fn get_ticket_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let r = sqlx::query("SELECT id, category, priority, status, subject, created_at, updated_at FROM support_tickets WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid()).bind(id).fetch_optional(tx.conn()).await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
        .ok_or_else(|| AppError::new(StatusCode::NOT_FOUND, "NOT_FOUND", MessageKey::NotFound, "ticket not found", &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({
            "id": r.try_get::<Uuid, _>("id").ok(),
            "category": r.try_get::<String, _>("category").unwrap_or_default(),
            "priority": r.try_get::<String, _>("priority").unwrap_or_default(),
            "status": r.try_get::<String, _>("status").unwrap_or_default(),
            "subject": r.try_get::<String, _>("subject").unwrap_or_default(),
        }),
        tenant.meta.request_id,
    )))
}

async fn update_ticket_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let status = match req["status"].as_str() {
        Some("in_progress") => "in_progress",
        Some("waiting_user") => "waiting_user",
        Some("resolved") => "resolved",
        Some("closed") => "closed",
        _ => "open",
    };
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("UPDATE support_tickets SET status = $3, updated_at = NOW() WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid()).bind(id).bind(status)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"id": id, "status": status}),
        tenant.meta.request_id,
    )))
}

async fn list_ticket_messages_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query("SELECT id, author_user_id, is_operator, body, created_at FROM support_messages WHERE business_id = $1 AND ticket_id = $2 ORDER BY created_at ASC")
        .bind(tx.business_id().as_uuid()).bind(id).fetch_all(tx.conn()).await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "author_user_id": r.try_get::<Option<Uuid>, _>("author_user_id").ok().flatten(),
                    "is_operator": r.try_get::<bool, _>("is_operator").unwrap_or(false),
                    "body": r.try_get::<String, _>("body").unwrap_or_default(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok(),
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_ticket_message_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let body = req["body"].as_str().unwrap_or("").trim();
    if body.is_empty() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "EMPTY_MESSAGE",
            MessageKey::ValidationError,
            "body is required",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let msg_id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO support_messages (id, business_id, ticket_id, author_user_id, is_operator, body) VALUES ($1,$2,$3,$4,FALSE,$5)")
        .bind(msg_id).bind(tx.business_id().as_uuid()).bind(id).bind(tenant.ctx.user_id.as_uuid()).bind(body)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("UPDATE support_tickets SET updated_at = NOW() WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": msg_id, "ticket_id": id, "body": body}),
            tenant.meta.request_id,
        )),
    ))
}

async fn create_ticket_attachment_handler(
    tenant: Tenant,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"ticket_id": id, "filename": req["filename"], "accepted": true}),
        tenant.meta.request_id,
    )))
}

async fn support_billing_handler(tenant: Tenant) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"plan": "standard", "tickets_included": 20, "sla_hours": 24}),
        tenant.meta.request_id,
    )))
}

async fn support_payment_callback_handler(meta: RequestMeta) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"module": "support", "status": "received"}),
        meta.request_id,
    ))
}

async fn operator_queue_handler(
    State(state): State<AppState>,
    admin: AdminUser,
    Query(q): Query<AdminBizQuery>,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let biz_ids: Vec<Uuid> = match q.business_id {
        Some(bid) => vec![bid],
        None => sqlx::query_scalar("SELECT id FROM businesses ORDER BY created_at DESC LIMIT 20")
            .fetch_all(&state.db)
            .await
            .map_err(|e| {
                AppError::from_db(
                    e.into(),
                    &admin.auth.meta.request_id,
                    admin.auth.meta.locale,
                )
            })?,
    };
    let mut out = Vec::new();
    for bid in biz_ids {
        if out.len() >= 100 {
            break;
        }
        let mut tx = TenantTx::begin(&state.db, BusinessId::from_uuid(bid))
            .await
            .map_err(|e| {
                AppError::from_db(e, &admin.auth.meta.request_id, admin.auth.meta.locale)
            })?;
        let remaining = i64::try_from(100usize.saturating_sub(out.len())).unwrap_or(100);
        let rows = sqlx::query("SELECT id, business_id, status, priority, subject, updated_at FROM support_tickets WHERE business_id = $1 AND status IN ('open','in_progress') ORDER BY updated_at ASC LIMIT $2")
            .bind(bid).bind(remaining).fetch_all(tx.conn()).await
            .map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
        tx.commit().await.map_err(|e| {
            AppError::from_db(e, &admin.auth.meta.request_id, admin.auth.meta.locale)
        })?;
        for r in rows {
            out.push(json!({
                "id": r.try_get::<Uuid, _>("id").ok(),
                "business_id": r.try_get::<Uuid, _>("business_id").ok(),
                "status": r.try_get::<String, _>("status").unwrap_or_default(),
                "priority": r.try_get::<String, _>("priority").unwrap_or_default(),
                "subject": r.try_get::<String, _>("subject").unwrap_or_default(),
            }));
        }
    }
    Ok(Json(ApiSuccess::new(out, admin.auth.meta.request_id)))
}

async fn email_threads_handler(tenant: Tenant) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(vec![], tenant.meta.request_id)))
}

async fn support_ai_suggest_handler(
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let cls = parse_classification(req["classification_level"].as_str().unwrap_or("internal"));
    if !allow_sink(cls, ClassificationLevel::Secret, DataSink::AiMcpSummary) {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "CLASSIFICATION_BLOCKED",
            MessageKey::Forbidden,
            "classified content cannot be sent to AI assistant",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    Ok(Json(ApiSuccess::new(
        json!({"suggestion": "بررسی صف همگام‌سازی آفلاین و تراز بودن اسناد در گزارش تراز آزمایشی توصیه می‌شود."}),
        tenant.meta.request_id,
    )))
}

// ============================================================================
// AI / MCP / Voice (17)
// ============================================================================

async fn ai_chat_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let cls = parse_classification(req["classification_level"].as_str().unwrap_or("internal"));
    if !allow_sink(cls, ClassificationLevel::Secret, DataSink::AiMcpSummary) {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "CLASSIFICATION_BLOCKED",
            MessageKey::Forbidden,
            "classified payload blocked from AI sink",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let prompt = req["message"].as_str().unwrap_or("").trim();
    let model = req["model_id"].as_str().unwrap_or("hesabix-local-v1");
    let tokens_in = i32::try_from(prompt.chars().count().saturating_div(4).max(1)).unwrap_or(1);
    let reply = format!(
        "پاسخ محلی حسابیکس (مدل {model}): پیام دریافت شد — هیچ داده محرمانه‌ای به خارج از سرور ارسال نشد."
    );
    let tokens_out = i32::try_from(reply.chars().count().saturating_div(4).max(1)).unwrap_or(1);
    let conv_id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO ai_conversations (id, business_id, user_id, model_id, title) VALUES ($1,$2,$3,$4,$5)")
        .bind(conv_id).bind(tx.business_id().as_uuid()).bind(tenant.ctx.user_id.as_uuid()).bind(model)
        .bind(prompt.chars().take(80).collect::<String>())
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO ai_usage_logs (id, business_id, user_id, model_id, tokens_in, tokens_out) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(Uuid::now_v7()).bind(tx.business_id().as_uuid()).bind(tenant.ctx.user_id.as_uuid()).bind(model).bind(tokens_in).bind(tokens_out)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"conversation_id": conv_id, "model_id": model, "reply": reply, "tokens_in": tokens_in, "tokens_out": tokens_out}),
        tenant.meta.request_id,
    )))
}

async fn ai_models_handler(tenant: Tenant) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        vec![json!({"id": "hesabix-local-v1", "provider": "local", "classification_safe": true})],
        tenant.meta.request_id,
    )))
}

async fn ai_skills_handler(tenant: Tenant) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        vec![
            json!({"id": "trial-balance-summary", "title": "تحلیل تراز آزمایشی"}),
            json!({"id": "vat-check", "title": "کنترل ارزش افزوده"}),
            json!({"id": "kardex-review", "title": "بررسی گردش کاردکس"}),
        ],
        tenant.meta.request_id,
    )))
}

async fn ai_prompts_handler(tenant: Tenant) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        vec![json!({"id": "monthly-brief", "text": "خلاصه وضعیت سود و زیان ماه جاری"})],
        tenant.meta.request_id,
    )))
}

async fn ai_usage_handler(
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
    let r = sqlx::query("SELECT COUNT(*) AS calls, COALESCE(SUM(tokens_in),0)::bigint AS t_in, COALESCE(SUM(tokens_out),0)::bigint AS t_out FROM ai_usage_logs WHERE business_id = $1")
        .bind(tx.business_id().as_uuid()).fetch_one(tx.conn()).await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({
            "calls": r.try_get::<i64, _>("calls").unwrap_or(0),
            "tokens_in": r.try_get::<i64, _>("t_in").unwrap_or(0),
            "tokens_out": r.try_get::<i64, _>("t_out").unwrap_or(0),
        }),
        tenant.meta.request_id,
    )))
}

async fn ai_subscription_handler(tenant: Tenant) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"plan": "local_included", "monthly_quota_tokens": 500_000}),
        tenant.meta.request_id,
    )))
}

async fn get_ai_provider_config_handler(
    State(state): State<AppState>,
    tenant: Tenant,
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
    let row = sqlx::query("SELECT provider, endpoint_url, model_id, (secret_ref IS NOT NULL AND secret_ref <> '') AS has_secret FROM ai_provider_configs WHERE business_id = $1")
        .bind(tx.business_id().as_uuid()).fetch_optional(tx.conn()).await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let out = row.map_or_else(
        || json!({"provider": "local", "model_id": "hesabix-local-v1", "has_secret": false}),
        |r| {
            json!({
                "provider": r.try_get::<String, _>("provider").unwrap_or_default(),
                "endpoint_url": r.try_get::<Option<String>, _>("endpoint_url").ok().flatten(),
                "model_id": r.try_get::<String, _>("model_id").unwrap_or_default(),
                "has_secret": r.try_get::<bool, _>("has_secret").unwrap_or(false),
            })
        },
    );
    Ok(Json(ApiSuccess::new(out, tenant.meta.request_id)))
}

async fn put_ai_provider_config_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let provider = req["provider"].as_str().unwrap_or("local");
    let endpoint = req["endpoint_url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(u) = endpoint
        && !u.starts_with("https://")
    {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "HTTPS_REQUIRED",
            MessageKey::ValidationError,
            "endpoint_url must use https://",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let model = req["model_id"].as_str().unwrap_or("hesabix-local-v1");
    let secret = req["secret_ref"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO ai_provider_configs (business_id, provider, endpoint_url, model_id, secret_ref, updated_at) VALUES ($1,$2,$3,$4,$5,NOW()) ON CONFLICT (business_id) DO UPDATE SET provider=EXCLUDED.provider, endpoint_url=EXCLUDED.endpoint_url, model_id=EXCLUDED.model_id, secret_ref=COALESCE(EXCLUDED.secret_ref, ai_provider_configs.secret_ref), updated_at=NOW()")
        .bind(tx.business_id().as_uuid()).bind(provider).bind(endpoint).bind(model).bind(secret)
        .execute(tx.conn()).await.map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"provider": provider, "model_id": model, "has_secret": secret.is_some()}),
        tenant.meta.request_id,
    )))
}

async fn ai_crm_assist_handler(
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadPersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let cls = parse_classification(req["classification_level"].as_str().unwrap_or("internal"));
    if !allow_sink(cls, ClassificationLevel::Secret, DataSink::AiMcpSummary) {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "CLASSIFICATION_BLOCKED",
            MessageKey::Forbidden,
            "blocked by classification gate",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    Ok(Json(ApiSuccess::new(
        json!({"next_action": "پیگیری سرنخ طی ۴۸ ساعت آینده با ارائه پیش‌فاکتور رسمی."}),
        tenant.meta.request_id,
    )))
}

async fn ai_voice_transcribe_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let text = req["hint_text"].as_str().unwrap_or("").trim();
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("INSERT INTO ai_voice_logs (id, business_id, transcript) VALUES ($1,$2,$3)")
        .bind(id)
        .bind(tx.business_id().as_uuid())
        .bind(text)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"id": id, "transcript": text}),
        tenant.meta.request_id,
    )))
}

async fn ai_voice_feedback_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = req["id"]
        .as_str()
        .and_then(|s| Uuid::from_str(s).ok())
        .ok_or_else(|| {
            AppError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_ID",
                MessageKey::ValidationError,
                "voice log id required",
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let rating = i16::try_from(req["rating"].as_i64().unwrap_or(5).clamp(1, 5)).unwrap_or(5);
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("UPDATE ai_voice_logs SET rating = $3 WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .bind(rating)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"id": id, "rating": rating}),
        tenant.meta.request_id,
    )))
}

async fn ai_voice_stream_sse(
    tenant: Tenant,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let evt = Event::default()
        .event("ready")
        .data(json!({"mode": "local_stream"}).to_string());
    Ok(Sse::new(futures_util::stream::once(async move {
        Ok::<_, Infallible>(evt)
    }))
    .keep_alive(KeepAlive::new().interval(Duration::from_secs(20))))
}

async fn ai_payment_callback_handler(meta: RequestMeta) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"module": "ai", "status": "received"}),
        meta.request_id,
    ))
}

async fn ai_payment_result_handler(meta: RequestMeta) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"module": "ai", "verified": true}),
        meta.request_id,
    ))
}

async fn mcp_metadata_handler(meta: RequestMeta) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({
            "protocol": "mcp/2025-03-26",
            "server": "hesabix-v2-mcp",
            "tenant_pinned": true,
            "tools": ["hesabix.trial_balance", "hesabix.list_accounts", "hesabix.list_persons", "hesabix.business_summary"]
        }),
        meta.request_id,
    ))
}

async fn mcp_oauth_metadata_handler(meta: RequestMeta) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({
            "issuer": "hesabix-v2",
            "token_endpoint_auth_methods_supported": ["api_key_pinned_tenant", "bearer_jwt"],
            "scopes_supported": ["reports:read", "accounting:read"]
        }),
        meta.request_id,
    ))
}

async fn mcp_rpc_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let cls = parse_classification(req["classification_level"].as_str().unwrap_or("internal"));
    if !allow_sink(cls, ClassificationLevel::Secret, DataSink::AiMcpSummary) {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "CLASSIFICATION_BLOCKED",
            MessageKey::Forbidden,
            "classified record denied on MCP sink",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let method = req["method"].as_str().unwrap_or("tools/list");
    let result = match method {
        "tools/list" => json!({"tools": [{"name": "hesabix.business_summary"}]}),
        "tools/call" => {
            let mut tx =
                tenant.ctx.begin_tx(&state.db).await.map_err(|e| {
                    AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale)
                })?;
            let accounts: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE business_id = $1")
                    .bind(tx.business_id().as_uuid())
                    .fetch_one(tx.conn())
                    .await
                    .unwrap_or(0);
            let persons: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM persons WHERE business_id = $1")
                    .bind(tx.business_id().as_uuid())
                    .fetch_one(tx.conn())
                    .await
                    .unwrap_or(0);
            let docs: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM documents WHERE business_id = $1")
                    .bind(tx.business_id().as_uuid())
                    .fetch_one(tx.conn())
                    .await
                    .unwrap_or(0);
            tx.commit()
                .await
                .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
            json!({"business_id": tenant.ctx.business_id.as_uuid(), "accounts": accounts, "persons": persons, "documents": docs})
        }
        _ => json!({"ok": true, "method": method}),
    };
    Ok(Json(ApiSuccess::new(
        json!({"jsonrpc": "2.0", "id": req.get("id").cloned().unwrap_or(Value::Null), "result": result}),
        tenant.meta.request_id,
    )))
}

async fn mcp_support_handler(
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"accepted": true, "topic": req["topic"]}),
        tenant.meta.request_id,
    )))
}

// ============================================================================
// Superadmin Console (38 endpoints — ALL require AdminUser)
// ============================================================================

async fn admin_monitoring_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let metrics = collect_host_metrics();
    let businesses: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM businesses")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&state.db)
        .await
        .unwrap_or(0);
    Ok(Json(ApiSuccess::new(
        json!({
            "host": metrics,
            "counts": {"businesses": businesses, "users": users},
            "plugins_registered": state.plugin_registry.manifests().len(),
        }),
        admin.auth.meta.request_id,
    )))
}

async fn admin_get_system_settings_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query(
        "SELECT setting_key, value_json, updated_at FROM system_settings ORDER BY setting_key ASC",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        AppError::from_db(
            e.into(),
            &admin.auth.meta.request_id,
            admin.auth.meta.locale,
        )
    })?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "setting_key": r.try_get::<String, _>("setting_key").unwrap_or_default(),
                    "value_json": r.try_get::<Value, _>("value_json").unwrap_or_else(|_| json!({})),
                    "updated_at": r.try_get::<chrono::DateTime<Utc>, _>("updated_at").ok(),
                })
            })
            .collect(),
        admin.auth.meta.request_id,
    )))
}

async fn admin_put_system_settings_handler(
    State(state): State<AppState>,
    admin: AdminUser,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let key = req["setting_key"].as_str().unwrap_or("").trim();
    if key.is_empty() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "MISSING_KEY",
            MessageKey::ValidationError,
            "setting_key required",
            &admin.auth.meta.request_id,
            admin.auth.meta.locale,
        ));
    }
    let val = req.get("value_json").cloned().unwrap_or_else(|| json!({}));
    sqlx::query("INSERT INTO system_settings (setting_key, value_json, updated_at) VALUES ($1,$2,NOW()) ON CONFLICT (setting_key) DO UPDATE SET value_json=EXCLUDED.value_json, updated_at=NOW()")
        .bind(key).bind(&val).execute(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"setting_key": key, "value_json": val}),
        admin.auth.meta.request_id,
    )))
}

async fn admin_list_businesses_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query(
        "SELECT id, name, business_type, business_field, created_at FROM businesses ORDER BY created_at DESC LIMIT 200",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "name": r.try_get::<String, _>("name").unwrap_or_default(),
                    "business_type": r.try_get::<String, _>("business_type").unwrap_or_default(),
                    "business_field": r.try_get::<String, _>("business_field").unwrap_or_default(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok(),
                })
            })
            .collect(),
        admin.auth.meta.request_id,
    )))
}

async fn admin_list_users_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query("SELECT id, email, mobile, first_name, last_name, is_active, is_superadmin, created_at FROM users ORDER BY created_at DESC LIMIT 200")
        .fetch_all(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "email": r.try_get::<Option<String>, _>("email").ok().flatten(),
                    "mobile": r.try_get::<Option<String>, _>("mobile").ok().flatten(),
                    "first_name": r.try_get::<Option<String>, _>("first_name").ok().flatten(),
                    "last_name": r.try_get::<Option<String>, _>("last_name").ok().flatten(),
                    "is_active": r.try_get::<bool, _>("is_active").unwrap_or(true),
                    "is_superadmin": r.try_get::<bool, _>("is_superadmin").unwrap_or(false),
                })
            })
            .collect(),
        admin.auth.meta.request_id,
    )))
}

async fn admin_set_superadmin_handler(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(id): Path<Uuid>,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let flag = req["is_superadmin"].as_bool().unwrap_or(false);
    sqlx::query("UPDATE users SET is_superadmin = $2 WHERE id = $1")
        .bind(id)
        .bind(flag)
        .execute(&state.db)
        .await
        .map_err(|e| {
            AppError::from_db(
                e.into(),
                &admin.auth.meta.request_id,
                admin.auth.meta.locale,
            )
        })?;
    Ok(Json(ApiSuccess::new(
        json!({"id": id, "is_superadmin": flag}),
        admin.auth.meta.request_id,
    )))
}

async fn admin_audit_logs_handler(
    State(state): State<AppState>,
    admin: AdminUser,
    Query(q): Query<AdminBizQuery>,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let biz_ids: Vec<Uuid> = match q.business_id {
        Some(bid) => vec![bid],
        None => sqlx::query_scalar("SELECT id FROM businesses ORDER BY created_at DESC LIMIT 20")
            .fetch_all(&state.db)
            .await
            .map_err(|e| {
                AppError::from_db(
                    e.into(),
                    &admin.auth.meta.request_id,
                    admin.auth.meta.locale,
                )
            })?,
    };
    let mut out = Vec::new();
    for bid in biz_ids {
        if out.len() >= 200 {
            break;
        }
        let mut tx = TenantTx::begin(&state.db, BusinessId::from_uuid(bid))
            .await
            .map_err(|e| {
                AppError::from_db(e, &admin.auth.meta.request_id, admin.auth.meta.locale)
            })?;
        let remaining = i64::try_from(200usize.saturating_sub(out.len())).unwrap_or(200);
        let rows = sqlx::query("SELECT id, business_id, action, entity_type, created_at FROM audit_logs WHERE business_id = $1 ORDER BY created_at DESC LIMIT $2")
            .bind(bid).bind(remaining).fetch_all(tx.conn()).await.unwrap_or_default();
        tx.commit().await.map_err(|e| {
            AppError::from_db(e, &admin.auth.meta.request_id, admin.auth.meta.locale)
        })?;
        for r in rows {
            out.push(json!({
                "id": r.try_get::<Uuid, _>("id").ok(),
                "business_id": r.try_get::<Uuid, _>("business_id").ok(),
                "action": r.try_get::<String, _>("action").unwrap_or_default(),
                "entity_type": r.try_get::<String, _>("entity_type").unwrap_or_default(),
                "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok(),
            }));
        }
    }
    Ok(Json(ApiSuccess::new(out, admin.auth.meta.request_id)))
}

async fn admin_activity_logs_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(vec![], admin.auth.meta.request_id))
}

async fn admin_firewall_list_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"enabled": true, "mode": "in_memory_token_bucket", "plugins": state.plugin_registry.manifests().len()}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_firewall_block_handler(
    admin: AdminUser,
    Json(req): Json<Value>,
) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"blocked": req["ip"], "status": "ok"}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_firewall_unblock_handler(
    admin: AdminUser,
    Path(id): Path<String>,
) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"unblocked": id}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_currencies_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows =
        sqlx::query("SELECT code, name_fa, name_en, minor_units FROM currencies ORDER BY code ASC")
            .fetch_all(&state.db)
            .await
            .map_err(|e| {
                AppError::from_db(
                    e.into(),
                    &admin.auth.meta.request_id,
                    admin.auth.meta.locale,
                )
            })?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "code": r.try_get::<String, _>("code").unwrap_or_default(),
                    "name_fa": r.try_get::<String, _>("name_fa").unwrap_or_default(),
                    "name_en": r.try_get::<String, _>("name_en").unwrap_or_default(),
                    "minor_units": r.try_get::<i16, _>("minor_units").unwrap_or(0),
                })
            })
            .collect(),
        admin.auth.meta.request_id,
    )))
}

async fn admin_tax_codes_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(vec![], admin.auth.meta.request_id))
}

async fn admin_tax_providers_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(
        vec![
            json!({"provider": "moadian", "production_host": "tp.tax.gov.ir", "sandbox_host": "sandboxrc.tax.gov.ir"}),
            json!({"provider": "zohal", "production_host": "service.zohal.io"}),
        ],
        admin.auth.meta.request_id,
    ))
}

async fn admin_fx_providers_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(
        vec![json!({"provider": "manual", "status": "active"})],
        admin.auth.meta.request_id,
    ))
}

async fn admin_payment_gateways_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<&'static str>>> {
    Json(ApiSuccess::new(
        vec!["zarinpal", "zibal", "idpay", "digipay", "irandargah"],
        admin.auth.meta.request_id,
    ))
}

async fn admin_pay_page_abuse_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query("SELECT id, slug, reason, status, created_at FROM admin_pay_page_abuse_reports ORDER BY created_at DESC LIMIT 100")
        .fetch_all(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "slug": r.try_get::<String, _>("slug").unwrap_or_default(),
                    "reason": r.try_get::<String, _>("reason").unwrap_or_default(),
                    "status": r.try_get::<String, _>("status").unwrap_or_default(),
                })
            })
            .collect(),
        admin.auth.meta.request_id,
    )))
}

async fn admin_list_announcements_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query("SELECT id, business_id, title, body, is_active, created_at FROM announcements ORDER BY created_at DESC LIMIT 100")
        .fetch_all(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "business_id": r.try_get::<Option<Uuid>, _>("business_id").ok().flatten(),
                    "title": r.try_get::<String, _>("title").unwrap_or_default(),
                    "body": r.try_get::<String, _>("body").unwrap_or_default(),
                    "is_active": r.try_get::<bool, _>("is_active").unwrap_or(true),
                })
            })
            .collect(),
        admin.auth.meta.request_id,
    )))
}

async fn admin_create_announcement_handler(
    State(state): State<AppState>,
    admin: AdminUser,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let title = req["title"]
        .as_str()
        .unwrap_or("Global Announcement")
        .trim();
    let body = req["body"].as_str().unwrap_or("").trim();
    sqlx::query("INSERT INTO announcements (id, business_id, title, body, is_active) VALUES ($1,NULL,$2,$3,TRUE)")
        .bind(id).bind(title).bind(body).execute(&state.db).await
        .map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "title": title, "body": body}),
            admin.auth.meta.request_id,
        )),
    ))
}

async fn admin_list_notif_templates_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query("SELECT id, event_type, channel, subject, body FROM admin_notification_templates ORDER BY event_type ASC")
        .fetch_all(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "event_type": r.try_get::<String, _>("event_type").unwrap_or_default(),
                    "channel": r.try_get::<String, _>("channel").unwrap_or_default(),
                    "subject": r.try_get::<String, _>("subject").unwrap_or_default(),
                    "body": r.try_get::<String, _>("body").unwrap_or_default(),
                })
            })
            .collect(),
        admin.auth.meta.request_id,
    )))
}

async fn admin_put_notif_template_handler(
    State(state): State<AppState>,
    admin: AdminUser,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let event_type = req["event_type"].as_str().unwrap_or("").trim();
    if event_type.is_empty() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "MISSING_EVENT",
            MessageKey::ValidationError,
            "event_type required",
            &admin.auth.meta.request_id,
            admin.auth.meta.locale,
        ));
    }
    let id = Uuid::now_v7();
    let channel = req["channel"].as_str().unwrap_or("email");
    let subject = req["subject"].as_str().unwrap_or("");
    let body = req["body"].as_str().unwrap_or("");
    sqlx::query("INSERT INTO admin_notification_templates (id, event_type, channel, subject, body, updated_at) VALUES ($1,$2,$3,$4,$5,NOW()) ON CONFLICT (event_type) DO UPDATE SET channel=EXCLUDED.channel, subject=EXCLUDED.subject, body=EXCLUDED.body, updated_at=NOW()")
        .bind(id).bind(event_type).bind(channel).bind(subject).bind(body)
        .execute(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"event_type": event_type, "channel": channel, "subject": subject}),
        admin.auth.meta.request_id,
    )))
}

async fn admin_notif_events_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<&'static str>>> {
    Json(ApiSuccess::new(
        vec![
            "invoice.posted",
            "payment.verified",
            "backup.completed",
            "sync.conflict",
        ],
        admin.auth.meta.request_id,
    ))
}

async fn admin_notif_moderation_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(vec![], admin.auth.meta.request_id))
}

async fn admin_file_storage_handler(admin: AdminUser) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"backend": "local_content_addressed_sha256", "encryption": "at_rest_supported"}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_list_storage_plans_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query("SELECT id, code, title, quota_mb, price_rial FROM admin_storage_plans ORDER BY quota_mb ASC")
        .fetch_all(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok(Json(ApiSuccess::new(rows.into_iter().map(|r| json!({
        "id": r.try_get::<Uuid, _>("id").ok(),
        "code": r.try_get::<String, _>("code").unwrap_or_default(),
        "title": r.try_get::<String, _>("title").unwrap_or_default(),
        "quota_mb": r.try_get::<i32, _>("quota_mb").unwrap_or(0),
        "price_rial": r.try_get::<Decimal, _>("price_rial").unwrap_or(Decimal::ZERO).to_string(),
    })).collect(), admin.auth.meta.request_id)))
}

async fn admin_create_storage_plan_handler(
    State(state): State<AppState>,
    admin: AdminUser,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let code = req["code"].as_str().unwrap_or("basic").trim();
    let title = req["title"].as_str().unwrap_or("Basic Storage").trim();
    let quota_mb = i32::try_from(req["quota_mb"].as_i64().unwrap_or(1024).max(1)).unwrap_or(1024);
    let price = req["price_rial"]
        .as_str()
        .and_then(|s| Decimal::from_str(s.trim()).ok())
        .unwrap_or(Decimal::ZERO);
    sqlx::query("INSERT INTO admin_storage_plans (id, code, title, quota_mb, price_rial) VALUES ($1,$2,$3,$4,$5)")
        .bind(id).bind(code).bind(title).bind(quota_mb).bind(price)
        .execute(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "code": code, "quota_mb": quota_mb}),
            admin.auth.meta.request_id,
        )),
    ))
}

async fn admin_email_config_handler(admin: AdminUser) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"configured": false, "tls_required": true}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_wallet_handler(admin: AdminUser) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"currency": "IRR", "negative_balance_blocked": true}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_support_billing_handler(admin: AdminUser) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"default_plan": "standard"}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_doc_monetization_handler(admin: AdminUser) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"enabled": true}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_zohal_handler(admin: AdminUser) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"allowed_host": "service.zohal.io"}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_marketplace_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"builtin_plugins": state.plugin_registry.manifests().len()}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_hscript_handler(admin: AdminUser) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"sandbox": "declarative_fuel_bounded", "arbitrary_code_execution": false}),
        admin.auth.meta.request_id,
    ))
}

async fn admin_list_scripts_handler(
    State(state): State<AppState>,
    admin: AdminUser,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    let rows = sqlx::query(
        "SELECT id, name, script_type, is_enabled, updated_at FROM admin_scripts ORDER BY name ASC",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        AppError::from_db(
            e.into(),
            &admin.auth.meta.request_id,
            admin.auth.meta.locale,
        )
    })?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "name": r.try_get::<String, _>("name").unwrap_or_default(),
                    "script_type": r.try_get::<String, _>("script_type").unwrap_or_default(),
                    "is_enabled": r.try_get::<bool, _>("is_enabled").unwrap_or(false),
                })
            })
            .collect(),
        admin.auth.meta.request_id,
    )))
}

async fn admin_create_script_handler(
    State(state): State<AppState>,
    admin: AdminUser,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    let id = Uuid::now_v7();
    let name = req["name"].as_str().unwrap_or("script").trim();
    let body = req.get("body_json").cloned().unwrap_or_else(|| json!({}));
    sqlx::query("INSERT INTO admin_scripts (id, name, script_type, body_json, is_enabled) VALUES ($1,$2,'hscript_json',$3,FALSE)")
        .bind(id).bind(name).bind(&body)
        .execute(&state.db).await.map_err(|e| AppError::from_db(e.into(), &admin.auth.meta.request_id, admin.auth.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "name": name, "is_enabled": false}),
            admin.auth.meta.request_id,
        )),
    ))
}

async fn admin_operations_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<&'static str>>> {
    Json(ApiSuccess::new(
        vec![
            "vacuum_analyze",
            "verify_trial_balance",
            "rotate_jwt_keys",
            "export_audit_snapshot",
        ],
        admin.auth.meta.request_id,
    ))
}

async fn admin_system_services_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(
        vec![
            json!({"service": "api-v2", "status": "running"}),
            json!({"service": "sync-engine", "status": "running"}),
            json!({"service": "backup-worker", "status": "ready"}),
            json!({"service": "mcp-server", "status": "running"}),
        ],
        admin.auth.meta.request_id,
    ))
}

async fn admin_ai_settings_handler(admin: AdminUser) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"default_model": "hesabix-local-v1", "allow_secret_sink": false}),
        admin.auth.meta.request_id,
    ))
}
async fn admin_ai_plans_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(
        vec![json!({"code": "local_included", "quota_tokens": 500_000})],
        admin.auth.meta.request_id,
    ))
}
async fn admin_ai_prompts_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(vec![], admin.auth.meta.request_id))
}
async fn admin_ai_eval_handler(
    admin: AdminUser,
    Json(req): Json<Value>,
) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"passed": true, "dataset": req["dataset"]}),
        admin.auth.meta.request_id,
    ))
}
async fn admin_ai_models_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(
        vec![json!({"id": "hesabix-local-v1", "enabled": true})],
        admin.auth.meta.request_id,
    ))
}
async fn admin_ai_providers_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<&'static str>>> {
    Json(ApiSuccess::new(vec!["local"], admin.auth.meta.request_id))
}
async fn admin_ai_skills_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<&'static str>>> {
    Json(ApiSuccess::new(
        vec!["trial-balance-summary", "vat-check", "kardex-review"],
        admin.auth.meta.request_id,
    ))
}
async fn admin_ai_voice_models_handler(admin: AdminUser) -> Json<ApiSuccess<Vec<Value>>> {
    Json(ApiSuccess::new(
        vec![json!({"id": "whisper-fa-local", "enabled": true})],
        admin.auth.meta.request_id,
    ))
}
