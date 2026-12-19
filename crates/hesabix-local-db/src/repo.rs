//! Atomic local-first repositories, FTS5 Persian search, provisional codes & outbox queue.

use crate::error::LocalDbError;
use crate::pool::LocalVault;
use chrono::Utc;
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{BusinessId, DeviceId, DocumentId, IdempotencyKey, OpId};
use hesabix_core::numbering::ProvisionalCode;
use hesabix_core::text::search_fold;
use hesabix_proto::accounting::{PersonDto, ProductDto};
use hesabix_proto::sync::{
    ConflictReason, OutboxOpDto, SyncConflictDto, SyncEventDto, SyncOpKind, SyncTier,
};
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

/// Local sync metadata row.
#[derive(Debug, Clone)]
pub struct LocalSyncMeta {
    /// Business ID.
    pub business_id: BusinessId,
    /// Device ID.
    pub device_id: DeviceId,
    /// Short device badge (`4..=8` uppercase alphanumeric).
    pub device_short: String,
    /// Last pulled monotonic `server_seq`.
    pub last_server_seq: i64,
    /// Last successful sync timestamp.
    pub last_sync_at: Option<String>,
    /// Current local HLC.
    pub hlc: Hlc,
}

/// Initializes `sync_meta` once per fresh vault.
pub fn init_sync_meta(
    vault: &LocalVault,
    business_id: BusinessId,
    device_id: DeviceId,
    device_short: &str,
) -> Result<(), LocalDbError> {
    let tag = device_short.to_ascii_uppercase();
    let node_id = u64::from_be_bytes(
        device_id.as_uuid().as_bytes()[..8]
            .try_into()
            .unwrap_or([0u8; 8]),
    );
    vault.with_conn(|conn| {
        conn.execute(
            "INSERT OR IGNORE INTO sync_meta (id, business_id, device_id, device_short, last_server_seq, hlc_ms, hlc_logical, hlc_node)
             VALUES (1, ?1, ?2, ?3, 0, 0, 0, ?4)",
            params![business_id.to_string(), device_id.to_string(), tag, i64::from_ne_bytes(node_id.to_ne_bytes())],
        )?;
        Ok(())
    })
}

/// Updates the active remote `business_id` stored in `sync_meta`.
pub fn update_sync_business_id(
    vault: &LocalVault,
    business_id: BusinessId,
) -> Result<(), LocalDbError> {
    vault.with_conn(|conn| {
        conn.execute(
            "UPDATE sync_meta SET business_id = ?1 WHERE id = 1",
            params![business_id.to_string()],
        )?;
        Ok(())
    })
}

/// Reads `sync_meta`.
pub fn get_sync_meta(vault: &LocalVault) -> Result<LocalSyncMeta, LocalDbError> {
    vault.with_conn(|conn| {
        conn.query_row(
            "SELECT business_id, device_id, device_short, last_server_seq, last_sync_at, hlc_ms, hlc_logical, hlc_node
             FROM sync_meta WHERE id = 1",
            [],
            |r| {
                let biz_s: String = r.get(0)?;
                let dev_s: String = r.get(1)?;
                let hlc_ms: i64 = r.get(5)?;
                let hlc_log: i64 = r.get(6)?;
                let hlc_node: i64 = r.get(7)?;
                Ok((biz_s, dev_s, r.get(2)?, r.get(3)?, r.get(4)?, hlc_ms, hlc_log, hlc_node))
            },
        )
        .map_err(LocalDbError::from)
        .and_then(|(biz_s, dev_s, device_short, last_server_seq, last_sync_at, hlc_ms, hlc_log, hlc_node)| {
            let business_id = biz_s
                .parse::<BusinessId>()
                .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
            let device_id = dev_s
                .parse::<DeviceId>()
                .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
            Ok(LocalSyncMeta {
                business_id,
                device_id,
                device_short,
                last_server_seq,
                last_sync_at,
                hlc: Hlc::new(
                    u64::try_from(hlc_ms.max(0)).unwrap_or(0),
                    u16::try_from(hlc_log.clamp(0, i64::from(u16::MAX))).unwrap_or(0),
                    u64::from_ne_bytes(hlc_node.to_ne_bytes()),
                ),
            })
        })
    })
}

