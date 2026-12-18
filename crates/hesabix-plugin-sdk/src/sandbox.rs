//! Resource-bounded sandbox policy for future HScript WASM execution (`S6 I3`, `ADR-014`).

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Strict execution limits applied to untrusted tenant scripts (zero host FS/network).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxLimits {
    /// Maximum instruction fuel units per invocation.
    pub max_fuel: u64,
    /// Maximum linear memory pages (64 KiB each).
    pub max_memory_pages: u32,
    /// Hard wall-clock timeout in milliseconds.
    pub timeout_ms: u64,
    /// Always `false` for tenant scripts.
    pub allow_filesystem: bool,
    /// Always `false` for tenant scripts.
    pub allow_network: bool,
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self {
            max_fuel: 500_000,
            max_memory_pages: 64, // 4 MiB
            timeout_ms: 250,
            allow_filesystem: false,
            allow_network: false,
        }
    }
}

/// Errors emitted when validating sandbox policies.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SandboxError {
    /// Tenant script attempted to request forbidden host capability.
    #[error("forbidden sandbox capability: {0}")]
    ForbiddenCapability(&'static str),

    /// Requested limits exceed safe ceiling.
    #[error("limit exceeds maximum allowed: {0}")]
    LimitExceeded(&'static str),
}

impl SandboxLimits {
    /// Validates that tenant sandbox configuration grants zero FS/network access and stays bounded.
    pub fn validate(self) -> Result<Self, SandboxError> {
        if self.allow_filesystem {
            return Err(SandboxError::ForbiddenCapability("filesystem"));
        }
        if self.allow_network {
            return Err(SandboxError::ForbiddenCapability("network"));
        }
        if self.max_fuel == 0 || self.max_fuel > 10_000_000 {
            return Err(SandboxError::LimitExceeded("max_fuel"));
        }
        if self.max_memory_pages == 0 || self.max_memory_pages > 256 {
            return Err(SandboxError::LimitExceeded("max_memory_pages"));
        }
        if self.timeout_ms == 0 || self.timeout_ms > 5_000 {
            return Err(SandboxError::LimitExceeded("timeout_ms"));
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_rejects_host_fs_and_network() {
        assert!(SandboxLimits::default().validate().is_ok());
        assert!(matches!(
            SandboxLimits {
                allow_filesystem: true,
                ..Default::default()
            }
            .validate(),
            Err(SandboxError::ForbiddenCapability("filesystem"))
        ));
        assert!(matches!(
            SandboxLimits {
                allow_network: true,
                ..Default::default()
            }
            .validate(),
            Err(SandboxError::ForbiddenCapability("network"))
        ));
    }
}
