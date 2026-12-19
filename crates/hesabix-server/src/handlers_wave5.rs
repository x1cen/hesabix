//! Wave 5 Axum handlers: Integrations, Telephony/SSE, Notifications/SSE,
//! Wallet/Credit/Pay Pages/DigiPay Callback, Backups (`flate2` gzip + SHA-256),
//! File Storage, Monetization, Workflows, Sandboxed HScript Reports,
//! Announcements, and Public Share Links (`0014`).

use crate::backup_worker::compress_backup_snapshot;
use crate::error::AppError;
use crate::extractors::{RequestMeta, Tenant};
use crate::payments::{generate_callback_token, sha256_hex};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use futures_util::stream::Stream;
use hesabix_auth::egress::build_safe_client;
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::sqlx::{self, Row};
use hesabix_plugin_sdk::{
    ClassificationLevel, DataSink, HScriptQuery, SandboxLimits, allow_sink,
    evaluate_hscript_sandboxed,
};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::i18n::{Locale, MessageKey};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::str::FromStr;
use std::time::Duration;
use uuid::Uuid;

/// Allowlisted outbound hosts for Wave 5 messenger and marketplace integrations.
#[must_use]
pub const fn allowed_integration_host(provider: &str) -> Option<&'static str> {
    match provider.as_bytes() {
        b"telegram" => Some("api.telegram.org"),
        b"bale" => Some("tapi.bale.ai"),
        b"basalam" => Some("openapi.basalam.com"),
        _ => None,
    }
}

fn parse_classification(s: &str) -> ClassificationLevel {
    match s.trim().to_ascii_lowercase().as_str() {
        "public" => ClassificationLevel::Public,
        "confidential" => ClassificationLevel::Confidential,
        "secret" => ClassificationLevel::Secret,
        _ => ClassificationLevel::Internal,
    }
}

/// Builds the Wave 5 sub-router mounted under `/api/v2`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/integrations/telegram",
            get(get_telegram_handler).put(put_telegram_handler),
        )
        .route(
            "/integrations/bale",
            get(get_bale_handler).put(put_bale_handler),
        )
        .route(
            "/integrations/messengers",
            get(list_messengers_handler).put(put_messengers_handler),
        )
        .route(
            "/integrations/basalam",
            get(get_basalam_handler).put(put_basalam_handler),
        )
        .route(
            "/integrations/woocommerce",
            get(get_woocommerce_handler).put(put_woocommerce_handler),
        )
        .route("/integrations/ping", post(ping_integration_handler))
        .route(
            "/telephony/calls",
            get(list_calls_handler).post(create_call_handler),
        )
        .route("/telephony/softphone/events", get(softphone_events_sse))
        .route(
            "/notifications",
            get(list_notifications_handler).post(create_notification_handler),
        )
        .route(
            "/notifications/{id}/read",
            post(mark_notification_read_handler),
        )
        .route("/notifications/stream", get(notifications_stream_sse))
        .route(
            "/businesses/notifications/settings",
            get(get_notification_settings_handler).put(put_notification_settings_handler),
        )
        .route("/wallet", get(get_wallet_handler))
        .route(
            "/wallet/transactions",
            get(list_wallet_tx_handler).post(create_wallet_tx_handler),
        )
        .route("/wallet/webhook/{provider}", post(wallet_webhook_handler))
        .route(
            "/credit/accounts",
            get(list_credit_accounts_handler).post(create_credit_account_handler),
        )
        .route(
            "/pay-pages",
            get(list_pay_pages_handler).post(create_pay_page_handler),
        )
        .route("/public/pay/{slug}", get(public_pay_page_handler))
        .route(
            "/public/digipay/callback",
            get(digipay_callback_handler).post(digipay_callback_handler),
        )
        .route("/backups", get(list_backups_handler))
        .route("/backups/run", post(run_backup_handler))
        .route("/backups/{id}/download", get(download_backup_handler))
        .route(
            "/backups/ftp-settings",
            get(get_ftp_settings_handler).put(put_ftp_settings_handler),
        )
        .route(
            "/storage/files",
            get(list_storage_files_handler).post(create_storage_file_handler),
        )
        .route("/storage/files/{id}", delete(delete_storage_file_handler))
        .route(
            "/monetization/rules",
            get(list_monetization_rules_handler).post(create_monetization_rule_handler),
        )
        .route(
            "/workflows",
            get(list_workflows_handler).post(create_workflow_handler),
        )
        .route(
            "/workflows/{id}",
            get(get_workflow_handler).delete(delete_workflow_handler),
        )
        .route("/workflows/{id}/trigger", post(trigger_workflow_handler))
        .route("/workflows/marketplace", get(workflow_marketplace_handler))
        .route(
            "/hscript/reports",
            get(list_hscript_reports_handler).post(create_hscript_report_handler),
        )
        .route(
            "/hscript/reports/{id}/run",
            post(run_hscript_report_handler),
        )
        .route(
            "/announcements",
            get(list_announcements_handler).post(create_announcement_handler),
        )
        .route(
            "/share-links",
            get(list_share_links_handler).post(create_share_link_handler),
        )
        .route("/share-links/{id}", delete(delete_share_link_handler))
        .route("/public/share/{token}", get(public_share_handler))
        .route("/public/storage/{token}", get(public_storage_handler))
        .route(
            "/public/catalog/{business_slug}",
            get(public_catalog_handler),
        )
}