/// Allocates the next immutable offline provisional code inside the caller's transaction.
fn next_provisional_code(
    conn: &rusqlite::Connection,
    doc_type: &str,
) -> Result<String, LocalDbError> {
    let device_short: String =
        conn.query_row("SELECT device_short FROM sync_meta WHERE id = 1", [], |r| {
            r.get(0)
        })?;
    conn.execute(
        "INSERT OR IGNORE INTO local_device_counters (doc_type, next_seq) VALUES (?1, 1)",
        params![doc_type],
    )?;
    let seq: i64 = conn.query_row(
        "SELECT next_seq FROM local_device_counters WHERE doc_type = ?1",
        params![doc_type],
        |r| r.get(0),
    )?;
    conn.execute(
        "UPDATE local_device_counters SET next_seq = ?2 WHERE doc_type = ?1",
        params![doc_type, seq + 1],
    )?;
    let prov = ProvisionalCode::new(&device_short, u64::try_from(seq.max(1)).unwrap_or(1))?;
    Ok(prov.format_badge())
}

fn tick_local_hlc(conn: &rusqlite::Connection) -> Result<Hlc, LocalDbError> {
    let (ms, log, node): (i64, i64, i64) = conn.query_row(
        "SELECT hlc_ms, hlc_logical, hlc_node FROM sync_meta WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let cur = Hlc::new(
        u64::try_from(ms.max(0)).unwrap_or(0),
        u16::try_from(log.clamp(0, i64::from(u16::MAX))).unwrap_or(0),
        u64::from_ne_bytes(node.to_ne_bytes()),
    );
    let now_ms = u64::try_from(Utc::now().timestamp_millis().max(0)).unwrap_or(0);
    let next = cur.tick(now_ms);
    conn.execute(
        "UPDATE sync_meta SET hlc_ms = ?1, hlc_logical = ?2 WHERE id = 1",
        params![
            i64::try_from(next.physical_ms).unwrap_or(i64::MAX),
            i64::from(next.logical)
        ],
    )?;
    Ok(next)
}

/// Atomically creates a local `Person` + updates FTS5 + appends Tier 1 `outbox_ops` row.
pub fn create_person_local(
    vault: &LocalVault,
    dto: &PersonDto,
    depends_on: Option<OpId>,
) -> Result<OpId, LocalDbError> {
    let op_id = OpId::new_v7();
    let idem = IdempotencyKey::new_v7();
    let now = Utc::now().to_rfc3339();
    let fold = search_fold(&dto.alias_name);
    let payload = serde_json::to_string(dto)?;
    let types_json = serde_json::to_string(&dto.person_types)?;

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let hlc = tick_local_hlc(&tx)?;
        tx.execute(
            "INSERT INTO persons (id, person_group_id, code, alias_name, search_fold, person_types_json, phone, email, address, national_id, server_version, sync_state, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,0,'pending_sync',?11)",
            params![
                dto.id.to_string(),
                dto.person_group_id.map(|g| g.to_string()),
                dto.code,
                dto.alias_name,
                fold,
                types_json,
                dto.phone,
                dto.email,
                dto.address,
                dto.national_id,
                now
            ],
        )?;
        tx.execute(
            "INSERT INTO fts_persons (person_id, search_fold, code) VALUES (?1, ?2, ?3)",
            params![dto.id.to_string(), fold, dto.code],
        )?;
        tx.execute(
            "INSERT INTO outbox_ops (op_id, idempotency_key, entity_type, entity_id, op_kind, tier, base_version, hlc_ms, hlc_logical, hlc_node, depends_on_op_id, payload_json, status, created_at)
             VALUES (?1,?2,'person',?3,'create','master_merge',0,?4,?5,?6,?7,?8,'queued',?9)",
            params![
                op_id.to_string(),
                idem.to_string(),
                dto.id.to_string(),
                i64::try_from(hlc.physical_ms).unwrap_or(0),
                i64::from(hlc.logical),
                i64::from_ne_bytes(hlc.node_id.to_ne_bytes()),
                depends_on.map(|d| d.to_string()),
                payload,
                now
            ],
        )?;
        tx.commit()?;
        Ok(op_id)
    })
}

