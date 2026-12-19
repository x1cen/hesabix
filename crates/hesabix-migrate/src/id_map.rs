//! Deterministic time-ordered UUIDv7 generator and `legacy_id_map` helper.

use chrono::{DateTime, NaiveDateTime, Utc};
use hesabix_db_pg::sqlx::{self, PgConnection};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// Interprets a legacy naive UTC timestamp explicitly as UTC (`Plan 009`).
#[must_use]
pub fn naive_to_utc(naive: NaiveDateTime) -> DateTime<Utc> {
    naive.and_utc()
}

/// Computes a deterministic RFC 9562 UUIDv7-layout identifier from `(table, legacy_id, created_at)`
/// so re-runs and mid-batch resumes always converge on the exact same `v2_uuid`.
#[must_use]
pub fn deterministic_uuid_v7(
    created_at: Option<DateTime<Utc>>,
    entity_table: &str,
    legacy_id: i64,
) -> Uuid {
    let ts_ms = created_at
        .and_then(|dt| u64::try_from(dt.timestamp_millis().max(0)).ok())
        .unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(entity_table.as_bytes());
    hasher.update(b":");
    hasher.update(legacy_id.to_be_bytes());
    let digest = hasher.finalize();

    let mut bytes = [0u8; 16];
    bytes[0..6].copy_from_slice(&ts_ms.to_be_bytes()[2..8]);
    bytes[6..16].copy_from_slice(&digest[0..10]);
    // Set version 7 (`0111`) in high nibble of byte 6.
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    // Set RFC 4122 variant (`10`) in top 2 bits of byte 8.
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

/// Looks up an existing mapping in `legacy_id_map`, or inserts a deterministic UUIDv7 idempotently.
pub async fn get_or_allocate_id(
    conn: &mut PgConnection,
    entity_table: &str,
    legacy_id: i64,
    created_at: Option<DateTime<Utc>>,
) -> Result<Uuid, sqlx::Error> {
    if let Some(existing) = sqlx::query_scalar::<_, Uuid>(
        "SELECT v2_uuid FROM legacy_id_map WHERE entity_table = $1 AND legacy_id = $2",
    )
    .bind(entity_table)
    .bind(legacy_id)
    .fetch_optional(&mut *conn)
    .await?
    {
        return Ok(existing);
    }
    let candidate = deterministic_uuid_v7(created_at, entity_table, legacy_id);
    let inserted = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO legacy_id_map (entity_table, legacy_id, v2_uuid)
         VALUES ($1, $2, $3)
         ON CONFLICT (entity_table, legacy_id) DO UPDATE SET legacy_id = EXCLUDED.legacy_id
         RETURNING v2_uuid",
    )
    .bind(entity_table)
    .bind(legacy_id)
    .bind(candidate)
    .fetch_one(conn)
    .await?;
    Ok(inserted)
}
