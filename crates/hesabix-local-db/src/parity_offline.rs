//! Offline-first SQLCipher CRUD + outbox enqueue for Wave 1–6 parity modules (`0003`).
//!
//! All numeric values are stored as exact decimal `TEXT` (zero SQLite `REAL`).

use crate::error::LocalDbError;
use crate::pool::LocalVault;
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

/// Summary row for offline-cached modules displayed in mobile/desktop hub screens.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineModuleSummary {
    /// Entity / module key.
    pub module_key: String,
    /// Row count currently cached in SQLCipher.
    pub row_count: i64,
    /// Number of queued outbox operations for this module.
    pub pending_sync: i64,
}

fn enqueue_parity_op(
    conn: &rusqlite::Connection,
    entity_type: &str,
    entity_id: &str,
    payload: &Value,
) -> Result<(), LocalDbError> {
    let op_id = Uuid::now_v7().to_string();
    let idem_key = Uuid::now_v7().to_string();
    let now_ms = Utc::now().timestamp_millis().max(0);
    let now_iso = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO outbox_ops (
            op_id, idempotency_key, entity_type, entity_id, op_kind, tier,
            base_version, hlc_ms, hlc_logical, hlc_node, payload_json, status, created_at
         ) VALUES (?1, ?2, ?3, ?4, 'create', 'master_merge', 0, ?5, 0, 0, ?6, 'queued', ?7)",
        params![
            op_id,
            idem_key,
            entity_type,
            entity_id,
            now_ms,
            serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_owned()),
            now_iso
        ],
    )?;
    Ok(())
}

/// Lists offline projects.
pub fn list_projects(vault: &LocalVault) -> Result<Vec<Value>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, name, budget, status, sync_state, created_at
             FROM projects ORDER BY created_at DESC LIMIT 200",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "code": r.get::<_, String>(1)?,
                    "name": r.get::<_, String>(2)?,
                    "budget": r.get::<_, String>(3)?,
                    "status": r.get::<_, String>(4)?,
                    "sync_state": r.get::<_, String>(5)?,
                    "created_at": r.get::<_, String>(6)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a project offline and enqueues its `project` sync op.
pub fn create_project(
    vault: &LocalVault,
    code: &str,
    name: &str,
    budget: &str,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let payload = json!({ "id": id, "code": code.trim(), "name": name.trim(), "budget": budget.trim(), "status": "active" });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO projects (id, code, name, budget, status, sync_state, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'active', 'pending_sync', ?5, ?5)",
            params![id, code.trim(), name.trim(), budget.trim(), now],
        )?;
        enqueue_parity_op(conn, "project", &id, &payload)?;
        Ok(payload)
    })
}

/// Lists offline frequent descriptions.
pub fn list_frequent_descriptions(vault: &LocalVault) -> Result<Vec<Value>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, scope, text_body, sync_state, created_at
             FROM frequent_descriptions ORDER BY created_at DESC LIMIT 200",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "scope": r.get::<_, String>(1)?,
                    "text_body": r.get::<_, String>(2)?,
                    "sync_state": r.get::<_, String>(3)?,
                    "created_at": r.get::<_, String>(4)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a frequent description offline and enqueues `frequent_description`.
pub fn create_frequent_description(
    vault: &LocalVault,
    scope: &str,
    text_body: &str,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let payload = json!({ "id": id, "scope": scope.trim(), "text_body": text_body.trim() });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO frequent_descriptions (id, scope, text_body, sync_state, created_at)
             VALUES (?1, ?2, ?3, 'pending_sync', ?4)",
            params![id, scope.trim(), text_body.trim(), now],
        )?;
        enqueue_parity_op(conn, "frequent_description", &id, &payload)?;
        Ok(payload)
    })
}

/// Saves a table column preset offline and enqueues `table_setting`.
pub fn save_table_preset(
    vault: &LocalVault,
    table_key: &str,
    preset_json: &Value,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let encoded = serde_json::to_string(preset_json).unwrap_or_else(|_| "{}".to_owned());
    let payload = json!({ "table_key": table_key.trim(), "preset_json": preset_json });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO table_presets (table_key, preset_json, sync_state, updated_at)
             VALUES (?1, ?2, 'pending_sync', ?3)
             ON CONFLICT(table_key) DO UPDATE SET preset_json=excluded.preset_json, sync_state='pending_sync', updated_at=excluded.updated_at",
            params![table_key.trim(), encoded, now],
        )?;
        enqueue_parity_op(conn, "table_setting", &id, &payload)?;
        Ok(payload)
    })
}