/// Atomically inserts a local `Product` + FTS5 index + optional Tier 1 `outbox_ops` row.
pub fn upsert_product_local(
    vault: &LocalVault,
    dto: &ProductDto,
    enqueue_outbox: bool,
) -> Result<Option<OpId>, LocalDbError> {
    let now = Utc::now().to_rfc3339();
    let fold = search_fold(&dto.name);
    let payload = serde_json::to_string(dto)?;
    let item_type = serde_json::to_value(dto.item_type)?
        .as_str()
        .unwrap_or("product")
        .to_owned();

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO products (id, category_id, code, name, search_fold, item_type, sale_price, purchase_price, barcode, unit, server_version, sync_state, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![
                dto.id.to_string(),
                dto.category_id.map(|c| c.to_string()),
                dto.code,
                dto.name,
                fold,
                item_type,
                dto.sale_price.to_normalized_string(),
                dto.purchase_price.to_normalized_string(),
                dto.barcode,
                dto.unit,
                dto.version,
                if enqueue_outbox { "pending_sync" } else { "synced" },
                now
            ],
        )?;
        tx.execute("DELETE FROM fts_products WHERE product_id = ?1", params![dto.id.to_string()])?;
        tx.execute(
            "INSERT INTO fts_products (product_id, search_fold, code, barcode) VALUES (?1, ?2, ?3, ?4)",
            params![dto.id.to_string(), fold, dto.code, dto.barcode.clone().unwrap_or_default()],
        )?;
        let out_op = if enqueue_outbox {
            let op_id = OpId::new_v7();
            let idem = IdempotencyKey::new_v7();
            let hlc = tick_local_hlc(&tx)?;
            tx.execute(
                "INSERT INTO outbox_ops (op_id, idempotency_key, entity_type, entity_id, op_kind, tier, base_version, hlc_ms, hlc_logical, hlc_node, payload_json, status, created_at)
                 VALUES (?1,?2,'product',?3,'create','master_merge',0,?4,?5,?6,?7,'queued',?8)",
                params![
                    op_id.to_string(),
                    idem.to_string(),
                    dto.id.to_string(),
                    i64::try_from(hlc.physical_ms).unwrap_or(0),
                    i64::from(hlc.logical),
                    i64::from_ne_bytes(hlc.node_id.to_ne_bytes()),
                    payload,
                    now
                ],
            )?;
            Some(op_id)
        } else {
            None
        };
        tx.commit()?;
        Ok(out_op)
    })
}

