//! Shared Axum application state.

use hesabix_auth::JwtKeyRing;
use hesabix_auth::firewall::FirewallState;
use hesabix_db_pg::sqlx::PgPool;
use hesabix_plugin_sdk::{PluginManifest, PluginRegistry, builtin_wave_manifests};
use hesabix_proto::branding::DEFAULT_BRAND_NAME;
use hesabix_proto::sync::SyncWakeHint;
use std::sync::Arc;
use tokio::sync::broadcast;

/// Environment-supplied fallback white-label branding used when DB tables have no custom row.
#[derive(Debug, Clone)]
pub struct DefaultBranding {
    /// Default brand display name.
    pub brand_name: String,
    /// Optional validated raster logo MIME type (`image/png`, `image/jpeg`, `image/webp`).
    pub logo_mime: Option<String>,
    /// Optional validated raster logo bytes.
    pub logo_bytes: Option<Vec<u8>>,
}

impl Default for DefaultBranding {
    fn default() -> Self {
        Self {
            brand_name: DEFAULT_BRAND_NAME.to_owned(),
            logo_mime: None,
            logo_bytes: None,
        }
    }
}

/// Thread-safe shared state passed to every route handler.
#[derive(Clone)]
pub struct AppState {
    /// PostgreSQL connection pool (runtime `NOBYPASSRLS` role).
    pub db: PgPool,
    /// Ed25519 JWT signing & verification key ring.
    pub jwt: Arc<JwtKeyRing>,
    /// Native firewall and token-bucket rate limiter.
    pub firewall: Arc<FirewallState>,
    /// Broadcast channel emitting lightweight `{ business_id, server_seq }` SSE wake hints.
    pub wake_tx: broadcast::Sender<SyncWakeHint>,
    /// Compiled plugin manifests registered in this server binary.
    pub plugins: Arc<Vec<PluginManifest>>,
    /// Runtime ADR-014 plugin hook & sync-codec registry.
    pub plugin_registry: Arc<PluginRegistry>,
    /// Fallback instance branding sourced from environment variables.
    pub default_branding: Arc<DefaultBranding>,
}

impl AppState {
    /// Builds a new shared state instance.
    #[must_use]
    pub fn new(db: PgPool, jwt: Arc<JwtKeyRing>, firewall: Arc<FirewallState>) -> Self {
        let (wake_tx, _rx) = broadcast::channel(256);
        let manifests = builtin_wave_manifests();
        Self {
            db,
            jwt,
            firewall,
            wake_tx,
            plugins: Arc::new(manifests),
            plugin_registry: Arc::new(PluginRegistry::with_builtin_waves()),
            default_branding: Arc::new(DefaultBranding::default()),
        }
    }

    /// Configures environment-supplied fallback white-label branding.
    #[must_use]
    pub fn with_default_branding(mut self, branding: DefaultBranding) -> Self {
        self.default_branding = Arc::new(branding);
        self
    }

    /// Broadcasts a lightweight wake hint without blocking if no SSE listeners exist.
    pub fn notify_sync_available(&self, hint: SyncWakeHint) {
        let _ = self.wake_tx.send(hint);
    }
}
