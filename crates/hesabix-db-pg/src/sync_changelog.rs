//! Monotonic per-business `sync_changelog` storage and cursor pulls (`ADR-004`, `ADR-007`).

use crate::error::DbError;
use crate::sqlx;
use crate::sqlx::Row;
use crate::tenant_tx::TenantTx;
use chrono::{DateTime, Utc};
use hesabix_core::hlc::Hlc;
use hesabix_proto::sync::{SyncEventDto, SyncOpKind};
use uuid::Uuid;

/// Parses a stored `op_kind` string into `SyncOpKind`.
fn parse_op_kind(s: &str) -> SyncOpKind {
    match s {
        "create" => SyncOpKind::Create,
        "update_fields" => SyncOpKind::UpdateFields,
        "post" => SyncOpKind::Post,
        "reverse" => SyncOpKind::Reverse,
        "cancel" => SyncOpKind::Cancel,
        "delete_draft" => SyncOpKind::DeleteDraft,
        _ => SyncOpKind::UpdateFields,
    }
}

/// Serializes `SyncOpKind` to its canonical snake_case DB value.
#[must_use]
pub const fn op_kind_str(kind: SyncOpKind) -> &'static str {
    match kind {
        SyncOpKind::Create => "create",
        SyncOpKind::UpdateFields => "update_fields",
        SyncOpKind::Post => "post",
        SyncOpKind::Reverse => "reverse",
        SyncOpKind::Cancel => "cancel",
        SyncOpKind::DeleteDraft => "delete_draft",
    }
}

/// Atomically increments the business sequence and appends a delta event.
pub async fn append_event(
    tx: &mut TenantTx<'_>,
    entity_type: &str,
    entity_id: Uuid,
    op_kind: SyncOpKind,
    entity_version: i64,
    hlc: Hlc,
    payload_json: &serde_json::Value,
) -> Result<i64, DbError> {
    let biz_id = tx.business_id().as_uuid();
    sqlx::query(
        "INSERT INTO business_sync_sequences (business_id, last_seq) VALUES ($1, 0)
         ON CONFLICT (business_id) DO NOTHING",
    )
    .bind(biz_id)
    .execute(tx.conn())
    .await?;

    let seq_row = sqlx::query(
        "UPDATE business_sync_sequences SET last_seq = last_seq + 1
         WHERE business_id = $1
         RETURNING last_seq",
    )
    .bind(biz_id)
    .fetch_one(tx.conn())
    .await?;
    let server_seq: i64 = seq_row.try_get("last_seq")?;

    let hlc_ms = i64::try_from(hlc.physical_ms).unwrap_or(i64::MAX);
    let hlc_logical = i32::from(hlc.logical);
    let hlc_node = i64::from_ne_bytes(hlc.node_id.to_ne_bytes());

    sqlx::query(
        "INSERT INTO sync_changelog (
            business_id, server_seq, entity_type, entity_id, op_kind,
            entity_version, hlc_ms, hlc_logical, hlc_node, payload_json
         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(biz_id)
    .bind(server_seq)
    .bind(entity_type)
    .bind(entity_id)
    .bind(op_kind_str(op_kind))
    .bind(entity_version)
    .bind(hlc_ms)
    .bind(hlc_logical)
    .bind(hlc_node)
    .bind(payload_json)
    .execute(tx.conn())
    .await?;

    Ok(server_seq)
}

/// Returns the current head `server_seq` for the active business (`0` if empty).
pub async fn head_seq(tx: &mut TenantTx<'_>) -> Result<i64, DbError> {
    let row = sqlx::query("SELECT last_seq FROM business_sync_sequences WHERE business_id = $1")
        .bind(tx.business_id().as_uuid())
        .fetch_optional(tx.conn())
        .await?;
    match row {
        Some(r) => Ok(r.try_get("last_seq")?),
        None => Ok(0),
    }
}

/// Pulls ordered changelog events strictly after `after_seq`.
pub async fn pull_events(
    tx: &mut TenantTx<'_>,
    after_seq: i64,
    limit: i64,
) -> Result<(Vec<SyncEventDto>, i64, bool), DbError> {
    let clamped = limit.clamp(1, 500);
    let fetch_limit = clamped.saturating_add(1);
    let rows = sqlx::query(
        "SELECT server_seq, entity_type, entity_id, op_kind, entity_version,
                hlc_ms, hlc_logical, hlc_node, payload_json, committed_at
         FROM sync_changelog
         WHERE business_id = $1 AND server_seq > $2
         ORDER BY server_seq ASC
         LIMIT $3",
    )
    .bind(tx.business_id().as_uuid())
    .bind(after_seq.max(0))
    .bind(fetch_limit)
    .fetch_all(tx.conn())
    .await?;

    let has_more = rows.len() > usize::try_from(clamped).unwrap_or(500);
    let take_n = usize::try_from(clamped).unwrap_or(500);
    let mut events = Vec::with_capacity(rows.len().min(take_n));
    let mut next_seq = after_seq.max(0);

    for r in rows.into_iter().take(take_n) {
        let server_seq: i64 = r.try_get("server_seq")?;
        let op_kind_s: String = r.try_get("op_kind")?;
        let hlc_ms: i64 = r.try_get("hlc_ms")?;
        let hlc_logical: i32 = r.try_get("hlc_logical")?;
        let hlc_node: i64 = r.try_get("hlc_node")?;
        let committed_at: DateTime<Utc> = r.try_get("committed_at")?;
        next_seq = server_seq;
        events.push(SyncEventDto {
            server_seq,
            entity_type: r.try_get("entity_type")?,
            entity_id: r.try_get("entity_id")?,
            op_kind: parse_op_kind(&op_kind_s),
            entity_version: r.try_get("entity_version")?,
            hlc: Hlc::new(
                u64::try_from(hlc_ms.max(0)).unwrap_or(0),
                u16::try_from(hlc_logical.clamp(0, i32::from(u16::MAX))).unwrap_or(0),
                u64::from_ne_bytes(hlc_node.to_ne_bytes()),
            ),
            payload_json: r.try_get("payload_json")?,
            committed_at,
        });
    }

    Ok((events, next_seq, has_more))
}