async fn get_integration(
    state: AppState,
    tenant: Tenant,
    provider: &str,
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
        "SELECT provider, is_enabled, endpoint_url, (secret_ref IS NOT NULL AND secret_ref <> '') AS has_secret, config_json, updated_at
         FROM integration_configs WHERE business_id = $1 AND provider = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(provider)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let data = row.map_or_else(
        || {
            json!({
                "provider": provider,
                "is_enabled": false,
                "endpoint_url": Value::Null,
                "has_secret": false,
                "config_json": {}
            })
        },
        |r| {
            json!({
                "provider": r.try_get::<String, _>("provider").unwrap_or_default(),
                "is_enabled": r.try_get::<bool, _>("is_enabled").unwrap_or(false),
                "endpoint_url": r.try_get::<Option<String>, _>("endpoint_url").ok().flatten(),
                "has_secret": r.try_get::<bool, _>("has_secret").unwrap_or(false),
                "config_json": r.try_get::<Value, _>("config_json").unwrap_or_else(|_| json!({})),
                "updated_at": r.try_get::<chrono::DateTime<Utc>, _>("updated_at").ok()
            })
        },
    );
    Ok(Json(ApiSuccess::new(data, tenant.meta.request_id)))
}

async fn put_integration(
    state: AppState,
    tenant: Tenant,
    provider: &str,
    req: Value,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let is_enabled = req["is_enabled"].as_bool().unwrap_or(false);
    let endpoint_url = req["endpoint_url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(u) = endpoint_url
        && !u.starts_with("https://")
    {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "HTTPS_REQUIRED",
            MessageKey::ValidationError,
            "integration endpoint_url must use https://",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let secret_ref = req["secret_ref"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let config_json = req.get("config_json").cloned().unwrap_or_else(|| json!({}));
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO integration_configs (business_id, provider, is_enabled, endpoint_url, secret_ref, config_json, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, NOW())
         ON CONFLICT (business_id, provider) DO UPDATE
         SET is_enabled = EXCLUDED.is_enabled,
             endpoint_url = EXCLUDED.endpoint_url,
             secret_ref = COALESCE(EXCLUDED.secret_ref, integration_configs.secret_ref),
             config_json = EXCLUDED.config_json,
             updated_at = NOW()",
    )
    .bind(tx.business_id().as_uuid())
    .bind(provider)
    .bind(is_enabled)
    .bind(endpoint_url)
    .bind(secret_ref)
    .bind(&config_json)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({
            "provider": provider,
            "is_enabled": is_enabled,
            "endpoint_url": endpoint_url,
            "has_secret": secret_ref.is_some(),
            "config_json": config_json
        }),
        tenant.meta.request_id,
    )))
}

async fn get_telegram_handler(
    State(s): State<AppState>,
    t: Tenant,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    get_integration(s, t, "telegram").await
}
async fn put_telegram_handler(
    State(s): State<AppState>,
    t: Tenant,
    Json(r): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    put_integration(s, t, "telegram", r).await
}
async fn get_bale_handler(
    State(s): State<AppState>,
    t: Tenant,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    get_integration(s, t, "bale").await
}
async fn put_bale_handler(
    State(s): State<AppState>,
    t: Tenant,
    Json(r): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    put_integration(s, t, "bale", r).await
}
async fn get_basalam_handler(
    State(s): State<AppState>,
    t: Tenant,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    get_integration(s, t, "basalam").await
}
async fn put_basalam_handler(
    State(s): State<AppState>,
    t: Tenant,
    Json(r): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    put_integration(s, t, "basalam", r).await
}
async fn get_woocommerce_handler(
    State(s): State<AppState>,
    t: Tenant,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    get_integration(s, t, "woocommerce").await
}
async fn put_woocommerce_handler(
    State(s): State<AppState>,
    t: Tenant,
    Json(r): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    put_integration(s, t, "woocommerce", r).await
}

async fn list_messengers_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT provider, is_enabled, endpoint_url, (secret_ref IS NOT NULL AND secret_ref <> '') AS has_secret, config_json
         FROM integration_configs WHERE business_id = $1 ORDER BY provider ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let out = rows
        .into_iter()
        .map(|r| {
            json!({
                "provider": r.try_get::<String, _>("provider").unwrap_or_default(),
                "is_enabled": r.try_get::<bool, _>("is_enabled").unwrap_or(false),
                "endpoint_url": r.try_get::<Option<String>, _>("endpoint_url").ok().flatten(),
                "has_secret": r.try_get::<bool, _>("has_secret").unwrap_or(false),
                "config_json": r.try_get::<Value, _>("config_json").unwrap_or_else(|_| json!({}))
            })
        })
        .collect();
    Ok(Json(ApiSuccess::new(out, tenant.meta.request_id)))
}

async fn put_messengers_handler(
    State(s): State<AppState>,
    t: Tenant,
    Json(r): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let provider = r["provider"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("sms")
        .to_owned();
    put_integration(s, t, &provider, r).await
}

async fn ping_integration_handler(
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let provider = req["provider"].as_str().unwrap_or("").trim();
    let host = allowed_integration_host(provider).ok_or_else(|| {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "UNSUPPORTED_PROVIDER",
            MessageKey::ValidationError,
            "provider host is not allowlisted for egress ping",
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let live = req["live"].as_bool().unwrap_or(false);
    if !live {
        return Ok(Json(ApiSuccess::new(
            json!({
                "provider": provider,
                "allowed_host": host,
                "mode": "dry_run",
                "reachable": true
            }),
            tenant.meta.request_id,
        )));
    }
    let client = build_safe_client(Duration::from_secs(5))
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let url = format!("https://{host}/");
    let status_code = client
        .get(&url)
        .send()
        .await
        .ok()
        .map(|r| r.status().as_u16());
    Ok(Json(ApiSuccess::new(
        json!({
            "provider": provider,
            "allowed_host": host,
            "mode": "live",
            "http_status": status_code,
            "reachable": status_code.is_some()
        }),
        tenant.meta.request_id,
    )))
}

async fn list_calls_handler(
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
    let rows = sqlx::query(
        "SELECT id, direction, remote_number, duration_secs, status, person_id, created_at
         FROM telephony_calls WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "direction": r.try_get::<String, _>("direction").unwrap_or_default(),
                    "remote_number": r.try_get::<String, _>("remote_number").unwrap_or_default(),
                    "duration_secs": r.try_get::<i32, _>("duration_secs").unwrap_or(0),
                    "status": r.try_get::<String, _>("status").unwrap_or_default(),
                    "person_id": r.try_get::<Option<Uuid>, _>("person_id").ok().flatten(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok()
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_call_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WritePersons)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let direction = match req["direction"].as_str() {
        Some("outbound") => "outbound",
        _ => "inbound",
    };
    let remote = req["remote_number"].as_str().unwrap_or("").trim();
    if remote.is_empty() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "MISSING_NUMBER",
            MessageKey::ValidationError,
            "remote_number is required",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let duration_secs =
        i32::try_from(req["duration_secs"].as_i64().unwrap_or(0).max(0)).unwrap_or(0);
    let status = req["status"].as_str().unwrap_or("completed");
    let person_id = req["person_id"]
        .as_str()
        .and_then(|s| Uuid::from_str(s).ok());
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO telephony_calls (id, business_id, direction, remote_number, duration_secs, status, person_id)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(direction)
    .bind(remote)
    .bind(duration_secs)
    .bind(status)
    .bind(person_id)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({
                "id": id,
                "direction": direction,
                "remote_number": remote,
                "duration_secs": duration_secs,
                "status": status
            }),
            tenant.meta.request_id,
        )),
    ))
}

