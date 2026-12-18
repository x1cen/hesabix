//! Stable plugin extension traits implemented by Wave 3–6 crates (`ADR-014`).

use crate::manifest::PluginManifest;
use hesabix_proto::sync::{OpOutcome, OutboxOpDto};
use thiserror::Error;

/// Errors raised by plugin hooks.
#[derive(Debug, Error)]
pub enum PluginError {
    /// Plugin refused an operation due to validation/domain rules.
    #[error("plugin error: {0}")]
    Rejected(String),
}

/// Core trait implemented by every static compiled Hesabix v2 plugin.
pub trait HesabixPlugin: Send + Sync {
    /// Returns the plugin's static manifest.
    fn manifest(&self) -> &PluginManifest;
}

/// Optional offline sync codec hook for plugins owning local SQLCipher tables.
pub trait PluginSyncCodec: Send + Sync {
    /// Entity types handled by this codec (e.g., `["tax_invoice"]`).
    fn entity_types(&self) -> &'static [&'static str];

    /// Validates an incoming offline operation before server commit.
    fn validate_op(&self, op: &OutboxOpDto) -> Result<(), PluginError>;

    /// Converts a validated op result into a sync outcome.
    fn default_outcome(&self, op: &OutboxOpDto, server_seq: i64) -> OpOutcome {
        OpOutcome::Acked {
            op_id: op.op_id,
            server_seq,
            server_version: op.base_version.saturating_add(1),
            canonical_code: None,
        }
    }
}
