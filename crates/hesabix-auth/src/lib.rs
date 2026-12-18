//! Pure Argon2id authentication, Ed25519 JWTs, rotating refresh sessions,
//! tenant-pinned MCP API keys, `TenantContext`, firewall, and DNS-pinning SSRF egress.

#![forbid(unsafe_code)]

pub mod api_key;
pub mod egress;
pub mod error;
pub mod firewall;
pub mod jwt;
pub mod password;
pub mod session;
pub mod tenant;

pub use error::AuthError;
pub use jwt::JwtKeyRing;
pub use tenant::{AuthPrincipal, TenantContext, resolve_tenant_context};