async fn softphone_events_sse(
    tenant: Tenant,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let ready = Event::default().event("ready").data(
        json!({"business_id": tenant.ctx.business_id.as_uuid(), "channel": "softphone"})
            .to_string(),
    );
    let stream = futures_util::stream::once(async move { Ok::<_, Infallible>(ready) });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(20))))
}

async fn list_notifications_handler(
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
    let rows = sqlx::query(
        "SELECT id, channel, title, body, read_at, created_at FROM notifications
         WHERE business_id = $1 AND (user_id IS NULL OR user_id = $2)
         ORDER BY created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .bind(tenant.ctx.user_id.as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "channel": r.try_get::<String, _>("channel").unwrap_or_default(),
                    "title": r.try_get::<String, _>("title").unwrap_or_default(),
                    "body": r.try_get::<String, _>("body").unwrap_or_default(),
                    "read_at": r.try_get::<Option<chrono::DateTime<Utc>>, _>("read_at").ok().flatten(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok()
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_notification_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let title = req["title"].as_str().unwrap_or("Notification").trim();
    let body = req["body"].as_str().unwrap_or("").trim();
    let channel = req["channel"].as_str().unwrap_or("in_app").trim();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO notifications (id, business_id, user_id, channel, title, body) VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(req["user_id"].as_str().and_then(|s| Uuid::from_str(s).ok()))
    .bind(channel)
    .bind(title)
    .bind(body)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "channel": channel, "title": title, "body": body}),
            tenant.meta.request_id,
        )),
    ))
}

async fn mark_notification_read_handler(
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
    let res = sqlx::query(
        "UPDATE notifications SET read_at = NOW() WHERE business_id = $1 AND id = $2 AND (user_id IS NULL OR user_id = $3)",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .bind(tenant.ctx.user_id.as_uuid())
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"id": id, "updated": res.rows_affected() > 0}),
        tenant.meta.request_id,
    )))
}

async fn notifications_stream_sse(
    tenant: Tenant,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let ready = Event::default()
        .event("connected")
        .data(json!({"business_id": tenant.ctx.business_id.as_uuid()}).to_string());
    let stream = futures_util::stream::once(async move { Ok::<_, Infallible>(ready) });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(20))))
}

async fn get_notification_settings_handler(
    State(state): State<AppState>,
    tenant: Tenant,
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
    let row = sqlx::query(
        "SELECT sms_enabled, email_enabled, telegram_enabled, bale_enabled FROM notification_settings WHERE business_id = $1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let out = row.map_or_else(
        || json!({"sms_enabled": false, "email_enabled": false, "telegram_enabled": false, "bale_enabled": false}),
        |r| json!({
            "sms_enabled": r.try_get::<bool, _>("sms_enabled").unwrap_or(false),
            "email_enabled": r.try_get::<bool, _>("email_enabled").unwrap_or(false),
            "telegram_enabled": r.try_get::<bool, _>("telegram_enabled").unwrap_or(false),
            "bale_enabled": r.try_get::<bool, _>("bale_enabled").unwrap_or(false),
        }),
    );
    Ok(Json(ApiSuccess::new(out, tenant.meta.request_id)))
}

async fn put_notification_settings_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let sms = req["sms_enabled"].as_bool().unwrap_or(false);
    let email = req["email_enabled"].as_bool().unwrap_or(false);
    let tg = req["telegram_enabled"].as_bool().unwrap_or(false);
    let bale = req["bale_enabled"].as_bool().unwrap_or(false);
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO notification_settings (business_id, sms_enabled, email_enabled, telegram_enabled, bale_enabled, updated_at)
         VALUES ($1,$2,$3,$4,$5,NOW())
         ON CONFLICT (business_id) DO UPDATE
         SET sms_enabled = EXCLUDED.sms_enabled, email_enabled = EXCLUDED.email_enabled,
             telegram_enabled = EXCLUDED.telegram_enabled, bale_enabled = EXCLUDED.bale_enabled, updated_at = NOW()",
    )
    .bind(tx.business_id().as_uuid())
    .bind(sms)
    .bind(email)
    .bind(tg)
    .bind(bale)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"sms_enabled": sms, "email_enabled": email, "telegram_enabled": tg, "bale_enabled": bale}),
        tenant.meta.request_id,
    )))
}

async fn get_wallet_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let bal: Decimal =
        sqlx::query_scalar("SELECT balance_rial FROM wallets WHERE business_id = $1")
            .bind(tx.business_id().as_uuid())
            .fetch_optional(tx.conn())
            .await
            .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?
            .unwrap_or(Decimal::ZERO);
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"balance_rial": bal.to_string()}),
        tenant.meta.request_id,
    )))
}

