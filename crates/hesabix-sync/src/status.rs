//! Observable sync engine status broadcasted to the UI banner.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Live synchronization state consumed by `sync_banner` in `hesabix-app`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SyncStatus {
    /// Disconnected; local mutations remain safely queued in SQLCipher.
    Offline {
        /// Pending queued operations count.
        pending_ops: i64,
    },
    /// Online and caught up.
    OnlineIdle {
        /// Last successful sync UTC timestamp.
        last_sync_at: Option<DateTime<Utc>>,
    },
    /// Actively pushing/pulling deltas.
    Syncing {
        /// Ops pushed so far in this cycle.
        pushed: usize,
        /// Events pulled so far in this cycle.
        pulled: usize,
    },
    /// Waiting after transient error with exponential backoff.
    Backoff {
        /// Retry timestamp (UTC).
        retry_at: DateTime<Utc>,
        /// Last safe error message.
        last_error: String,
    },
    /// Quarantined conflicts awaiting user review.
    ConflictsPending {
        /// Number of open conflicts.
        count: usize,
    },
    /// Access/refresh token expired; user must re-authenticate.
    AuthRequired,
    /// Server revoked business membership; vault locked (`R-19`).
    MembershipRevoked,
}