/// Fast ZWNJ-folded FTS5 product search (`< 50 ms` across 50,000 products).
pub fn search_products_fts(
    vault: &LocalVault,
    query: &str,
    limit: i64,
) -> Result<Vec<(String, String, String, String)>, LocalDbError> {
    let folded = search_fold(query);
    if folded.is_empty() {
        return Ok(Vec::new());
    }
    // Quote tokens safely as prefix search terms so FTS5 operators cannot be injected.
    let fts_query = folded
        .split_whitespace()
        .map(|t| format!("\"{}\"*", t.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" AND ");
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT p.id, p.code, p.name, p.sale_price
             FROM fts_products f
             JOIN products p ON p.id = f.product_id
             WHERE fts_products MATCH ?1
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![fts_query, limit.clamp(1, 200)], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Input parameters for creating a local offline Tier 2 document.
pub struct NewOfflineDocument<'a> {
    /// Document UUIDv7.
    pub doc_id: DocumentId,
    /// Fiscal year identifier.
    pub fiscal_year_id: &'a str,
    /// Currency identifier.
    pub currency_id: &'a str,
    /// Document ISO date string (`YYYY-MM-DD`).
    pub document_date: &'a str,
    /// Document type discriminator (e.g. `"invoice_sales"`).
    pub document_type: &'a str,
    /// Optional human-readable description.
    pub description: Option<&'a str>,
    /// Full document JSON payload.
    pub payload: serde_json::Value,
    /// Optional causal parent operation ID.
    pub depends_on: Option<OpId>,
}

/// Result row from [`find_local_document_by_any_code`]: `(id, canonical_code, provisional_code, sync_state)`.
pub type LocalDocumentCodeRow = (String, Option<String>, Option<String>, String);

/// Atomically creates an offline Tier 2 document with an immutable `OFF-...` provisional code
/// and appends an `AppendOnlyFinancial` outbox operation.
pub fn create_document_offline(
    vault: &LocalVault,
    input: NewOfflineDocument<'_>,
) -> Result<(OpId, String), LocalDbError> {
    let NewOfflineDocument {
        doc_id,
        fiscal_year_id,
        currency_id,
        document_date,
        document_type,
        description,
        mut payload,
        depends_on,
    } = input;
    let op_id = OpId::new_v7();
    let idem = IdempotencyKey::new_v7();
    let now = Utc::now().to_rfc3339();

    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let prov = next_provisional_code(&tx, document_type)?;
        let hlc = tick_local_hlc(&tx)?;
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("provisional_code".to_owned(), serde_json::Value::String(prov.clone()));
        }
        let payload_s = serde_json::to_string(&payload)?;
        tx.execute(
            "INSERT INTO documents (id, fiscal_year_id, currency_id, code, provisional_code, document_date, document_type, status, description, payload_json, server_version, sync_state, created_at, updated_at)
             VALUES (?1,?2,?3,NULL,?4,?5,?6,'posted',?7,?8,0,'pending_sync',?9,?9)",
            params![
                doc_id.to_string(),
                fiscal_year_id,
                currency_id,
                prov,
                document_date,
                document_type,
                description,
                payload_s,
                now
            ],
        )?;
        tx.execute(
            "INSERT INTO outbox_ops (op_id, idempotency_key, entity_type, entity_id, op_kind, tier, base_version, hlc_ms, hlc_logical, hlc_node, depends_on_op_id, provisional_code, payload_json, status, created_at)
             VALUES (?1,?2,'invoice',?3,'post','append_only_financial',0,?4,?5,?6,?7,?8,?9,'queued',?10)",
            params![
                op_id.to_string(),
                idem.to_string(),
                doc_id.to_string(),
                i64::try_from(hlc.physical_ms).unwrap_or(0),
                i64::from(hlc.logical),
                i64::from_ne_bytes(hlc.node_id.to_ne_bytes()),
                depends_on.map(|d| d.to_string()),
                prov,
                payload_s,
                now
            ],
        )?;
        tx.commit()?;
        Ok((op_id, prov))
    })
}

/// Loads queued outbox operations in topological/FIFO order.
pub fn list_queued_outbox_ops(
    vault: &LocalVault,
    limit: usize,
) -> Result<Vec<OutboxOpDto>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT op_id, idempotency_key, entity_type, entity_id, op_kind, tier, base_version,
                    hlc_ms, hlc_logical, hlc_node, depends_on_op_id, provisional_code, payload_json
             FROM outbox_ops
             WHERE status = 'queued'
             ORDER BY created_at ASC, rowid ASC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![i64::try_from(limit.min(100)).unwrap_or(100)], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, String>(12)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut ops = Vec::with_capacity(rows.len());
        for (
            op_s,
            idem_s,
            entity_type,
            eid_s,
            kind_s,
            tier_s,
            base_version,
            h_ms,
            h_log,
            h_node,
            dep_s,
            prov,
            payload_s,
        ) in rows
        {
            let op_id = op_s
                .parse::<OpId>()
                .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
            let idempotency_key = idem_s
                .parse::<IdempotencyKey>()
                .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
            let entity_id = eid_s
                .parse::<Uuid>()
                .map_err(|e| LocalDbError::NotFound(e.to_string()))?;
            let op_kind: SyncOpKind = serde_json::from_value(serde_json::Value::String(kind_s))?;
            let tier: SyncTier = serde_json::from_value(serde_json::Value::String(tier_s))?;
            let depends_on_op_id = match dep_s {
                Some(s) => Some(
                    s.parse::<OpId>()
                        .map_err(|e| LocalDbError::NotFound(e.to_string()))?,
                ),
                None => None,
            };
            let payload_json: serde_json::Value = serde_json::from_str(&payload_s)?;
            ops.push(OutboxOpDto {
                op_id,
                idempotency_key,
                entity_type,
                entity_id,
                op_kind,
                tier,
                base_version,
                hlc: Hlc::new(
                    u64::try_from(h_ms.max(0)).unwrap_or(0),
                    u16::try_from(h_log.clamp(0, i64::from(u16::MAX))).unwrap_or(0),
                    u64::from_ne_bytes(h_node.to_ne_bytes()),
                ),
                depends_on_op_id,
                provisional_code: prov,
                payload_json,
            });
        }
        Ok(ops)
    })
}