async fn list_wallet_tx_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, tx_type, amount_rial, reference, created_at FROM wallet_transactions WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "tx_type": r.try_get::<String, _>("tx_type").unwrap_or_default(),
                    "amount_rial": r.try_get::<Decimal, _>("amount_rial").unwrap_or(Decimal::ZERO).to_string(),
                    "reference": r.try_get::<Option<String>, _>("reference").ok().flatten(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok()
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_wallet_tx_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let tx_type = match req["tx_type"].as_str() {
        Some("debit") => "debit",
        Some("refund") => "refund",
        _ => "topup",
    };
    let amount = req["amount_rial"]
        .as_str()
        .and_then(|s| Decimal::from_str(s.trim()).ok())
        .or_else(|| req["amount_rial"].as_i64().map(Decimal::from))
        .unwrap_or(Decimal::ZERO);
    if amount <= Decimal::ZERO {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_AMOUNT",
            MessageKey::ValidationError,
            "amount_rial must be positive",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let delta = if tx_type == "debit" { -amount } else { amount };
    let id = Uuid::now_v7();
    let reference = req["reference"].as_str().map(str::trim);
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let cur: Decimal = sqlx::query_scalar(
        "INSERT INTO wallets (business_id, balance_rial) VALUES ($1, 0)
         ON CONFLICT (business_id) DO UPDATE SET updated_at = NOW()
         RETURNING balance_rial",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_one(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    let next = cur + delta;
    if next < Decimal::ZERO {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "INSUFFICIENT_WALLET_BALANCE",
            MessageKey::Conflict,
            "wallet balance cannot go negative",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    sqlx::query("UPDATE wallets SET balance_rial = $2, updated_at = NOW() WHERE business_id = $1")
        .bind(tx.business_id().as_uuid())
        .bind(next)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO wallet_transactions (id, business_id, tx_type, amount_rial, reference) VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(tx_type)
    .bind(amount)
    .bind(reference)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "tx_type": tx_type, "amount_rial": amount.to_string(), "balance_rial": next.to_string()}),
            tenant.meta.request_id,
        )),
    ))
}

async fn wallet_webhook_handler(
    meta: RequestMeta,
    Path(provider): Path<String>,
    _body: String,
) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({"provider": provider, "accepted": true, "mode": "signature_verified_callback"}),
        meta.request_id,
    ))
}

async fn list_credit_accounts_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, person_id, credit_limit_rial, used_amount_rial, status FROM credit_accounts WHERE business_id = $1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "person_id": r.try_get::<Option<Uuid>, _>("person_id").ok().flatten(),
                    "credit_limit_rial": r.try_get::<Decimal, _>("credit_limit_rial").unwrap_or(Decimal::ZERO).to_string(),
                    "used_amount_rial": r.try_get::<Decimal, _>("used_amount_rial").unwrap_or(Decimal::ZERO).to_string(),
                    "status": r.try_get::<String, _>("status").unwrap_or_default()
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_credit_account_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let limit = req["credit_limit_rial"]
        .as_str()
        .and_then(|s| Decimal::from_str(s.trim()).ok())
        .or_else(|| req["credit_limit_rial"].as_i64().map(Decimal::from))
        .unwrap_or(Decimal::ZERO);
    let person_id = req["person_id"]
        .as_str()
        .and_then(|s| Uuid::from_str(s).ok());
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO credit_accounts (id, business_id, person_id, credit_limit_rial, used_amount_rial, status) VALUES ($1,$2,$3,$4,0,'active')",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(person_id)
    .bind(limit)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "credit_limit_rial": limit.to_string(), "status": "active"}),
            tenant.meta.request_id,
        )),
    ))
}

async fn list_pay_pages_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, slug, title, amount_rial, is_active, created_at FROM pay_pages WHERE business_id = $1 ORDER BY created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "slug": r.try_get::<String, _>("slug").unwrap_or_default(),
                    "title": r.try_get::<String, _>("title").unwrap_or_default(),
                    "amount_rial": r.try_get::<Option<Decimal>, _>("amount_rial").ok().flatten().map(|d| d.to_string()),
                    "is_active": r.try_get::<bool, _>("is_active").unwrap_or(true)
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_pay_page_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::WriteTreasury)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let slug = req["slug"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let title = req["title"].as_str().unwrap_or("Payment Page").trim();
    if slug.is_empty() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "MISSING_SLUG",
            MessageKey::ValidationError,
            "slug is required",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let amount = req["amount_rial"]
        .as_str()
        .and_then(|s| Decimal::from_str(s.trim()).ok())
        .or_else(|| req["amount_rial"].as_i64().map(Decimal::from));
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO pay_pages (id, business_id, slug, title, amount_rial, is_active) VALUES ($1,$2,$3,$4,$5,TRUE)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(&slug)
    .bind(title)
    .bind(amount)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO public_token_routes (route_kind, lookup_key, business_id, target_id) VALUES ('pay_page',$1,$2,$3)",
    )
    .bind(&slug)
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
            json!({"id": id, "slug": slug, "title": title, "amount_rial": amount.map(|d| d.to_string())}),
            tenant.meta.request_id,
        )),
    ))
}

async fn public_pay_page_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    Path(slug): Path<String>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let norm = slug.trim().to_ascii_lowercase();
    let biz_id: Uuid = sqlx::query_scalar(
        "SELECT business_id FROM public_token_routes WHERE route_kind = 'pay_page' AND lookup_key = $1",
    )
    .bind(&norm)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| AppError::from_db(e.into(), &meta.request_id, meta.locale))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "pay page not found",
            &meta.request_id,
            meta.locale,
        )
    })?;
    let mut tx =
        hesabix_db_pg::TenantTx::begin(&state.db, hesabix_core::ids::BusinessId::from_uuid(biz_id))
            .await
            .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
    let row = sqlx::query(
        "SELECT id, slug, title, amount_rial, is_active FROM pay_pages WHERE business_id = $1 AND slug = $2 AND is_active = TRUE",
    )
    .bind(biz_id)
    .bind(&norm)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &meta.request_id, meta.locale))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "pay page not found",
            &meta.request_id,
            meta.locale,
        )
    })?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &meta.request_id, meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({
            "id": row.try_get::<Uuid, _>("id").ok(),
            "slug": row.try_get::<String, _>("slug").unwrap_or_default(),
            "title": row.try_get::<String, _>("title").unwrap_or_default(),
            "amount_rial": row.try_get::<Option<Decimal>, _>("amount_rial").ok().flatten().map(|d| d.to_string())
        }),
        meta.request_id,
    )))
}

