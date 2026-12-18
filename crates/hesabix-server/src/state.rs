//! Shared Axum application state.

use hesabix_auth::JwtKeyRing;
use hesabix_auth::firewall::FirewallState;
use hesabix_db_pg::sqlx::PgPool;
use hesabix_plugin_sdk::PluginManifest;
use hesabix_proto::sync::SyncWakeHint;
use std::sync::Arc;
use tokio::sync::broadcast;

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
}

impl AppState {
    /// Builds a new shared state instance.
    #[must_use]
    pub fn new(db: PgPool, jwt: Arc<JwtKeyRing>, firewall: Arc<FirewallState>) -> Self {
        let (wake_tx, _rx) = broadcast::channel(256);
        Self {
            db,
            jwt,
            firewall,
            wake_tx,
            plugins: Arc::new(Vec::new()),
        }
    }

    /// Broadcasts a lightweight wake hint without blocking if no SSE listeners exist.
    pub fn notify_sync_available(&self, hint: SyncWakeHint) {
        let _ = self.wake_tx.send(hint);
    }
}
