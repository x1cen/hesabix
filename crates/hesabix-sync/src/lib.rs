//! Accounting-safe two-tier hybrid offline sync engine for Hesabix v2 clients.

#![forbid(unsafe_code)]

pub mod backoff;
pub mod client;
pub mod conflicts;
pub mod engine;
pub mod error;
pub mod status;
pub mod worker;

pub use client::{HttpSyncClient, SyncTransport};
pub use engine::{SyncCycleReport, run_sync_cycle};
pub use error::SyncError;
pub use status::SyncStatus;
pub use worker::{SyncTrigger, spawn_auto_sync_worker};
