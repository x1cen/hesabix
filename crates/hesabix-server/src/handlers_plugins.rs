//! ADR-014 plugin runtime HTTP handlers (per-tenant enable/disable, config, logs).

use crate::error::AppError;
use crate::extractors::Tenant;
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::repos_plugins::{self, PluginExecutionLogRow, TenantPluginRow};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::i18n::MessageKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Combined plugin catalog entry joining compiled manifest with active tenant state.
#[derive(Debug, Clone, Serialize)]
pub struct TenantPluginStatusDto {
    /// Plugin identifier.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Version string.
    pub version: String,
    /// Offline tier.
    pub offline_capability: hesabix_plugin_sdk::OfflineCapability,
    /// True if enabled for this tenant.
    pub is_enabled: bool,
    /// Tenant configuration JSON.
    pub config_json: Value,
}

#[derive(Deserialize)]
struct PluginConfigReq {
    config_json: Value,
}

#[derive(Deserialize)]
struct LogsQuery {
    limit: Option<i64>,
}

/// Builds the plugin runtime sub-router mounted under `/api/v2`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/businesses/plugins", get(list_business_plugins_handler))
        .route(
            "/businesses/plugins/{plugin_id}/enable",
            post(enable_plugin_handler),
        )
        .route(
            "/businesses/plugins/{plugin_id}/disable",
            post(disable_plugin_handler),
        )
        .route(
            "/businesses/plugins/{plugin_id}/config",
            put(update_plugin_config_handler),
        )
        .route("/businesses/plugins/logs", get(list_plugin_logs_handler))
}

async fn list_business_plugins_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<Vec<TenantPluginStatusDto>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let states = repos_plugins::list_tenant_plugins(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let merged = state
        .plugin_registry
        .manifests()
        .iter()
        .map(|m| {
            let row = states.iter().find(|s| s.plugin_id == m.id);
            TenantPluginStatusDto {
                id: m.id.clone(),
                name: m.name.clone(),
                version: m.version.clone(),
                offline_capability: m.offline_capability,
                is_enabled: row.is_some_and(|r| r.is_enabled),
                config_json: row.map_or_else(|| serde_json::json!({}), |r| r.config_json.clone()),
            }
        })
        .collect();
    Ok(Json(ApiSuccess::new(merged, tenant.meta.request_id)))
}

async fn toggle_plugin(
    state: AppState,
    tenant: Tenant,
    plugin_id: String,
    enabled: bool,
) -> Result<Json<ApiSuccess<TenantPluginRow>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !state.plugin_registry.has_plugin(&plugin_id) {
        return Err(AppError::new(
            StatusCode::NOT_FOUND,
            "PLUGIN_NOT_FOUND",
            MessageKey::NotFound,
            "unknown plugin id",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let row = repos_plugins::set_tenant_plugin_enabled(&mut tx, &plugin_id, enabled)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    repos_plugins::record_plugin_execution_log(
        &mut tx,
        &plugin_id,
        if enabled { "enable" } else { "disable" },
        "ok",
        0,
        &serde_json::json!({ "user_id": tenant.ctx.user_id }),
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(row, tenant.meta.request_id)))
}

async fn enable_plugin_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(plugin_id): Path<String>,
) -> Result<Json<ApiSuccess<TenantPluginRow>>, AppError> {
    toggle_plugin(state, tenant, plugin_id, true).await
}

async fn disable_plugin_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(plugin_id): Path<String>,
) -> Result<Json<ApiSuccess<TenantPluginRow>>, AppError> {
    toggle_plugin(state, tenant, plugin_id, false).await
}

async fn update_plugin_config_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Path(plugin_id): Path<String>,
    Json(req): Json<PluginConfigReq>,
) -> Result<Json<ApiSuccess<TenantPluginRow>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if !state.plugin_registry.has_plugin(&plugin_id) {
        return Err(AppError::new(
            StatusCode::NOT_FOUND,
            "PLUGIN_NOT_FOUND",
            MessageKey::NotFound,
            "unknown plugin id",
            &tenant.meta.request_id,
            tenant.meta.locale,
        ));
    }
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let row = repos_plugins::update_tenant_plugin_config(&mut tx, &plugin_id, &req.config_json)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(row, tenant.meta.request_id)))
}

async fn list_plugin_logs_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Query(q): Query<LogsQuery>,
) -> Result<Json<ApiSuccess<Vec<PluginExecutionLogRow>>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let logs = repos_plugins::list_plugin_execution_logs(&mut tx, q.limit.unwrap_or(50))
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    Ok(Json(ApiSuccess::new(logs, tenant.meta.request_id)))
}

/// Dispatches an ADR-014 lifecycle event to plugins enabled for the active tenant
/// and records execution audit rows inside the same transaction.
pub(crate) async fn dispatch_tenant_event(
    state: &AppState,
    tx: &mut hesabix_db_pg::TenantTx<'_>,
    event: hesabix_plugin_sdk::PluginEvent,
    request_id: &str,
    locale: hesabix_proto::i18n::Locale,
) -> Result<(), AppError> {
    let states = repos_plugins::list_tenant_plugins(tx)
        .await
        .map_err(|e| AppError::from_db(e, request_id, locale))?;
    let enabled: std::collections::BTreeSet<String> = states
        .into_iter()
        .filter(|r| r.is_enabled)
        .map(|r| r.plugin_id)
        .collect();
    if enabled.is_empty() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    match state.plugin_registry.dispatch_event(&enabled, &event) {
        Ok(results) => {
            let elapsed_ms = i32::try_from(started.elapsed().as_millis()).unwrap_or(0);
            for r in results {
                repos_plugins::record_plugin_execution_log(
                    tx,
                    &r.plugin_id,
                    &r.event_name,
                    &r.status,
                    elapsed_ms,
                    &serde_json::json!({ "detail": r.detail }),
                )
                .await
                .map_err(|e| AppError::from_db(e, request_id, locale))?;
            }
            Ok(())
        }
        Err((err, results)) => {
            let elapsed_ms = i32::try_from(started.elapsed().as_millis()).unwrap_or(0);
            for r in results {
                let _ = repos_plugins::record_plugin_execution_log(
                    tx,
                    &r.plugin_id,
                    &r.event_name,
                    &r.status,
                    elapsed_ms,
                    &serde_json::json!({ "detail": r.detail }),
                )
                .await;
            }
            Err(AppError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "PLUGIN_REJECTED",
                MessageKey::ValidationError,
                err.to_string(),
                request_id,
                locale,
            ))
        }
    }
}