/// Lists saved table presets.
pub fn list_table_presets(vault: &LocalVault) -> Result<Vec<Value>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn
            .prepare("SELECT table_key, preset_json, sync_state, updated_at FROM table_presets")?;
        let rows = stmt
            .query_map([], |r| {
                let raw: String = r.get(1)?;
                let parsed: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
                Ok(json!({
                    "table_key": r.get::<_, String>(0)?,
                    "preset_json": parsed,
                    "sync_state": r.get::<_, String>(2)?,
                    "updated_at": r.get::<_, String>(3)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a warehouse bin location offline and enqueues `warehouse_location`.
pub fn create_warehouse_location(
    vault: &LocalVault,
    warehouse_id: Option<&str>,
    code: &str,
    label: &str,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let payload = json!({ "id": id, "warehouse_id": warehouse_id, "code": code.trim(), "label": label.trim() });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO warehouse_locations (id, warehouse_id, code, label, sync_state, created_at)
             VALUES (?1, ?2, ?3, ?4, 'pending_sync', ?5)",
            params![id, warehouse_id, code.trim(), label.trim(), now],
        )?;
        enqueue_parity_op(conn, "warehouse_location", &id, &payload)?;
        Ok(payload)
    })
}

/// Lists offline price lists.
pub fn list_price_lists(vault: &LocalVault) -> Result<Vec<Value>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, name, currency_code, items_json, is_active, sync_state, created_at
             FROM price_lists ORDER BY created_at DESC LIMIT 200",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let raw: String = r.get(3)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "name": r.get::<_, String>(1)?,
                    "currency_code": r.get::<_, String>(2)?,
                    "items_json": serde_json::from_str::<Value>(&raw).unwrap_or_else(|_| json!([])),
                    "is_active": r.get::<_, i64>(4)? != 0,
                    "sync_state": r.get::<_, String>(5)?,
                    "created_at": r.get::<_, String>(6)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a price list offline and enqueues `price_list`.
pub fn create_price_list(
    vault: &LocalVault,
    name: &str,
    currency_code: &str,
    items: &Value,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let encoded = serde_json::to_string(items).unwrap_or_else(|_| "[]".to_owned());
    let payload = json!({ "id": id, "name": name.trim(), "currency_code": currency_code.trim(), "items_json": items });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO price_lists (id, name, currency_code, items_json, is_active, sync_state, created_at)
             VALUES (?1, ?2, ?3, ?4, 1, 'pending_sync', ?5)",
            params![id, name.trim(), currency_code.trim(), encoded, now],
        )?;
        enqueue_parity_op(conn, "price_list", &id, &payload)?;
        Ok(payload)
    })
}

/// Lists offline BOM definitions.
pub fn list_boms(vault: &LocalVault) -> Result<Vec<Value>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, product_id, name, overhead_cost, components_json, sync_state, created_at
             FROM boms ORDER BY created_at DESC LIMIT 200",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let raw: String = r.get(4)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "product_id": r.get::<_, Option<String>>(1)?,
                    "name": r.get::<_, String>(2)?,
                    "overhead_cost": r.get::<_, String>(3)?,
                    "components_json": serde_json::from_str::<Value>(&raw).unwrap_or_else(|_| json!([])),
                    "sync_state": r.get::<_, String>(5)?,
                    "created_at": r.get::<_, String>(6)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a BOM offline and enqueues `bom`.
pub fn create_bom(
    vault: &LocalVault,
    product_id: Option<&str>,
    name: &str,
    overhead_cost: &str,
    components: &Value,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let encoded = serde_json::to_string(components).unwrap_or_else(|_| "[]".to_owned());
    let payload = json!({ "id": id, "product_id": product_id, "name": name.trim(), "overhead_cost": overhead_cost.trim(), "components_json": components });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO boms (id, product_id, name, overhead_cost, components_json, sync_state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending_sync', ?6)",
            params![id, product_id, name.trim(), overhead_cost.trim(), encoded, now],
        )?;
        enqueue_parity_op(conn, "bom", &id, &payload)?;
        Ok(payload)
    })
}