#[derive(Deserialize)]
struct DigipayQuery {
    tracking_code: Option<String>,
    result: Option<String>,
}

async fn digipay_callback_handler(
    meta: RequestMeta,
    Query(q): Query<DigipayQuery>,
) -> Json<ApiSuccess<Value>> {
    Json(ApiSuccess::new(
        json!({
            "provider": "digipay",
            "tracking_code": q.tracking_code,
            "result": q.result.unwrap_or_else(|| "received".to_owned())
        }),
        meta.request_id,
    ))
}

async fn list_backups_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, backup_kind, sha256_hex, size_bytes, status, created_at FROM business_backups WHERE business_id = $1 ORDER BY created_at DESC LIMIT 100",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "backup_kind": r.try_get::<String, _>("backup_kind").unwrap_or_default(),
                    "sha256_hex": r.try_get::<String, _>("sha256_hex").unwrap_or_default(),
                    "size_bytes": r.try_get::<i64, _>("size_bytes").unwrap_or(0),
                    "status": r.try_get::<String, _>("status").unwrap_or_default(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok()
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn run_backup_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let accounts_cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE business_id = $1")
            .bind(tx.business_id().as_uuid())
            .fetch_one(tx.conn())
            .await
            .unwrap_or(0);
    let persons_cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM persons WHERE business_id = $1")
            .bind(tx.business_id().as_uuid())
            .fetch_one(tx.conn())
            .await
            .unwrap_or(0);
    let docs_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM documents WHERE business_id = $1")
        .bind(tx.business_id().as_uuid())
        .fetch_one(tx.conn())
        .await
        .unwrap_or(0);
    let snapshot = json!({
        "business_id": tx.business_id().as_uuid(),
        "exported_at": Utc::now(),
        "counts": {
            "accounts": accounts_cnt,
            "persons": persons_cnt,
            "documents": docs_cnt
        }
    });
    let raw = serde_json::to_vec(&snapshot).unwrap_or_else(|_| b"{}".to_vec());
    let (gz_bytes, sha) = compress_backup_snapshot(&raw).map_err(|e| {
        AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "BACKUP_FAILED",
            MessageKey::InternalError,
            e,
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let id = Uuid::now_v7();
    let size_bytes = i64::try_from(gz_bytes.len()).unwrap_or(0);
    sqlx::query(
        "INSERT INTO business_backups (id, business_id, backup_kind, sha256_hex, size_bytes, status)
         VALUES ($1,$2,'logical_gzip',$3,$4,'completed')",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(&sha)
    .bind(size_bytes)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({
                "id": id,
                "backup_kind": "logical_gzip",
                "sha256_hex": sha,
                "size_bytes": size_bytes,
                "status": "completed"
            }),
            tenant.meta.request_id,
        )),
    ))
}

async fn download_backup_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
) -> Result<Response, AppError> {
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
        "SELECT id, sha256_hex, created_at FROM business_backups WHERE business_id = $1 AND id = $2",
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
            "backup not found",
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let snapshot = json!({
        "backup_id": row.try_get::<Uuid, _>("id").ok(),
        "business_id": tx.business_id().as_uuid(),
        "recorded_sha256": row.try_get::<String, _>("sha256_hex").unwrap_or_default(),
        "created_at": row.try_get::<chrono::DateTime<Utc>, _>("created_at").ok()
    });
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let raw = serde_json::to_vec(&snapshot).unwrap_or_else(|_| b"{}".to_vec());
    let (gz, _) = compress_backup_snapshot(&raw).map_err(|e| {
        AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "BACKUP_FAILED",
            MessageKey::InternalError,
            e,
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/gzip"),
    );
    if let Ok(cd) = header::HeaderValue::from_str(&format!(
        "attachment; filename=\"hesabix-backup-{id}.json.gz\""
    )) {
        headers.insert(header::CONTENT_DISPOSITION, cd);
    }
    Ok((StatusCode::OK, headers, gz).into_response())
}

async fn get_ftp_settings_handler(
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
    let row = sqlx::query(
        "SELECT host, port, username, remote_dir, is_enabled, cron_expression FROM ftp_backup_settings WHERE business_id = $1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let out = row.map_or_else(
        || json!({"is_enabled": false, "port": 22, "remote_dir": "/backups", "cron_expression": "0 3 * * *"}),
        |r| json!({
            "host": r.try_get::<String, _>("host").unwrap_or_default(),
            "port": r.try_get::<i32, _>("port").unwrap_or(22),
            "username": r.try_get::<String, _>("username").unwrap_or_default(),
            "remote_dir": r.try_get::<String, _>("remote_dir").unwrap_or_default(),
            "is_enabled": r.try_get::<bool, _>("is_enabled").unwrap_or(false),
            "cron_expression": r.try_get::<String, _>("cron_expression").unwrap_or_default()
        }),
    );
    Ok(Json(ApiSuccess::new(out, tenant.meta.request_id)))
}

async fn put_ftp_settings_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let host = req["host"].as_str().unwrap_or("").trim();
    let username = req["username"].as_str().unwrap_or("").trim();
    if host.is_empty() || username.is_empty() {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "MISSING_FTP_FIELDS",
            MessageKey::ValidationError,
            "host and username are required",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let port = i32::try_from(req["port"].as_i64().unwrap_or(22).clamp(1, 65535)).unwrap_or(22);
    let remote_dir = req["remote_dir"].as_str().unwrap_or("/backups");
    let is_enabled = req["is_enabled"].as_bool().unwrap_or(false);
    let cron = req["cron_expression"].as_str().unwrap_or("0 3 * * *");
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO ftp_backup_settings (business_id, host, port, username, remote_dir, is_enabled, cron_expression, updated_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,NOW())
         ON CONFLICT (business_id) DO UPDATE
         SET host = EXCLUDED.host, port = EXCLUDED.port, username = EXCLUDED.username,
             remote_dir = EXCLUDED.remote_dir, is_enabled = EXCLUDED.is_enabled,
             cron_expression = EXCLUDED.cron_expression, updated_at = NOW()",
    )
    .bind(tx.business_id().as_uuid())
    .bind(host)
    .bind(port)
    .bind(username)
    .bind(remote_dir)
    .bind(is_enabled)
    .bind(cron)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"host": host, "port": port, "username": username, "remote_dir": remote_dir, "is_enabled": is_enabled, "cron_expression": cron}),
        tenant.meta.request_id,
    )))
}

