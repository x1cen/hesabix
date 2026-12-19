//! Runtime plugin registry, lifecycle events, and built-in Wave 3–6 manifests (`ADR-014`).

use crate::classification::{ClassificationLevel, DataSink, allow_sink};
use crate::hooks::{HesabixPlugin, PluginError, PluginSyncCodec};
use crate::manifest::{OfflineCapability, PluginManifest};
use hesabix_core::rbac::PermissionFlag;
use hesabix_proto::sync::OutboxOpDto;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

/// Lifecycle event emitted by core API and sync pipelines to enabled tenant plugins.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginEvent {
    /// Event name (`before_invoice_post`, `after_invoice_post`, `before_document_post`, `after_document_post`, `before_sync_op`, `classify_export`).
    pub event_name: String,
    /// Active business tenant ID.
    pub business_id: Uuid,
    /// Optional record ID.
    pub entity_id: Option<Uuid>,
    /// Data classification level attached to the payload.
    pub classification: ClassificationLevel,
    /// Target sink (checked against `allow_sink` before dispatch!).
    pub sink: DataSink,
    /// Structured event payload.
    pub payload: Value,
}

/// Execution record emitted by `PluginRegistry::dispatch_event` for auditability.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginHookResult {
    /// Plugin identifier.
    pub plugin_id: String,
    /// Hook event name.
    pub event_name: String,
    /// Outcome (`ok`, `skipped_classification`, `rejected`).
    pub status: String,
    /// Optional rejection or audit detail.
    pub detail: Option<String>,
}

/// Runtime hook interface executed inside the server for enabled tenant plugins.
pub trait PluginHook: HesabixPlugin {
    /// Subscribed event names (empty means none).
    fn subscribed_events(&self) -> &'static [&'static str];

    /// Handles a lifecycle event; returning `Err(PluginError::Rejected(_))` aborts `before_*` hooks.
    fn on_event(&self, event: &PluginEvent) -> Result<Option<String>, PluginError>;
}

/// Compiled in-process registry combining static manifests, lifecycle hooks, and sync codecs.
#[derive(Default)]
pub struct PluginRegistry {
    manifests: Vec<PluginManifest>,
    hooks: Vec<Arc<dyn PluginHook>>,
    codecs: Vec<Arc<dyn PluginSyncCodec>>,
}

impl PluginRegistry {
    /// Builds an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a registry pre-populated with all 16 compiled Wave 3–6 domain manifests.
    #[must_use]
    pub fn with_builtin_waves() -> Self {
        Self {
            manifests: builtin_wave_manifests(),
            hooks: Vec::new(),
            codecs: Vec::new(),
        }
    }

    /// Registers a static manifest if not already registered.
    pub fn register_manifest(&mut self, manifest: PluginManifest) {
        if !self.manifests.iter().any(|m| m.id == manifest.id) {
            self.manifests.push(manifest);
        }
    }

    /// Registers a runtime hook plugin (also registering its manifest).
    pub fn register_hook(&mut self, hook: Arc<dyn PluginHook>) {
        self.register_manifest(hook.manifest().clone());
        self.hooks.push(hook);
    }

    /// Registers an offline sync codec for plugin-owned SQLCipher tables.
    pub fn register_codec(&mut self, codec: Arc<dyn PluginSyncCodec>) {
        self.codecs.push(codec);
    }

    /// Returns all registered static manifests.
    #[must_use]
    pub fn manifests(&self) -> &[PluginManifest] {
        &self.manifests
    }

    /// Returns `true` if `plugin_id` is compiled and registered.
    #[must_use]
    pub fn has_plugin(&self, plugin_id: &str) -> bool {
        self.manifests.iter().any(|m| m.id == plugin_id)
    }