/// Creates a production order offline and enqueues `production_order`.
pub fn create_production_order(
    vault: &LocalVault,
    bom_id: &str,
    order_code: &str,
    quantity: &str,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let payload = json!({ "id": id, "bom_id": bom_id.trim(), "order_code": order_code.trim(), "quantity": quantity.trim(), "status": "planned" });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO production_orders (id, bom_id, order_code, quantity, status, sync_state, created_at)
             VALUES (?1, ?2, ?3, ?4, 'planned', 'pending_sync', ?5)",
            params![id, bom_id.trim(), order_code.trim(), quantity.trim(), now],
        )?;
        enqueue_parity_op(conn, "production_order", &id, &payload)?;
        Ok(payload)
    })
}

/// Lists offline CRM leads.
pub fn list_crm_leads(vault: &LocalVault) -> Result<Vec<Value>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, full_name, phone, email, source, stage, estimated_value, notes, sync_state, created_at
             FROM crm_leads ORDER BY created_at DESC LIMIT 200",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "full_name": r.get::<_, String>(1)?,
                    "phone": r.get::<_, Option<String>>(2)?,
                    "email": r.get::<_, Option<String>>(3)?,
                    "source": r.get::<_, Option<String>>(4)?,
                    "stage": r.get::<_, String>(5)?,
                    "estimated_value": r.get::<_, String>(6)?,
                    "notes": r.get::<_, Option<String>>(7)?,
                    "sync_state": r.get::<_, String>(8)?,
                    "created_at": r.get::<_, String>(9)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a CRM lead offline and enqueues `crm_lead`.
pub fn create_crm_lead(
    vault: &LocalVault,
    full_name: &str,
    phone: Option<&str>,
    stage: &str,
    estimated_value: &str,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let payload = json!({
        "id": id,
        "full_name": full_name.trim(),
        "phone": phone,
        "stage": stage.trim(),
        "estimated_value": estimated_value.trim()
    });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO crm_leads (id, full_name, phone, stage, estimated_value, sync_state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending_sync', ?6)",
            params![id, full_name.trim(), phone, stage.trim(), estimated_value.trim(), now],
        )?;
        enqueue_parity_op(conn, "crm_lead", &id, &payload)?;
        Ok(payload)
    })
}

/// Lists offline distribution visits.
pub fn list_distribution_visits(vault: &LocalVault) -> Result<Vec<Value>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, route_name, person_name, visit_date, outcome, notes, sync_state, created_at
             FROM distribution_visits ORDER BY created_at DESC LIMIT 200",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "route_name": r.get::<_, Option<String>>(1)?,
                    "person_name": r.get::<_, String>(2)?,
                    "visit_date": r.get::<_, String>(3)?,
                    "outcome": r.get::<_, String>(4)?,
                    "notes": r.get::<_, Option<String>>(5)?,
                    "sync_state": r.get::<_, String>(6)?,
                    "created_at": r.get::<_, String>(7)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Creates a distribution visit offline and enqueues `distribution_visit`.
pub fn create_distribution_visit(
    vault: &LocalVault,
    route_name: Option<&str>,
    person_name: &str,
    visit_date: &str,
    outcome: &str,
) -> Result<Value, LocalDbError> {
    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let payload = json!({
        "id": id,
        "route_name": route_name,
        "person_name": person_name.trim(),
        "visit_date": visit_date.trim(),
        "outcome": outcome.trim()
    });
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT INTO distribution_visits (id, route_name, person_name, visit_date, outcome, sync_state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending_sync', ?6)",
            params![id, route_name, person_name.trim(), visit_date.trim(), outcome.trim(), now],
        )?;
        enqueue_parity_op(conn, "distribution_visit", &id, &payload)?;
        Ok(payload)
    })
}

/// Replaces cached plugin metadata inside SQLCipher.
pub fn cache_tenant_plugins(vault: &LocalVault, plugins: &[Value]) -> Result<(), LocalDbError> {
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        conn.execute("DELETE FROM tenant_plugins_cache", [])?;
        for p in plugins {
            conn.execute(
                "INSERT INTO tenant_plugins_cache (plugin_id, name, version, offline_capability, is_enabled, config_json, cached_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    p["id"].as_str().unwrap_or(""),
                    p["name"].as_str().unwrap_or(""),
                    p["version"].as_str().unwrap_or("0.2.0"),
                    p["offline_capability"].as_str().unwrap_or("online_only"),
                    i64::from(p["is_enabled"].as_bool().unwrap_or(false)),
                    serde_json::to_string(&p["config_json"]).unwrap_or_else(|_| "{}".to_owned()),
                    now
                ],
            )?;
        }
        Ok(())
    })
}