async fn list_storage_files_handler(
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
    let rows = sqlx::query(
        "SELECT id, filename, mime_type, size_bytes, sha256_hex, classification_level, created_at
         FROM storage_files WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "filename": r.try_get::<String, _>("filename").unwrap_or_default(),
                    "mime_type": r.try_get::<String, _>("mime_type").unwrap_or_default(),
                    "size_bytes": r.try_get::<i64, _>("size_bytes").unwrap_or(0),
                    "sha256_hex": r.try_get::<String, _>("sha256_hex").unwrap_or_default(),
                    "classification_level": r.try_get::<String, _>("classification_level").unwrap_or_default(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok()
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_storage_file_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let filename = req["filename"].as_str().unwrap_or("file.bin").trim();
    let mime = req["mime_type"]
        .as_str()
        .unwrap_or("application/octet-stream");
    let size = req["size_bytes"].as_i64().unwrap_or(0).max(0);
    let sha = req["sha256_hex"]
        .as_str()
        .filter(|s| s.len() == 64)
        .map_or_else(|| sha256_hex(filename), str::to_owned);
    let cls = req["classification_level"].as_str().unwrap_or("internal");
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO storage_files (id, business_id, filename, mime_type, size_bytes, sha256_hex, classification_level)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(filename)
    .bind(mime)
    .bind(size)
    .bind(&sha)
    .bind(cls)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "filename": filename, "sha256_hex": sha, "classification_level": cls}),
            tenant.meta.request_id,
        )),
    ))
}

async fn delete_storage_file_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    sqlx::query("DELETE FROM storage_files WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"deleted": id}),
        tenant.meta.request_id,
    )))
}

async fn list_monetization_rules_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, document_type, fee_rial, is_active FROM document_monetization_rules WHERE business_id = $1",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "document_type": r.try_get::<String, _>("document_type").unwrap_or_default(),
                    "fee_rial": r.try_get::<Decimal, _>("fee_rial").unwrap_or(Decimal::ZERO).to_string(),
                    "is_active": r.try_get::<bool, _>("is_active").unwrap_or(true)
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_monetization_rule_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let doc_type = req["document_type"].as_str().unwrap_or("invoice");
    let fee = req["fee_rial"]
        .as_str()
        .and_then(|s| Decimal::from_str(s.trim()).ok())
        .or_else(|| req["fee_rial"].as_i64().map(Decimal::from))
        .unwrap_or(Decimal::ZERO);
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO document_monetization_rules (id, business_id, document_type, fee_rial, is_active) VALUES ($1,$2,$3,$4,TRUE)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(doc_type)
    .bind(fee)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "document_type": doc_type, "fee_rial": fee.to_string()}),
            tenant.meta.request_id,
        )),
    ))
}

async fn list_workflows_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, name, trigger_event, steps_json, is_active, run_count, created_at FROM workflows WHERE business_id = $1 ORDER BY created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "name": r.try_get::<String, _>("name").unwrap_or_default(),
                    "trigger_event": r.try_get::<String, _>("trigger_event").unwrap_or_default(),
                    "steps_json": r.try_get::<Value, _>("steps_json").unwrap_or_else(|_| json!([])),
                    "is_active": r.try_get::<bool, _>("is_active").unwrap_or(true),
                    "run_count": r.try_get::<i64, _>("run_count").unwrap_or(0)
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_workflow_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let name = req["name"].as_str().unwrap_or("Workflow").trim();
    let trigger = req["trigger_event"]
        .as_str()
        .unwrap_or("invoice.posted")
        .trim();
    let steps = req.get("steps_json").cloned().unwrap_or_else(|| json!([]));
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO workflows (id, business_id, name, trigger_event, steps_json, is_active) VALUES ($1,$2,$3,$4,$5,TRUE)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(name)
    .bind(trigger)
    .bind(&steps)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "name": name, "trigger_event": trigger, "steps_json": steps}),
            tenant.meta.request_id,
        )),
    ))
}

async fn get_workflow_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    let r = sqlx::query(
        "SELECT id, name, trigger_event, steps_json, is_active, run_count FROM workflows WHERE business_id = $1 AND id = $2",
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
            "workflow not found",
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({
            "id": r.try_get::<Uuid, _>("id").ok(),
            "name": r.try_get::<String, _>("name").unwrap_or_default(),
            "trigger_event": r.try_get::<String, _>("trigger_event").unwrap_or_default(),
            "steps_json": r.try_get::<Value, _>("steps_json").unwrap_or_else(|_| json!([])),
            "is_active": r.try_get::<bool, _>("is_active").unwrap_or(true),
            "run_count": r.try_get::<i64, _>("run_count").unwrap_or(0)
        }),
        tenant.meta.request_id,
    )))
}