/// Counts queued unsynced operations (used by Sync Banner & logout warning guard).
pub fn pending_outbox_count(vault: &LocalVault) -> Result<i64, LocalDbError> {
    vault.with_conn(|conn| {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM outbox_ops WHERE status = 'queued'",
            [],
            |r| r.get(0),
        )?;
        Ok(count)
    })
}

/// Marks an outbox op acknowledged and atomically remaps `provisional_code -> canonical_code`
/// while preserving `provisional_code` permanently searchable (`R-17`).
pub fn mark_op_acked(
    vault: &LocalVault,
    op_id: OpId,
    canonical_code: Option<&str>,
    server_version: i64,
) -> Result<(), LocalDbError> {
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let row: Option<(String, String, Option<String>)> = tx
            .query_row(
                "SELECT entity_type, entity_id, provisional_code FROM outbox_ops WHERE op_id = ?1",
                params![op_id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        tx.execute(
            "UPDATE outbox_ops SET status = 'acked' WHERE op_id = ?1",
            params![op_id.to_string()],
        )?;
        if let Some((entity_type, entity_id, prov_opt)) = row {
            match entity_type.as_str() {
                "person" => {
                    tx.execute(
                        "UPDATE persons SET sync_state = 'synced', server_version = ?2 WHERE id = ?1",
                        params![entity_id, server_version],
                    )?;
                }
                "product" => {
                    tx.execute(
                        "UPDATE products SET sync_state = 'synced', server_version = ?2 WHERE id = ?1",
                        params![entity_id, server_version],
                    )?;
                }
                "invoice" | "document" => {
                    if let Some(canon) = canonical_code {
                        tx.execute(
                            "UPDATE documents SET code = ?2, sync_state = 'synced', server_version = ?3, updated_at = ?4 WHERE id = ?1",
                            params![entity_id, canon, server_version, now],
                        )?;
                        if let Some(prov) = prov_opt {
                            tx.execute(
                                "INSERT OR IGNORE INTO document_code_mappings (document_id, provisional_code, canonical_code, mapped_at)
                                 VALUES (?1, ?2, ?3, ?4)",
                                params![entity_id, prov, canon, now],
                            )?;
                        }
                    }
                }
                _ => {}
            }
        }
        tx.commit()?;
        Ok(())
    })
}

/// Records a quarantined conflict locally without ever dropping the original user payload (`R-18`).
pub fn record_local_conflict(
    vault: &LocalVault,
    op: &OutboxOpDto,
    conflict_id: &str,
    reason: ConflictReason,
    message: &str,
    server_snapshot: Option<&serde_json::Value>,
) -> Result<(), LocalDbError> {
    let now = Utc::now().to_rfc3339();
    let reason_s = serde_json::to_value(reason)?
        .as_str()
        .unwrap_or("validation_error")
        .to_owned();
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE outbox_ops SET status = 'conflicted', last_error = ?2 WHERE op_id = ?1",
            params![op.op_id.to_string(), message],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO sync_conflicts (id, op_id, entity_type, entity_id, reason, message, local_payload_json, server_snapshot_json, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                conflict_id,
                op.op_id.to_string(),
                op.entity_type,
                op.entity_id.to_string(),
                reason_s,
                message,
                serde_json::to_string(&op.payload_json)?,
                server_snapshot.map(serde_json::to_string).transpose()?,
                now
            ],
        )?;
        tx.commit()?;
        Ok(())
    })
}

