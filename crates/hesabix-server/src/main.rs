//! Binary entrypoint for `hesabix-server`.

use hesabix_auth::JwtKeyRing;
use hesabix_auth::firewall::FirewallState;
use hesabix_db_pg::pool::{create_pg_pool, run_migrations};
use hesabix_db_pg::repos::seed_default_currencies;
use hesabix_server::config::ServerConfig;
use hesabix_server::{ApiDoc, AppState, build_router};
use std::sync::Arc;
use tokio::net::TcpListener;
use utoipa::OpenApi;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--dump-openapi") {
        let json = ApiDoc::openapi().to_pretty_json()?;
        println!("{json}");
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .json()
        .init();

    let cfg = ServerConfig::from_env()?;
    let pool = create_pg_pool(&cfg.database_url, cfg.max_db_connections).await?;
    if args.iter().any(|a| a == "--migrate-only") {
        run_migrations(&pool).await?;
        seed_default_currencies(&pool).await?;
        tracing::info!("hesabix migrations and seed completed");
        return Ok(());
    }
    if std::env::var("RUN_MIGRATIONS_ON_START").as_deref() == Ok("true") {
        run_migrations(&pool).await?;
        seed_default_currencies(&pool).await?;
    }

    let jwt = match &cfg.ed25519_private_key_pem {
        Some(pem) => Arc::new(JwtKeyRing::from_pem(&cfg.ed25519_kid, pem, &[])?),
        None => {
            tracing::warn!("ED25519_PRIVATE_KEY_PEM not set; generating ephemeral key ring");
            Arc::new(JwtKeyRing::generate_ephemeral(&cfg.ed25519_kid)?)
        }
    };
    let firewall = Arc::new(FirewallState::new(cfg.trusted_proxy_cidrs, Vec::new()));
    let state = AppState::new(pool, jwt, firewall).with_default_branding(
        hesabix_server::state::DefaultBranding {
            brand_name: cfg.brand_name,
            logo_mime: cfg.brand_logo_mime,
            logo_bytes: cfg.brand_logo_bytes,
        },
    );
    let app = build_router(state, cfg.max_body_bytes);

    let listener = TcpListener::bind(cfg.bind_addr).await?;
    tracing::info!(addr = %cfg.bind_addr, "hesabix-server listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutdown signal received");
}