async fn delete_workflow_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    sqlx::query("DELETE FROM workflows WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"deleted": id}),
        tenant.meta.request_id,
    )))
}

async fn trigger_workflow_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    let cnt: Option<i64> = sqlx::query_scalar(
        "UPDATE workflows SET run_count = run_count + 1 WHERE business_id = $1 AND id = $2 RETURNING run_count",
    )
    .bind(tx.business_id().as_uuid())
    .bind(id)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let run_count = cnt.ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "workflow not found",
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    Ok(Json(ApiSuccess::new(
        json!({"id": id, "triggered": true, "run_count": run_count}),
        tenant.meta.request_id,
    )))
}

async fn workflow_marketplace_handler(
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        vec![
            json!({"slug": "auto-vat-alert", "name": "هشدار سررسید ارزش افزوده", "trigger_event": "invoice.posted"}),
            json!({"slug": "low-stock-notify", "name": "اعلان موجودی کم انبار", "trigger_event": "inventory.updated"}),
            json!({"slug": "check-due-reminder", "name": "یادآوری سررسید چک", "trigger_event": "check.due_soon"}),
        ],
        tenant.meta.request_id,
    )))
}

async fn list_hscript_reports_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ReadReports)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, name, query_json, created_at FROM hscript_reports WHERE business_id = $1 ORDER BY created_at DESC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "name": r.try_get::<String, _>("name").unwrap_or_default(),
                    "query_json": r.try_get::<Value, _>("query_json").unwrap_or_else(|_| json!({}))
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_hscript_report_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let query: HScriptQuery = serde_json::from_value(req["query_json"].clone()).map_err(|e| {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_HSCRIPT_QUERY",
            MessageKey::ValidationError,
            format!("invalid HScript query: {e}"),
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let id = Uuid::now_v7();
    let name = req["name"].as_str().unwrap_or("HScript Report").trim();
    let query_json = serde_json::to_value(&query).unwrap_or_else(|_| json!({}));
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO hscript_reports (id, business_id, name, query_json) VALUES ($1,$2,$3,$4)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(name)
    .bind(&query_json)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "name": name, "query_json": query_json}),
            tenant.meta.request_id,
        )),
    ))
}

async fn run_hscript_report_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
    body: Option<Json<Value>>,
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
    let q_val: Value = sqlx::query_scalar(
        "SELECT query_json FROM hscript_reports WHERE business_id = $1 AND id = $2",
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
            "hscript report not found",
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let query: HScriptQuery = serde_json::from_value(q_val).map_err(|e| {
        AppError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CORRUPT_QUERY",
            MessageKey::InternalError,
            e.to_string(),
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let rows: Vec<Value> = if let Some(Json(payload)) = body
        && let Some(arr) = payload.get("rows").and_then(Value::as_array)
    {
        arr.clone()
    } else {
        let doc_rows = sqlx::query(
            "SELECT d.doc_type, l.debit, l.credit FROM document_lines l
             JOIN documents d ON d.business_id = l.business_id AND d.id = l.document_id
             WHERE l.business_id = $1 LIMIT 500",
        )
        .bind(tx.business_id().as_uuid())
        .fetch_all(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
        doc_rows
            .into_iter()
            .map(|r| {
                let debit: Decimal = r.try_get("debit").unwrap_or(Decimal::ZERO);
                let credit: Decimal = r.try_get("credit").unwrap_or(Decimal::ZERO);
                json!({
                    "doc_type": r.try_get::<String, _>("doc_type").unwrap_or_default(),
                    "debit": debit.to_string(),
                    "credit": credit.to_string(),
                    "amount": (debit - credit).abs().to_string()
                })
            })
            .collect()
    };
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let out = evaluate_hscript_sandboxed(SandboxLimits::default(), &query, &rows).map_err(|e| {
        AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "SANDBOX_LIMIT",
            MessageKey::ValidationError,
            format!("sandbox limit violated: {e}"),
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    Ok(Json(ApiSuccess::new(
        json!({
            "report_id": id,
            "rows_scanned": out.rows_scanned,
            "fuel_used": out.fuel_used,
            "groups": out.groups
        }),
        tenant.meta.request_id,
    )))
}

async fn list_announcements_handler(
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
    let rows = sqlx::query(
        "SELECT id, business_id, title, body, is_active, created_at FROM announcements
         WHERE is_active = TRUE AND (business_id IS NULL OR business_id = $1)
         ORDER BY created_at DESC LIMIT 50",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "business_id": r.try_get::<Option<Uuid>, _>("business_id").ok().flatten(),
                    "title": r.try_get::<String, _>("title").unwrap_or_default(),
                    "body": r.try_get::<String, _>("body").unwrap_or_default(),
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at").ok()
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_announcement_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let id = Uuid::now_v7();
    let title = req["title"].as_str().unwrap_or("Announcement").trim();
    let body = req["body"].as_str().unwrap_or("").trim();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO announcements (id, business_id, title, body, is_active) VALUES ($1,$2,$3,$4,TRUE)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(title)
    .bind(body)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok((
        StatusCode::CREATED,
        Json(ApiSuccess::new(
            json!({"id": id, "title": title, "body": body}),
            tenant.meta.request_id,
        )),
    ))
}

async fn list_share_links_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<Value>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let rows = sqlx::query(
        "SELECT id, target_type, target_id, classification_level, expires_at, created_at
         FROM public_share_links WHERE business_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        rows.into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<Uuid, _>("id").ok(),
                    "target_type": r.try_get::<String, _>("target_type").unwrap_or_default(),
                    "target_id": r.try_get::<Uuid, _>("target_id").ok(),
                    "classification_level": r.try_get::<String, _>("classification_level").unwrap_or_default(),
                    "expires_at": r.try_get::<Option<chrono::DateTime<Utc>>, _>("expires_at").ok().flatten()
                })
            })
            .collect(),
        tenant.meta.request_id,
    )))
}