/// Searches local documents by either canonical `code` OR immutable `provisional_code` (`R-17`).
pub fn find_local_document_by_any_code(
    vault: &LocalVault,
    code_query: &str,
) -> Result<Option<LocalDocumentCodeRow>, LocalDbError> {
    vault.with_conn(|conn| {
        conn.query_row(
            "SELECT id, code, provisional_code, sync_state
             FROM documents
             WHERE code = ?1 OR provisional_code = ?1",
            params![code_query.trim()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(LocalDbError::from)
    })
}

/// Lists open local conflicts for the Conflict Review Drawer.
pub fn list_open_local_conflicts(vault: &LocalVault) -> Result<Vec<SyncConflictDto>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, op_id, entity_type, entity_id, reason, message, local_payload_json, server_snapshot_json, created_at
             FROM sync_conflicts WHERE resolved_at IS NULL ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (id_s, op_s, et, eid_s, r_s, msg, loc_s, srv_s, ca_s) in rows {
            out.push(SyncConflictDto {
                id: id_s.parse().map_err(|e: uuid::Error| LocalDbError::NotFound(e.to_string()))?,
                op_id: op_s.parse().map_err(|e: uuid::Error| LocalDbError::NotFound(e.to_string()))?,
                entity_type: et,
                entity_id: eid_s.parse().map_err(|e: uuid::Error| LocalDbError::NotFound(e.to_string()))?,
                reason: serde_json::from_value(serde_json::Value::String(r_s))?,
                message: msg,
                local_payload_json: serde_json::from_str(&loc_s)?,
                server_snapshot_json: srv_s.as_deref().map(serde_json::from_str).transpose()?,
                resolution: None,
                created_at: ca_s.parse().unwrap_or_else(|_| Utc::now()),
            });
        }
        Ok(out)
    })
}

