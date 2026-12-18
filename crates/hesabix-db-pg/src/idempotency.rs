//! Transactional idempotency deduplication table for `/api/v2/sync/push` (`R-18`).

use crate::error::DbError;
use crate::sqlx;
use crate::sqlx::Row;
use crate::tenant_tx::TenantTx;
use hesabix_core::ids::{IdempotencyKey, OpId};

/// Looks up an already-processed idempotency key inside the current tenant transaction.
pub async fn lookup(
    tx: &mut TenantTx<'_>,
    key: IdempotencyKey,
) -> Result<Option<serde_json::Value>, DbError> {
    let row = sqlx::query(
        "SELECT outcome_json FROM sync_idempotency
         WHERE business_id = $1 AND idempotency_key = $2",
    )
    .bind(tx.business_id().as_uuid())
    .bind(key.as_uuid())
    .fetch_optional(tx.conn())
    .await?;
    match row {
        Some(r) => Ok(Some(r.try_get("outcome_json")?)),
        None => Ok(None),
    }
}

/// Inserts an outcome inside the same transaction as the ledger/entity mutation.
pub async fn store(
    tx: &mut TenantTx<'_>,
    key: IdempotencyKey,
    op_id: OpId,
    outcome_json: &serde_json::Value,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO sync_idempotency (business_id, idempotency_key, op_id, outcome_json)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (business_id, idempotency_key) DO NOTHING",
    )
    .bind(tx.business_id().as_uuid())
    .bind(key.as_uuid())
    .bind(op_id.as_uuid())
    .bind(outcome_json)
    .execute(tx.conn())
    .await?;
    Ok(())
}