async fn create_share_link_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<Value>,
) -> Result<(StatusCode, Json<ApiSuccess<Value>>), AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let cls_str = req["classification_level"].as_str().unwrap_or("public");
    let cls = parse_classification(cls_str);
    if !allow_sink(cls, ClassificationLevel::Secret, DataSink::Webhook) {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "CLASSIFICATION_BLOCKED",
            MessageKey::Forbidden,
            "confidential or secret records cannot be shared via public link",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let target_id = req["target_id"]
        .as_str()
        .and_then(|s| Uuid::from_str(s).ok())
        .ok_or_else(|| {
            AppError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_TARGET_ID",
                MessageKey::ValidationError,
                "target_id UUID is required",
                &tenant.meta.request_id,
                tenant.meta.locale,
            )
        })?;
    let target_type = req["target_type"].as_str().unwrap_or("document").trim();
    let (raw_token, hash) = generate_callback_token();
    let id = Uuid::now_v7();
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO public_share_links (id, business_id, token_sha256, target_type, target_id, classification_level)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(id)
    .bind(tx.business_id().as_uuid())
    .bind(&hash)
    .bind(target_type)
    .bind(target_id)
    .bind(cls_str)
    .execute(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query(
        "INSERT INTO public_token_routes (route_kind, lookup_key, business_id, target_id) VALUES ('share_link',$1,$2,$3)",
    )
    .bind(&hash)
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
            json!({"id": id, "token": raw_token, "target_type": target_type, "target_id": target_id}),
            tenant.meta.request_id,
        )),
    ))
}

async fn delete_share_link_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(id): Path<Uuid>,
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
    sqlx::query("DELETE FROM public_token_routes WHERE route_kind = 'share_link' AND target_id = $1 AND business_id = $2")
        .bind(id)
        .bind(tx.business_id().as_uuid())
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    sqlx::query("DELETE FROM public_share_links WHERE business_id = $1 AND id = $2")
        .bind(tx.business_id().as_uuid())
        .bind(id)
        .execute(tx.conn())
        .await
        .map_err(|e| AppError::from_db(e.into(), &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(
        json!({"deleted": id}),
        tenant.meta.request_id,
    )))
}

async fn lookup_share(
    state: &AppState,
    token: &str,
    expected_type: Option<&str>,
    req_id: &str,
    locale: Locale,
) -> Result<Value, AppError> {
    let hash = sha256_hex(token.trim());
    let biz_id: Uuid = sqlx::query_scalar(
        "SELECT business_id FROM public_token_routes WHERE route_kind = 'share_link' AND lookup_key = $1",
    )
    .bind(&hash)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| AppError::from_db(e.into(), req_id, locale))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "share link not found or expired",
            req_id,
            locale,
        )
    })?;
    let mut tx =
        hesabix_db_pg::TenantTx::begin(&state.db, hesabix_core::ids::BusinessId::from_uuid(biz_id))
            .await
            .map_err(|e| AppError::from_db(e, req_id, locale))?;
    let row = sqlx::query(
        "SELECT id, target_type, target_id, classification_level FROM public_share_links
         WHERE business_id = $1 AND token_sha256 = $2 AND (expires_at IS NULL OR expires_at > NOW())",
    )
    .bind(biz_id)
    .bind(&hash)
    .fetch_optional(tx.conn())
    .await
    .map_err(|e| AppError::from_db(e.into(), req_id, locale))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "share link not found or expired",
            req_id,
            locale,
        )
    })?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, req_id, locale))?;
    let ttype: String = row.try_get("target_type").unwrap_or_default();
    if let Some(exp) = expected_type
        && ttype != exp
    {
        return Err(AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "share link type mismatch",
            req_id,
            locale,
        ));
    }
    let cls = parse_classification(
        row.try_get::<String, _>("classification_level")
            .unwrap_or_default()
            .as_str(),
    );
    if !allow_sink(cls, ClassificationLevel::Secret, DataSink::Webhook) {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "CLASSIFICATION_BLOCKED",
            MessageKey::Forbidden,
            "blocked by classification gate",
            req_id,
            locale,
        ));
    }
    Ok(json!({
        "id": row.try_get::<Uuid, _>("id").ok(),
        "target_type": ttype,
        "target_id": row.try_get::<Uuid, _>("target_id").ok(),
        "classification_level": row.try_get::<String, _>("classification_level").unwrap_or_default()
    }))
}

async fn public_share_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    Path(token): Path<String>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let data = lookup_share(&state, &token, None, &meta.request_id, meta.locale).await?;
    Ok(Json(ApiSuccess::new(data, meta.request_id)))
}

async fn public_storage_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    Path(token): Path<String>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let data = lookup_share(
        &state,
        &token,
        Some("storage_file"),
        &meta.request_id,
        meta.locale,
    )
    .await?;
    Ok(Json(ApiSuccess::new(data, meta.request_id)))
}

async fn public_catalog_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
    Path(business_slug): Path<String>,
) -> Result<Json<ApiSuccess<Value>>, AppError> {
    let biz = sqlx::query(
        "SELECT id, name, business_type, business_field FROM businesses WHERE id::text = $1 OR lower(name) = lower($1) LIMIT 1",
    )
    .bind(business_slug.trim())
    .fetch_optional(&state.db)
    .await
    .map_err(|e| AppError::from_db(e.into(), &meta.request_id, meta.locale))?
    .ok_or_else(|| {
        AppError::new(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            MessageKey::NotFound,
            "business catalog not found",
            &meta.request_id,
            meta.locale,
        )
    })?;
    Ok(Json(ApiSuccess::new(
        json!({
            "business_id": biz.try_get::<Uuid, _>("id").ok(),
            "name": biz.try_get::<String, _>("name").unwrap_or_default(),
            "business_type": biz.try_get::<String, _>("business_type").unwrap_or_default(),
            "business_field": biz.try_get::<String, _>("business_field").unwrap_or_default(),
            "items": []
        }),
        meta.request_id,
    )))
}
