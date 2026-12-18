//! Conflict Review Queue helper actions (never silently drop user data, `R-18`).

use crate::error::SyncError;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo;
use hesabix_proto::sync::{ConflictResolution, SyncConflictDto};

/// Exports a conflict record as a self-contained JSON string for accountant/manager review.
pub fn export_conflict_bundle(conflict: &SyncConflictDto) -> Result<String, SyncError> {
    Ok(serde_json::to_string_pretty(conflict)?)
}

/// Applies a user's resolution choice in the local vault.
pub fn resolve_local(
    vault: &LocalVault,
    conflict_id: &str,
    resolution: ConflictResolution,
) -> Result<(), SyncError> {
    let label = match resolution {
        ConflictResolution::AcceptServer => "accept_server",
        ConflictResolution::RebaseAndResubmit => "rebase_and_resubmit",
        ConflictResolution::SaveAsNewDraft => "save_as_new_draft",
        ConflictResolution::ExportPayload => "export_payload",
    };
    repo::resolve_local_conflict(vault, conflict_id, label)?;
    Ok(())
}
