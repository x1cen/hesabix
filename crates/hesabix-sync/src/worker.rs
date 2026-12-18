//! Background auto-sync worker watching connectivity, local-write debounce, and manual triggers.

use crate::backoff::compute_backoff;
use crate::client::SyncTransport;
use crate::engine::run_sync_cycle;
use crate::error::SyncError;
use crate::status::SyncStatus;
use chrono::Utc;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};

/// Commands sent by the UI / OS lifecycle hooks into the auto-sync worker.
#[derive(Debug, Clone, Copy)]
pub enum SyncTrigger {
    /// OS connectivity restored.
    Online,
    /// OS connectivity lost.
    Offline,
    /// A local write committed (debounced 2s).
    LocalWrite,
    /// Explicit manual "Sync Now" button press.
    ManualNow,
    /// Graceful shutdown.
    Shutdown,
}

/// Spawns the background auto-sync worker actor and returns `(trigger_tx, status_rx)`.
pub fn spawn_auto_sync_worker(
    vault: LocalVault,
    transport: Arc<dyn SyncTransport>,
) -> (mpsc::Sender<SyncTrigger>, watch::Receiver<SyncStatus>) {
    let (tx, mut rx) = mpsc::channel(32);
    let initial_pending = repo::pending_outbox_count(&vault).unwrap_or(0);
    let (status_tx, status_rx) = watch::channel(SyncStatus::Offline {
        pending_ops: initial_pending,
    });

    tokio::spawn(async move {
        let mut is_online = true;
        let mut attempt = 0u32;
        let mut periodic = tokio::time::interval(Duration::from_secs(60));
        periodic.tick().await;

        loop {
            let should_sync = tokio::select! {
                maybe_cmd = rx.recv() => {
                    match maybe_cmd {
                        Some(SyncTrigger::Shutdown) | None => break,
                        Some(SyncTrigger::Offline) => {
                            is_online = false;
                            let pending = repo::pending_outbox_count(&vault).unwrap_or(0);
                            let _ = status_tx.send(SyncStatus::Offline { pending_ops: pending });
                            false
                        }
                        Some(SyncTrigger::Online) | Some(SyncTrigger::ManualNow) => {
                            is_online = true;
                            true
                        }
                        Some(SyncTrigger::LocalWrite) => {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            is_online
                        }
                    }
                }
                _ = periodic.tick() => is_online,
            };

            if !should_sync {
                continue;
            }
            let _ = status_tx.send(SyncStatus::Syncing {
                pushed: 0,
                pulled: 0,
            });
            match run_sync_cycle(&vault, transport.as_ref()).await {
                Ok(report) => {
                    attempt = 0;
                    if report.conflicted > 0 {
                        let open = repo::list_open_local_conflicts(&vault)
                            .map(|v| v.len())
                            .unwrap_or(report.conflicted);
                        let _ = status_tx.send(SyncStatus::ConflictsPending { count: open });
                    } else {
                        let _ = status_tx.send(SyncStatus::OnlineIdle {
                            last_sync_at: Some(Utc::now()),
                        });
                    }
                }
                Err(SyncError::AuthRequired) => {
                    let _ = status_tx.send(SyncStatus::AuthRequired);
                }
                Err(SyncError::MembershipRevoked) => {
                    let _ = status_tx.send(SyncStatus::MembershipRevoked);
                    break;
                }
                Err(err) => {
                    let delay = compute_backoff(attempt, u64::from(attempt).wrapping_mul(17));
                    attempt = attempt.saturating_add(1);
                    let retry_at = Utc::now()
                        + chrono::Duration::from_std(delay)
                            .unwrap_or_else(|_| chrono::Duration::seconds(30));
                    let _ = status_tx.send(SyncStatus::Backoff {
                        retry_at,
                        last_error: err.to_string(),
                    });
                }
            }
        }
    });

    (tx, status_rx)
}
