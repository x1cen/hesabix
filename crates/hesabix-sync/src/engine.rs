//! Push-first-then-pull sync cycle engine (`ADR-007`, `R-17`, `R-18`).

use crate::client::SyncTransport;
use crate::error::SyncError;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo;
use hesabix_proto::sync::{OpOutcome, SYNC_PROTOCOL_VERSION, SyncPushRequest};

/// Summary metrics returned by a single sync cycle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncCycleReport {
    /// Number of outbox operations acknowledged or deduplicated.
    pub pushed_ok: usize,
    /// Number of operations quarantined into `sync_conflicts`.
    pub conflicted: usize,
    /// Number of remote changelog events applied locally.
    pub pulled: usize,
    /// Highest server sequence reached.
    pub last_server_seq: i64,
}

/// Runs one push-first-then-pull reconciliation cycle against `transport`.
///
/// Pushing pending outbox ops BEFORE pulling remote deltas prevents dirty local
/// edits from flickering under stale server snapshots.
pub async fn run_sync_cycle(
    vault: &LocalVault,
    transport: &dyn SyncTransport,
) -> Result<SyncCycleReport, SyncError> {
    let meta = repo::get_sync_meta(vault)?;
    let mut report = SyncCycleReport {
        last_server_seq: meta.last_server_seq,
        ..SyncCycleReport::default()
    };

    // 1. Push queued outbox batches.
    loop {
        let batch = repo::list_queued_outbox_ops(vault, 100)?;
        if batch.is_empty() {
            break;
        }
        let req = SyncPushRequest {
            protocol_version: SYNC_PROTOCOL_VERSION,
            device_id: meta.device_id,
            ops: batch.clone(),
        };
        let push_resp = transport.push(meta.business_id, &req).await?;
        for outcome in push_resp.outcomes {
            match outcome {
                OpOutcome::Acked {
                    op_id,
                    server_seq,
                    server_version,
                    canonical_code,
                } => {
                    repo::mark_op_acked(vault, op_id, canonical_code.as_deref(), server_version)?;
                    report.pushed_ok += 1;
                    report.last_server_seq = report.last_server_seq.max(server_seq);
                }
                OpOutcome::Duplicate {
                    op_id,
                    server_seq,
                    canonical_code,
                } => {
                    repo::mark_op_acked(vault, op_id, canonical_code.as_deref(), 1)?;
                    report.pushed_ok += 1;
                    report.last_server_seq = report.last_server_seq.max(server_seq);
                }
                OpOutcome::Conflicted {
                    op_id,
                    conflict_id,
                    reason,
                    message,
                    server_snapshot,
                } => {
                    if let Some(op) = batch.iter().find(|o| o.op_id == op_id) {
                        repo::record_local_conflict(
                            vault,
                            op,
                            &conflict_id.to_string(),
                            reason,
                            &message,
                            server_snapshot.as_ref(),
                        )?;
                    }
                    report.conflicted += 1;
                }
            }
        }
        if batch.len() < 100 {
            break;
        }
    }

    // 2. Pull cursor-paginated remote deltas without overwriting dirty local entities.
    let mut cursor = meta.last_server_seq;
    loop {
        let pull_resp = transport.pull(meta.business_id, cursor, 500).await?;
        let applied = repo::apply_pulled_events(vault, &pull_resp.events, pull_resp.next_seq)?;
        report.pulled += applied;
        cursor = pull_resp.next_seq;
        report.last_server_seq = cursor;
        if !pull_resp.has_more {
            break;
        }
    }

    Ok(report)
}
