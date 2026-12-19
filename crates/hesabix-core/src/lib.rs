//! Pure, zero-I/O domain core for Hesabix v2.
//!
//! Shared identically across `hesabix-server`, `hesabix-local-db`, `hesabix-sync`,
//! and `hesabix-app` so offline and online validation never diverge (`G1`, `G4`).

#![forbid(unsafe_code)]

pub mod barcode;
pub mod bom;
pub mod calendar;
pub mod depreciation;
pub mod entities;
pub mod error;
pub mod fx;
pub mod hlc;
pub mod ids;
pub mod inventory;
pub mod invoice;
pub mod ledger;
pub mod moadian;
pub mod money;
pub mod numbering;
pub mod payroll;
pub mod rbac;
pub mod tax;
pub mod text;

/// Returns the crate version.
#[must_use]
pub fn workspace_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