/// Replaces cached notifications inside SQLCipher.
pub fn cache_notifications(vault: &LocalVault, items: &[Value]) -> Result<(), LocalDbError> {
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        conn.execute("DELETE FROM notifications_cache", [])?;
        for n in items {
            conn.execute(
                "INSERT INTO notifications_cache (id, channel, title, body, read_at, cached_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    n["id"].as_str().unwrap_or(""),
                    n["channel"].as_str().unwrap_or("in_app"),
                    n["title"].as_str().unwrap_or(""),
                    n["body"].as_str().unwrap_or(""),
                    n["read_at"].as_str(),
                    now
                ],
            )?;
        }
        Ok(())
    })
}

/// Summarizes row counts and queued outbox ops across all 9 offline-writable parity modules.
pub fn list_offline_modules_summary(
    vault: &LocalVault,
) -> Result<Vec<OfflineModuleSummary>, LocalDbError> {
    const MODULES: &[(&str, &str)] = &[
        ("project", "projects"),
        ("frequent_description", "frequent_descriptions"),
        ("table_setting", "table_presets"),
        ("warehouse_location", "warehouse_locations"),
        ("price_list", "price_lists"),
        ("bom", "boms"),
        ("production_order", "production_orders"),
        ("crm_lead", "crm_leads"),
        ("distribution_visit", "distribution_visits"),
    ];
    vault.with_conn(|conn| {
        let mut out = Vec::with_capacity(MODULES.len());
        for (entity, table) in MODULES {
            let count: i64 =
                conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
            let pending: i64 = conn.query_row(
                "SELECT COUNT(*) FROM outbox_ops WHERE entity_type = ?1 AND status = 'queued'",
                params![entity],
                |r| r.get(0),
            )?;
            out.push(OfflineModuleSummary {
                module_key: (*entity).to_owned(),
                row_count: count,
                pending_sync: pending,
            });
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key_store::VaultDek;

    #[test]
    fn all_nine_offline_modules_crud_and_enqueue_outbox() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = std::env::temp_dir().join(format!("hesabix-parity-{}", Uuid::now_v7()));
        let path = dir.join("vault.db");
        let dek = VaultDek::from_bytes([7u8; 32]);
        let vault = LocalVault::open(&path, &dek)?;

        create_project(&vault, "PRJ-1", "پروژه نمونه", "5000000")?;
        create_frequent_description(&vault, "journal", "بابت خرید ملزومات")?;
        save_table_preset(&vault, "invoices", &json!({"columns": ["code", "date"]}))?;
        create_warehouse_location(&vault, None, "A-01", "راهرو الف")?;
        create_price_list(&vault, "عمده فروشی", "IRR", &json!([]))?;
        let bom = create_bom(&vault, None, "فرمول ۱", "25000", &json!([]))?;
        let bom_id = bom["id"].as_str().unwrap_or("");
        create_production_order(&vault, bom_id, "PO-1", "10")?;
        create_crm_lead(&vault, "مشتری جدید", Some("09120000000"), "new", "1200000")?;
        create_distribution_visit(
            &vault,
            Some("مسیر ۱"),
            "فروشگاه مرکزی",
            "2026-12-19",
            "visited",
        )?;

        let summary = list_offline_modules_summary(&vault)?;
        assert_eq!(summary.len(), 9);
        for item in &summary {
            assert_eq!(item.row_count, 1, "expected 1 row for {}", item.module_key);
            assert_eq!(
                item.pending_sync, 1,
                "expected 1 queued op for {}",
                item.module_key
            );
        }
        cache_tenant_plugins(
            &vault,
            &[
                json!({"id": "ir.hesabix.crm", "name": "CRM", "version": "0.2.0", "offline_capability": "offline_writable", "is_enabled": true, "config_json": {}}),
            ],
        )?;
        cache_notifications(
            &vault,
            &[
                json!({"id": Uuid::now_v7().to_string(), "channel": "in_app", "title": "اعلان", "body": "متن"}),
            ],
        )?;
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