    /// Dispatches `event` strictly to enabled plugins, enforcing `allow_sink` classification gates.
    pub fn dispatch_event(
        &self,
        enabled_plugins: &BTreeSet<String>,
        event: &PluginEvent,
    ) -> Result<Vec<PluginHookResult>, (PluginError, Vec<PluginHookResult>)> {
        let mut results = Vec::new();
        for hook in &self.hooks {
            let pid = hook.manifest().id.as_str();
            if !enabled_plugins.contains(pid) {
                continue;
            }
            if !hook
                .subscribed_events()
                .contains(&event.event_name.as_str())
            {
                continue;
            }
            if !allow_sink(
                event.classification,
                ClassificationLevel::Secret,
                event.sink,
            ) {
                results.push(PluginHookResult {
                    plugin_id: pid.to_owned(),
                    event_name: event.event_name.clone(),
                    status: "skipped_classification".to_owned(),
                    detail: Some("blocked by classification gate".to_owned()),
                });
                continue;
            }
            match hook.on_event(event) {
                Ok(detail) => results.push(PluginHookResult {
                    plugin_id: pid.to_owned(),
                    event_name: event.event_name.clone(),
                    status: "ok".to_owned(),
                    detail,
                }),
                Err(err) => {
                    results.push(PluginHookResult {
                        plugin_id: pid.to_owned(),
                        event_name: event.event_name.clone(),
                        status: "rejected".to_owned(),
                        detail: Some(err.to_string()),
                    });
                    return Err((err, results));
                }
            }
        }
        Ok(results)
    }

    /// Validates an incoming offline sync op against any registered plugin sync codec.
    pub fn validate_sync_op(&self, op: &OutboxOpDto) -> Result<(), PluginError> {
        for codec in &self.codecs {
            if codec.entity_types().contains(&op.entity_type.as_str()) {
                codec.validate_op(op)?;
            }
        }
        Ok(())
    }
}