/// Applies pulled server changelog events without overwriting entities that have active local dirty ops.
pub fn apply_pulled_events(
    vault: &LocalVault,
    events: &[SyncEventDto],
    next_seq: i64,
) -> Result<usize, LocalDbError> {
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        let tx = conn.transaction()?;
        let mut applied = 0usize;
        for ev in events {
            let dirty: i64 = tx.query_row(
                "SELECT COUNT(*) FROM outbox_ops WHERE entity_type = ?1 AND entity_id = ?2 AND status = 'queued'",
                params![ev.entity_type, ev.entity_id.to_string()],
                |r| r.get(0),
            )?;
            if dirty > 0 {
                // Keep dirty local overlay projected until pushed or resolved.
                continue;
            }
            if ev.entity_type == "person"
                && let Ok(p) = serde_json::from_value::<PersonDto>(ev.payload_json.clone())
            {
                let fold = search_fold(&p.alias_name);
                tx.execute(
                    "INSERT OR REPLACE INTO persons (id, person_group_id, code, alias_name, search_fold, person_types_json, phone, email, address, national_id, server_version, sync_state, updated_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'synced',?12)",
                    params![
                        p.id.to_string(),
                        p.person_group_id.map(|g| g.to_string()),
                        p.code,
                        p.alias_name,
                        fold,
                        serde_json::to_string(&p.person_types)?,
                        p.phone,
                        p.email,
                        p.address,
                        p.national_id,
                        ev.entity_version,
                        now
                    ],
                )?;
                tx.execute("DELETE FROM fts_persons WHERE person_id = ?1", params![p.id.to_string()])?;
                tx.execute(
                    "INSERT INTO fts_persons (person_id, search_fold, code) VALUES (?1, ?2, ?3)",
                    params![p.id.to_string(), fold, p.code],
                )?;
                applied += 1;
            } else if ev.entity_type == "product"
                && let Ok(prod) = serde_json::from_value::<ProductDto>(ev.payload_json.clone())
            {
                let fold = search_fold(&prod.name);
                let item_type = serde_json::to_value(prod.item_type)?
                    .as_str()
                    .unwrap_or("product")
                    .to_owned();
                tx.execute(
                    "INSERT OR REPLACE INTO products (id, category_id, code, name, search_fold, item_type, sale_price, purchase_price, barcode, unit, server_version, sync_state, updated_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'synced',?12)",
                    params![
                        prod.id.to_string(),
                        prod.category_id.map(|c| c.to_string()),
                        prod.code,
                        prod.name,
                        fold,
                        item_type,
                        prod.sale_price.to_normalized_string(),
                        prod.purchase_price.to_normalized_string(),
                        prod.barcode,
                        prod.unit,
                        ev.entity_version,
                        now
                    ],
                )?;
                tx.execute(
                    "DELETE FROM fts_products WHERE product_id = ?1",
                    params![prod.id.to_string()],
                )?;
                tx.execute(
                    "INSERT INTO fts_products (product_id, search_fold, code, barcode) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        prod.id.to_string(),
                        fold,
                        prod.code,
                        prod.barcode.clone().unwrap_or_default()
                    ],
                )?;
                applied += 1;
            } else if ev.entity_type == "document" || ev.entity_type == "invoice" {
                let doc_id = ev.entity_id.to_string();
                let fy_id = ev
                    .payload_json
                    .get("fiscal_year_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let cur_id = ev
                    .payload_json
                    .get("currency_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let code = ev.payload_json.get("code").and_then(|v| v.as_str());
                let prov = ev
                    .payload_json
                    .get("provisional_code")
                    .and_then(|v| v.as_str());
                let doc_date = ev
                    .payload_json
                    .get("document_date")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let doc_type = ev
                    .payload_json
                    .get("document_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("general");
                let status = ev
                    .payload_json
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("posted");
                let desc = ev.payload_json.get("description").and_then(|v| v.as_str());
                let payload_s = serde_json::to_string(&ev.payload_json)?;
                tx.execute(
                    "INSERT OR REPLACE INTO documents (id, fiscal_year_id, currency_id, code, provisional_code, document_date, document_type, status, description, payload_json, server_version, sync_state, created_at, updated_at)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'synced',?12,?12)",
                    params![
                        doc_id, fy_id, cur_id, code, prov, doc_date, doc_type, status, desc,
                        payload_s, ev.entity_version, now
                    ],
                )?;
                if let (Some(c), Some(p)) = (code, prov) {
                    tx.execute(
                        "INSERT OR IGNORE INTO document_code_mappings (document_id, provisional_code, canonical_code, mapped_at)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![doc_id, p, c, now],
                    )?;
                }
                applied += 1;
            }
        }
        tx.execute(
            "UPDATE sync_meta SET last_server_seq = ?1, last_sync_at = ?2 WHERE id = 1",
            params![next_seq, now],
        )?;
        tx.commit()?;
        Ok(applied)
    })
}

/// Resolves a local conflict record with the user's explicit decision.
pub fn resolve_local_conflict(
    vault: &LocalVault,
    conflict_id: &str,
    resolution: &str,
) -> Result<(), LocalDbError> {
    let now = Utc::now().to_rfc3339();
    vault.with_conn(|conn| {
        conn.execute(
            "UPDATE sync_conflicts SET resolution = ?2, resolved_at = ?3 WHERE id = ?1",
            params![conflict_id, resolution, now],
        )?;
        Ok(())
    })
}

/// Live local vault KPI counts displayed on the offline Dashboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LocalDashboardCounts {
    /// Cached/local person count.
    pub persons: i64,
    /// Cached/local product count.
    pub products: i64,
    /// Cached/local document count.
    pub documents: i64,
    /// Queued unsynced outbox operations.
    pub pending_outbox: i64,
    /// Unresolved local sync conflicts.
    pub open_conflicts: i64,
}

