//! Two-tier hybrid offline sync protocol DTOs (`/api/v2/sync/*`).

use chrono::{DateTime, Utc};
use hesabix_core::hlc::Hlc;
use hesabix_core::ids::{BusinessId, ConflictId, DeviceId, IdempotencyKey, OpId, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// Sync wire protocol version.
pub const SYNC_PROTOCOL_VERSION: u32 = 1;

/// Consistency tier governing conflict handling (`ADR-007`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncTier {
    /// Tier 1: Master data supporting field-level HLC merge (unique-code collisions quarantined).
    MasterMerge,
    /// Tier 2: Financial & inventory documents — append-only, never LWW overwritten.
    AppendOnlyFinancial,
}

/// Kind of mutation queued in the client outbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncOpKind {
    /// Create a new entity with client-generated UUIDv7.
    Create,
    /// Update fields on a Tier 1 master entity.
    UpdateFields,
    /// Post a Tier 2 financial or warehouse document.
    Post,
    /// Reverse a posted Tier 2 document.
    Reverse,
    /// Cancel a draft/voucher.
    Cancel,
    /// Delete a draft record.
    DeleteDraft,
}

/// Structured reason an operation was quarantined in the Conflict Review Queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConflictReason {
    /// Two devices assigned the same unique `code`, `check_number`, or `sayad_code`.
    UniqueKeyCollision,
    /// Document date falls into a closed fiscal year.
    FiscalYearClosed,
    /// Outbound stock violates the business negative-inventory policy.
    InsufficientStock,
    /// Posted document failed double-entry balance validation.
    UnbalancedDocument,
    /// Editing a draft/entity against a stale server version.
    StaleVersion,
    /// Attempted LWW overwrite on an immutable posted Tier 2 document.
    ImmutableDocument,
    /// User's permission or membership was revoked before push reached server.
    PermissionDenied,
    /// Upstream dependency operation failed or was quarantined.
    DependencyFailed,
    /// Schema or validation error in payload.
    ValidationError,
}

/// Resolution action chosen by a user/accountant for a quarantined conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolution {
    /// Keep the authoritative server state and discard local mutation.
    AcceptServer,
    /// Modify the local payload (e.g., assign free code) and re-enqueue as a new op.
    RebaseAndResubmit,
    /// Demote rejected posted document to an editable draft so no data is lost.
    SaveAsNewDraft,
    /// Export full JSON payload for manager/accountant review.
    ExportPayload,
}

/// Single mutation inside a `/api/v2/sync/push` batch.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OutboxOpDto {
    /// Client-assigned monotonic op UUIDv7.
    pub op_id: OpId,
    /// Immutable idempotency key deduplicated server-side in PostgreSQL.
    pub idempotency_key: IdempotencyKey,
    /// Entity table/kind (e.g., `person`, `product`, `invoice`, `document`).
    pub entity_type: String,
    /// Target entity UUIDv7.
    pub entity_id: Uuid,
    /// Mutation kind.
    pub op_kind: SyncOpKind,
    /// Consistency tier.
    pub tier: SyncTier,
    /// Server entity version observed prior to local edit (`0` for creates).
    pub base_version: i64,
    /// Client HLC timestamp (clamped server-side to `now + 5m`).
    pub hlc: Hlc,
    /// Optional causal parent operation ID that must commit first.
    pub depends_on_op_id: Option<OpId>,
    /// Optional immutable offline provisional code (`OFF-...`).
    pub provisional_code: Option<String>,
    /// Canonical JSON mutation payload (with string decimals).
    pub payload_json: serde_json::Value,
}

/// Batched push request sent by offline-first clients.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncPushRequest {
    /// Protocol version (`SYNC_PROTOCOL_VERSION`).
    pub protocol_version: u32,
    /// Originating device identifier.
    pub device_id: DeviceId,
    /// Up to 100 ordered operations.
    pub ops: Vec<OutboxOpDto>,
}

/// Per-operation authoritative outcome returned by the server.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum OpOutcome {
    /// Operation committed cleanly.
    Acked {
        /// Operation ID.
        op_id: OpId,
        /// Server changelog sequence number assigned to this mutation.
        server_seq: i64,
        /// New authoritative entity version.
        server_version: i64,
        /// Canonical sequential document code assigned for Tier 2 creates.
        canonical_code: Option<String>,
    },
    /// Operation already processed earlier (retry deduplicated via `idempotency_key`).
    Duplicate {
        /// Operation ID.
        op_id: OpId,
        /// Prior server sequence number.
        server_seq: i64,
        /// Prior canonical code if any.
        canonical_code: Option<String>,
    },
    /// Operation quarantined into the Conflict Review Queue (never silently dropped).
    Conflicted {
        /// Operation ID.
        op_id: OpId,
        /// Server conflict record UUIDv7.
        conflict_id: ConflictId,
        /// Structured reason.
        reason: ConflictReason,
        /// Safe localized explanation.
        message: String,
        /// Current authoritative server snapshot if available.
        server_snapshot: Option<serde_json::Value>,
    },
}