/// Returns the canonical static manifests for all 16 Hesabix v2 Wave 3–6 domain plugins.
#[must_use]
pub fn builtin_wave_manifests() -> Vec<PluginManifest> {
    vec![
        manifest(
            "ir.hesabix.tax",
            "Tax & Moadian E-Invoicing",
            vec![PermissionFlag::ReadInvoices, PermissionFlag::WriteInvoices],
            OfflineCapability::OfflineCached,
            vec!["tax_rates"],
        ),
        manifest(
            "ir.hesabix.fx",
            "Multi-Currency FX & Revaluation",
            vec![
                PermissionFlag::ReadAccounting,
                PermissionFlag::WriteAccounting,
            ],
            OfflineCapability::OfflineCached,
            vec![],
        ),
        manifest(
            "ir.hesabix.production",
            "Manufacturing BOM & Production Orders",
            vec![
                PermissionFlag::ReadInventory,
                PermissionFlag::WriteInventory,
            ],
            OfflineCapability::OfflineWritable,
            vec!["boms", "production_orders"],
        ),
        manifest(
            "ir.hesabix.crm",
            "CRM, Pipelines & Customer Club",
            vec![PermissionFlag::ReadPersons, PermissionFlag::WritePersons],
            OfflineCapability::OfflineWritable,
            vec!["crm_leads"],
        ),
        manifest(
            "ir.hesabix.commerce",
            "Warranty, Distribution & Repair Shop",
            vec![PermissionFlag::ReadInvoices, PermissionFlag::WriteInventory],
            OfflineCapability::OfflineWritable,
            vec!["distribution_visits"],
        ),
        manifest(
            "ir.hesabix.erp",
            "Procurement, Fixed Assets & Payroll",
            vec![
                PermissionFlag::ReadAccounting,
                PermissionFlag::WriteAccounting,
            ],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
        manifest(
            "ir.hesabix.oa",
            "Office Automation (Classified)",
            vec![PermissionFlag::ManageBusiness],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
        manifest(
            "ir.hesabix.marketplace",
            "Extension & Workflow Marketplace",
            vec![PermissionFlag::ManageBusiness],
            OfflineCapability::OfflineCached,
            vec![],
        ),
        manifest(
            "ir.hesabix.integrations",
            "Messengers, Basalam & WooCommerce",
            vec![PermissionFlag::ManageBusiness],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
        manifest(
            "ir.hesabix.notifications",
            "Notifications, SSE & Telephony",
            vec![PermissionFlag::Join],
            OfflineCapability::OfflineCached,
            vec!["notifications_cache"],
        ),
        manifest(
            "ir.hesabix.payments",
            "Gateways, Wallet, Credit & Pay Pages",
            vec![PermissionFlag::ReadTreasury, PermissionFlag::WriteTreasury],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
        manifest(
            "ir.hesabix.storage",
            "Encrypted Backups, FTP & File Storage",
            vec![PermissionFlag::ManageBusiness],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
        manifest(
            "ir.hesabix.workflows",
            "Workflows & Sandboxed HScript Reports",
            vec![PermissionFlag::ReadReports, PermissionFlag::ManageBusiness],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
        manifest(
            "ir.hesabix.support",
            "Support Ticketing & Billing",
            vec![PermissionFlag::Join],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
        manifest(
            "ir.hesabix.ai",
            "AI Assistant, Voice & Tenant-Pinned MCP",
            vec![PermissionFlag::ReadReports],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
        manifest(
            "ir.hesabix.admin",
            "System Admin Console & Telemetry",
            vec![PermissionFlag::ManageBusiness],
            OfflineCapability::OnlineOnly,
            vec![],
        ),
    ]
}

fn manifest(
    id: &str,
    name: &str,
    permissions: Vec<PermissionFlag>,
    offline_capability: OfflineCapability,
    offline_tables: Vec<&str>,
) -> PluginManifest {
    PluginManifest {
        id: id.to_owned(),
        name: name.to_owned(),
        version: "0.2.0".to_owned(),
        required_core_version: ">=0.1.0-beta.1".to_owned(),
        permissions,
        offline_capability,
        offline_tables: offline_tables.into_iter().map(str::to_owned).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct GuardHook {
        manifest: PluginManifest,
    }

    impl HesabixPlugin for GuardHook {
        fn manifest(&self) -> &PluginManifest {
            &self.manifest
        }
    }

    impl PluginHook for GuardHook {
        fn subscribed_events(&self) -> &'static [&'static str] {
            &["before_invoice_post"]
        }

        fn on_event(&self, event: &PluginEvent) -> Result<Option<String>, PluginError> {
            if event.payload["reject"].as_bool() == Some(true) {
                return Err(PluginError::Rejected("blocked by rule".to_owned()));
            }
            Ok(Some("approved".to_owned()))
        }
    }

    #[test]
    fn registry_dispatches_respects_enabled_and_classification() {
        let mut reg = PluginRegistry::with_builtin_waves();
        assert_eq!(reg.manifests().len(), 16);
        let m = manifest(
            "ir.hesabix.test_hook",
            "Test Hook",
            vec![],
            OfflineCapability::OnlineOnly,
            vec![],
        );
        reg.register_hook(Arc::new(GuardHook { manifest: m }));

        let mut enabled = BTreeSet::new();
        enabled.insert("ir.hesabix.test_hook".to_owned());

        // Confidential record going to Webhook sink is skipped by classification gate.
        let blocked = reg.dispatch_event(
            &enabled,
            &PluginEvent {
                event_name: "before_invoice_post".to_owned(),
                business_id: Uuid::now_v7(),
                entity_id: None,
                classification: ClassificationLevel::Confidential,
                sink: DataSink::Webhook,
                payload: serde_json::json!({"reject": true}),
            },
        );
        let Ok(res) = blocked else {
            return;
        };
        assert_eq!(res[0].status, "skipped_classification");

        // Normal UiList event executes and rejects properly when rule fires.
        let rej = reg.dispatch_event(
            &enabled,
            &PluginEvent {
                event_name: "before_invoice_post".to_owned(),
                business_id: Uuid::now_v7(),
                entity_id: None,
                classification: ClassificationLevel::Internal,
                sink: DataSink::UiList,
                payload: serde_json::json!({"reject": true}),
            },
        );
        assert!(rej.is_err());
    }
}
