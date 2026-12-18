//! Plugin manifest and static registration metadata (`ADR-014`).

use hesabix_core::rbac::PermissionFlag;
use serde::{Deserialize, Serialize};

/// Offline capability tier declared by a plugin module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfflineCapability {
    /// Requires live server connectivity (e.g., Moadian tax submission, AI chat).
    OnlineOnly,
    /// Read-only cached mirror available offline.
    OfflineCached,
    /// Full offline writes with queued outbox sync.
    OfflineWritable,
}

/// Static manifest describing a compiled Hesabix v2 plugin crate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Unique reverse-DNS style identifier (e.g., `ir.hesabix.tax`).
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Semantic version string.
    pub version: String,
    /// Required core version range.
    pub required_core_version: String,
    /// Permissions introduced/required by this plugin.
    pub permissions: Vec<PermissionFlag>,
    /// Offline support tier.
    pub offline_capability: OfflineCapability,
    /// Optional local SQLite table names owned by this plugin.
    pub offline_tables: Vec<String>,
}