/// Response payload from `POST /api/v2/sync/push`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncPushResponse {
    /// Per-op outcomes matching the pushed batch.
    pub outcomes: Vec<OpOutcome>,
    /// Authoritative server UTC timestamp.
    pub server_time: DateTime<Utc>,
    /// Current highest `server_seq` for the business.
    pub head_seq: i64,
    /// Server-recorded `last_sync_at` timestamp for this client device.
    #[serde(default)]
    pub last_sync_at: Option<DateTime<Utc>>,
}

/// Single event in the server `sync_changelog`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncEventDto {
    /// Strictly monotonic per-business cursor sequence.
    pub server_seq: i64,
    /// Entity kind.
    pub entity_type: String,
    /// Entity UUIDv7.
    pub entity_id: Uuid,
    /// Mutation kind.
    pub op_kind: SyncOpKind,
    /// Entity version after this change.
    pub entity_version: i64,
    /// Clamped HLC timestamp.
    pub hlc: Hlc,
    /// Authoritative state snapshot JSON.
    pub payload_json: serde_json::Value,
    /// Server commit timestamp (UTC).
    pub committed_at: DateTime<Utc>,
}

/// Cursor-paginated response from `GET /api/v2/sync/pull`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncPullResponse {
    /// Ordered changelog events with `server_seq > after_seq`.
    pub events: Vec<SyncEventDto>,
    /// Cursor to pass on the next pull.
    pub next_seq: i64,
    /// Whether additional events remain.
    pub has_more: bool,
    /// Authoritative server UTC time.
    pub server_time: DateTime<Utc>,
    /// Server-recorded `last_sync_at` timestamp for this client device.
    #[serde(default)]
    pub last_sync_at: Option<DateTime<Utc>>,
}

/// Authoritative server-side sync status for a connected client device.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncClientStatusDto {
    /// Client device UUIDv7.
    pub device_id: DeviceId,
    /// Last authenticated user ID that synced from this device.
    pub user_id: Option<UserId>,
    /// Optional human-readable client name (e.g., device short code or label).
    pub client_name: Option<String>,
    /// Optional client platform (`android`, `linux`, `windows`, `macos`, `web`).
    pub platform: Option<String>,
    /// Authoritative server UTC timestamp of the client's most recent push/pull/bootstrap.
    pub last_sync_at: DateTime<Utc>,
    /// Most recent push timestamp (UTC).
    pub last_push_at: Option<DateTime<Utc>>,
    /// Most recent pull or bootstrap timestamp (UTC).
    pub last_pull_at: Option<DateTime<Utc>>,
    /// Highest changelog sequence synced by this device.
    pub last_server_seq: i64,
    /// Current business changelog head sequence on server.
    pub head_seq: i64,
    /// Number of changelog events this device is behind (`head_seq - last_server_seq`).
    pub lag_events: i64,
}

/// Initial consistent snapshot response for a fresh device.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncBootstrapResponse {
    /// Business ID.
    pub business_id: BusinessId,
    /// Watermark `server_seq` represented by this snapshot.
    pub snapshot_seq: i64,
    /// Snapshot entity collections keyed by entity type.
    pub collections: serde_json::Value,
    /// Server UTC timestamp.
    pub server_time: DateTime<Utc>,
}

/// Quarantined sync conflict DTO.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncConflictDto {
    /// Conflict UUIDv7.
    pub id: ConflictId,
    /// Original outbox op UUIDv7.
    pub op_id: OpId,
    /// Entity type.
    pub entity_type: String,
    /// Entity ID.
    pub entity_id: Uuid,
    /// Reason.
    pub reason: ConflictReason,
    /// Safe message.
    pub message: String,
    /// Original local payload preserved verbatim.
    pub local_payload_json: serde_json::Value,
    /// Server snapshot at conflict time.
    pub server_snapshot_json: Option<serde_json::Value>,
    /// Resolution if resolved.
    pub resolution: Option<ConflictResolution>,
    /// Created UTC timestamp.
    pub created_at: DateTime<Utc>,
}

/// Request to mark a conflict resolved on server.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ResolveConflictRequest {
    /// Chosen resolution action.
    pub resolution: ConflictResolution,
    /// Optional note from accountant/user.
    pub note: Option<String>,
}

/// Lightweight SSE wake hint (contains zero entity data or PII!).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SyncWakeHint {
    /// Business ID that changed.
    pub business_id: BusinessId,
    /// Latest monotonic sequence.
    pub server_seq: i64,
}
