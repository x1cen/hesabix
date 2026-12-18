//! Hybrid Logical Clock (HLC) for deterministic causal ordering and Tier 1 merges.

use crate::error::DomainError;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Default maximum client wall-clock skew permitted ahead of server UTC (5 minutes).
pub const DEFAULT_MAX_SKEW_MS: u64 = 300_000;

/// Compact Hybrid Logical Clock ordered by `(physical_ms, logical, node_id)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Hlc {
    /// Physical UTC timestamp in milliseconds since Unix epoch.
    pub physical_ms: u64,
    /// Monotonic logical counter for events within the same millisecond.
    pub logical: u16,
    /// Node tie-breaker derived from the client device or server ID.
    pub node_id: u64,
}

impl Hlc {
    /// Creates a new HLC value.
    #[must_use]
    pub const fn new(physical_ms: u64, logical: u16, node_id: u64) -> Self {
        Self {
            physical_ms,
            logical,
            node_id,
        }
    }

    /// Generates an initial zero HLC for a given node.
    #[must_use]
    pub const fn zero(node_id: u64) -> Self {
        Self {
            physical_ms: 0,
            logical: 0,
            node_id,
        }
    }

    /// Advances the clock for a local event given the current wall-clock milliseconds.
    #[must_use]
    pub fn tick(self, now_ms: u64) -> Self {
        if now_ms > self.physical_ms {
            Self {
                physical_ms: now_ms,
                logical: 0,
                node_id: self.node_id,
            }
        } else {
            Self {
                physical_ms: self.physical_ms,
                logical: self.logical.saturating_add(1),
                node_id: self.node_id,
            }
        }
    }

    /// Merges a remote clock into the local clock on message receipt.
    #[must_use]
    pub fn receive(self, remote: Self, now_ms: u64) -> Self {
        let max_phys = self.physical_ms.max(remote.physical_ms).max(now_ms);
        let logical = if max_phys == self.physical_ms && max_phys == remote.physical_ms {
            self.logical.max(remote.logical).saturating_add(1)
        } else if max_phys == self.physical_ms {
            self.logical.saturating_add(1)
        } else if max_phys == remote.physical_ms {
            remote.logical.saturating_add(1)
        } else {
            0
        };
        Self {
            physical_ms: max_phys,
            logical,
            node_id: self.node_id,
        }
    }

    /// Clamps a client-supplied HLC so its physical component cannot exceed `server_ms + max_skew_ms`.
    #[must_use]
    pub fn clamp_to_max_skew(self, server_ms: u64, max_skew_ms: u64) -> Self {
        let ceiling = server_ms.saturating_add(max_skew_ms);
        if self.physical_ms > ceiling {
            Self {
                physical_ms: ceiling,
                logical: self.logical,
                node_id: self.node_id,
            }
        } else {
            self
        }
    }

    /// Encodes the HLC into a fixed-width, lexicographically sortable string.
    #[must_use]
    pub fn to_canonical_string(self) -> String {
        format!(
            "{:013}-{:05}-{:016x}",
            self.physical_ms, self.logical, self.node_id
        )
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_canonical_string())
    }
}

impl FromStr for Hlc {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.split('-');
        let phys_s = parts
            .next()
            .ok_or_else(|| DomainError::InvalidHlc(s.to_owned()))?;
        let log_s = parts
            .next()
            .ok_or_else(|| DomainError::InvalidHlc(s.to_owned()))?;
        let node_s = parts
            .next()
            .ok_or_else(|| DomainError::InvalidHlc(s.to_owned()))?;
        if parts.next().is_some() {
            return Err(DomainError::InvalidHlc(s.to_owned()));
        }
        let physical_ms = phys_s
            .parse::<u64>()
            .map_err(|_| DomainError::InvalidHlc(s.to_owned()))?;
        let logical = log_s
            .parse::<u16>()
            .map_err(|_| DomainError::InvalidHlc(s.to_owned()))?;
        let node_id =
            u64::from_str_radix(node_s, 16).map_err(|_| DomainError::InvalidHlc(s.to_owned()))?;
        Ok(Self {
            physical_ms,
            logical,
            node_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hlc_tick_receive_and_skew_clamp() -> Result<(), DomainError> {
        let a = Hlc::new(1_000, 0, 1);
        let a2 = a.tick(1_000);
        assert_eq!(a2.physical_ms, 1_000);
        assert_eq!(a2.logical, 1);

        let far_future = Hlc::new(9_000_000_000_000, 5, 99);
        let clamped = far_future.clamp_to_max_skew(1_700_000_000_000, DEFAULT_MAX_SKEW_MS);
        assert_eq!(clamped.physical_ms, 1_700_000_300_000);

        let encoded = clamped.to_canonical_string();
        let parsed = Hlc::from_str(&encoded)?;
        assert_eq!(parsed, clamped);

        let r = a2.receive(Hlc::new(1_000, 4, 2), 900);
        assert_eq!(r.physical_ms, 1_000);
        assert_eq!(r.logical, 5);
        assert_eq!(r.node_id, 1);

        assert!(a.to_canonical_string() < a2.to_canonical_string());
        Ok(())
    }
}
