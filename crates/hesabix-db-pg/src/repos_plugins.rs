//! PostgreSQL repositories for ADR-014 plugin enablement & execution logs (`0011`).

use crate::error::DbError;
use crate::sqlx;
use crate::sqlx::Row;
use crate::tenant_tx::TenantTx;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use uuid::Uuid;

/// Per-tenant plugin state record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantPluginRow {
    /// Plugin identifier.
    pub plugin_id: String,
    /// Enabled flag.
    pub is_enabled: bool,
    /// Per-tenant configuration JSON.
    pub config_json: Value,
    /// Install timestamp.
    pub installed_at: DateTime<Utc>,
    /// Updated timestamp.
    pub updated_at: DateTime<Utc>,
}

/// Plugin hook execution audit log entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginExecutionLogRow {
    /// Log ID.
    pub id: Uuid,
    /// Plugin ID.
    pub plugin_id: String,
    /// Hook/event name.
    pub hook_name: String,
    /// Execution status.
    pub status: String,
    /// Duration in ms.
    pub duration_ms: i32,
    /// Structured details.
    pub details: Value,
    /// Timestamp.
    pub created_at: DateTime<Utc>,
}

/// Lists all tenant plugin states.
pub async fn list_tenant_plugins(tx: &mut TenantTx<'_>) -> Result<Vec<TenantPluginRow>, DbError> {
    let rows = sqlx::query(
        "SELECT plugin_id, is_enabled, config_json, installed_at, updated_at
         FROM tenant_plugins WHERE business_id = $1 ORDER BY plugin_id ASC",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(TenantPluginRow {
                plugin_id: r.try_get("plugin_id")?,
                is_enabled: r.try_get("is_enabled")?,
                config_json: r.try_get("config_json")?,
                installed_at: r.try_get("installed_at")?,
                updated_at: r.try_get("updated_at")?,
            })
        })
        .collect()
}

/// Returns the set of enabled `plugin_id`s for the active tenant.
pub async fn enabled_plugin_ids(tx: &mut TenantTx<'_>) -> Result<BTreeSet<String>, DbError> {
    let rows = sqlx::query(
        "SELECT plugin_id FROM tenant_plugins WHERE business_id = $1 AND is_enabled = TRUE",
    )
    .bind(tx.business_id().as_uuid())
    .fetch_all(tx.conn())
    .await?;
    let mut set = BTreeSet::new();
    for r in rows {
        set.insert(r.try_get::<String, _>("plugin_id")?);
    }
    Ok(set)
}

/// Enables or disables a plugin for the active tenant.
pub async fn set_tenant_plugin_enabled(
    tx: &mut TenantTx<'_>,
    plugin_id: &str,
    is_enabled: bool,
) -> Result<TenantPluginRow, DbError> {
    let now = Utc::now();
    let row = sqlx::query(
        "INSERT INTO tenant_plugins (business_id, plugin_id, is_enabled, config_json, installed_at, updated_at)
         VALUES ($1,$2,$3,'{}'::jsonb,$4,$4)
         ON CONFLICT (business_id, plugin_id)
         DO UPDATE SET is_enabled = EXCLUDED.is_enabled, updated_at = EXCLUDED.updated_at
         RETURNING plugin_id, is_enabled, config_json, installed_at, updated_at",
    )
    .bind(tx.business_id().as_uuid())
    .bind(plugin_id)
    .bind(is_enabled)
    .bind(now)
    .fetch_one(tx.conn())
    .await?;
    Ok(TenantPluginRow {
        plugin_id: row.try_get("plugin_id")?,
        is_enabled: row.try_get("is_enabled")?,
        config_json: row.try_get("config_json")?,
        installed_at: row.try_get("installed_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

/// Updates a tenant plugin's configuration JSON.
pub async fn update_tenant_plugin_config(
    tx: &mut TenantTx<'_>,
    plugin_id: &str,
    config_json: &Value,
) -> Result<TenantPluginRow, DbError> {
    let now = Utc::now();
    let row = sqlx::query(
        "INSERT INTO tenant_plugins (business_id, plugin_id, is_enabled, config_json, installed_at, updated_at)
         VALUES ($1,$2,FALSE,$3,$4,$4)
         ON CONFLICT (business_id, plugin_id)
         DO UPDATE SET config_json = EXCLUDED.config_json, updated_at = EXCLUDED.updated_at
         RETURNING plugin_id, is_enabled, config_json, installed_at, updated_at",
    )
    .bind(tx.business_id().as_uuid())
    .bind(plugin_id)
    .bind(config_json)
    .bind(now)
    .fetch_one(tx.conn())
    .await?;
    Ok(TenantPluginRow {
        plugin_id: row.try_get("plugin_id")?,
        is_enabled: row.try_get("is_enabled")?,
        config_json: row.try_get("config_json")?,
        installed_at: row.try_get("installed_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

/// Appends a plugin hook execution audit entry.
pub async fn record_plugin_execution_log(
    tx: &mut TenantTx<'_>,
    plugin_id: &str,
    hook_name: &str,
    status: &str,
    duration_ms: i32,
    details: &Value,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO plugin_execution_logs (id, business_id, plugin_id, hook_name, status, duration_ms, details)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(Uuid::now_v7())
    .bind(tx.business_id().as_uuid())
    .bind(plugin_id)
    .bind(hook_name)
    .bind(status)
    .bind(duration_ms.max(0))
    .bind(details)
    .execute(tx.conn())
    .await?;
    Ok(())
}

/// Lists recent plugin execution logs newest-first.
pub async fn list_plugin_execution_logs(
    tx: &mut TenantTx<'_>,
    limit: i64,
) -> Result<Vec<PluginExecutionLogRow>, DbError> {
    let rows = sqlx::query(
        "SELECT id, plugin_id, hook_name, status, duration_ms, details, created_at
         FROM plugin_execution_logs WHERE business_id = $1 ORDER BY created_at DESC LIMIT $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(limit.clamp(1, 200))
    .fetch_all(tx.conn())
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(PluginExecutionLogRow {
                id: r.try_get("id")?,
                plugin_id: r.try_get("plugin_id")?,
                hook_name: r.try_get("hook_name")?,
                status: r.try_get("status")?,
                duration_ms: r.try_get("duration_ms")?,
                details: r.try_get("details")?,
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}
