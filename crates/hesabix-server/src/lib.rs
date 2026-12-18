//! Axum 0.8 Core Accounting API v2 and authoritative offline sync server.

#![forbid(unsafe_code)]

pub mod config;
pub mod error;
pub mod extractors;
pub mod middleware;
pub mod routes;
pub mod state;
pub mod sync_apply;

pub use routes::{ApiDoc, build_router};
pub use state::AppState;