/// Queries live KPI counts inside the encrypted SQLCipher vault.
pub fn local_dashboard_counts(vault: &LocalVault) -> Result<LocalDashboardCounts, LocalDbError> {
    vault.with_conn(|conn| {
        let persons: i64 = conn.query_row("SELECT COUNT(*) FROM persons", [], |r| r.get(0))?;
        let products: i64 = conn.query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))?;
        let documents: i64 = conn.query_row("SELECT COUNT(*) FROM documents", [], |r| r.get(0))?;
        let pending_outbox: i64 = conn.query_row(
            "SELECT COUNT(*) FROM outbox_ops WHERE status = 'queued'",
            [],
            |r| r.get(0),
        )?;
        let open_conflicts: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sync_conflicts WHERE resolved_at IS NULL",
            [],
            |r| r.get(0),
        )?;
        Ok(LocalDashboardCounts {
            persons,
            products,
            documents,
            pending_outbox,
            open_conflicts,
        })
    })
}

/// Lists local persons (`id, code, alias_name, sync_state`).
pub fn list_persons_local(
    vault: &LocalVault,
    limit: i64,
) -> Result<Vec<(String, String, String, String)>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, alias_name, sync_state FROM persons ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 200)], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Fast ZWNJ-folded FTS5 person search (`id, code, alias_name, sync_state`).
pub fn search_persons_fts(
    vault: &LocalVault,
    query: &str,
    limit: i64,
) -> Result<Vec<(String, String, String, String)>, LocalDbError> {
    let folded = search_fold(query);
    if folded.is_empty() {
        return list_persons_local(vault, limit);
    }
    let fts_query = folded
        .split_whitespace()
        .map(|t| format!("\"{}\"*", t.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" AND ");
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT p.id, p.code, p.alias_name, p.sync_state
             FROM fts_persons f
             JOIN persons p ON p.id = f.person_id
             WHERE fts_persons MATCH ?1
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![fts_query, limit.clamp(1, 200)], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Lists local products (`id, code, name, sale_price, sync_state`).
pub type LocalProductRow = (String, String, String, String, String);

/// Lists local products ordered by most recently updated.
pub fn list_products_local(
    vault: &LocalVault,
    limit: i64,
) -> Result<Vec<LocalProductRow>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, name, sale_price, sync_state FROM products ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 200)], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Summary row for local documents displayed in Invoices, Quick Sale POS, and Reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDocumentSummary {
    /// Document UUIDv7 string.
    pub id: String,
    /// Canonical server code if synced.
    pub code: Option<String>,
    /// Immutable offline provisional badge (`OFF-...`).
    pub provisional_code: Option<String>,
    /// Document date string.
    pub document_date: String,
    /// Document type string.
    pub document_type: String,
    /// Optional description.
    pub description: Option<String>,
    /// Sync state (`pending_sync` or `synced`).
    pub sync_state: String,
    /// Display total extracted from payload JSON as decimal text.
    pub total_display: String,
}

/// Lists local documents ordered by most recently created.
pub fn list_documents_local(
    vault: &LocalVault,
    limit: i64,
) -> Result<Vec<LocalDocumentSummary>, LocalDbError> {
    vault.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id, code, provisional_code, document_date, document_type, description, sync_state, payload_json
             FROM documents ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 200)], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, code, provisional_code, document_date, document_type, description, sync_state, payload_s) in rows {
            let total_display = serde_json::from_str::<serde_json::Value>(&payload_s)
                .ok()
                .and_then(|v| v.get("total").and_then(|t| t.as_str()).map(str::to_owned))
                .unwrap_or_else(|| "0".to_owned());
            out.push(LocalDocumentSummary {
                id,
                code,
                provisional_code,
                document_date,
                document_type,
                description,
                sync_state,
                total_display,
            });
        }
        Ok(out)
    })
}
