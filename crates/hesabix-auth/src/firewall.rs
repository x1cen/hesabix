//! Dynamic IP/path/method firewall evaluator and token-bucket rate limiter.

use dashmap::DashMap;
use ipnet::IpNet;
use std::net::IpAddr;
use std::time::Instant;

/// Single firewall rule.
#[derive(Debug, Clone)]
pub struct FirewallRule {
    /// Target IP network CIDR.
    pub cidr: IpNet,
    /// Path prefix match (e.g., `/api/v2/auth`).
    pub path_prefix: String,
    /// HTTP method (`*` for any).
    pub method: String,
    /// `true` to deny, `false` to explicitly allow.
    pub deny: bool,
}

/// Token-bucket state for a single key.
#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: u32,
    capacity: u32,
    refill_per_sec: u32,
    last_refill: Instant,
}

/// Thread-safe firewall & rate-limiter state.
pub struct FirewallState {
    trusted_proxies: Vec<IpNet>,
    rules: Vec<FirewallRule>,
    buckets: DashMap<String, Bucket>,
}

impl FirewallState {
    /// Constructs a new firewall state with explicit trusted reverse-proxy CIDRs.
    #[must_use]
    pub fn new(trusted_proxies: Vec<IpNet>, rules: Vec<FirewallRule>) -> Self {
        Self {
            trusted_proxies,
            rules,
            buckets: DashMap::new(),
        }
    }

    /// Resolves the effective client IP, reading `X-Forwarded-For` ONLY when the immediate
    /// peer IP belongs to `trusted_proxies` (`S2 I4`).
    #[must_use]
    pub fn resolve_client_ip(&self, peer_ip: IpAddr, x_forwarded_for: Option<&str>) -> IpAddr {
        let from_proxy = self
            .trusted_proxies
            .iter()
            .any(|net| net.contains(&peer_ip));
        if !from_proxy {
            return peer_ip;
        }
        if let Some(xff) = x_forwarded_for {
            for part in xff.split(',') {
                if let Ok(ip) = part.trim().parse::<IpAddr>() {
                    return ip;
                }
            }
        }
        peer_ip
    }

    /// Returns `true` if a request matches a deny rule.
    #[must_use]
    pub fn is_denied(&self, client_ip: IpAddr, path: &str, method: &str) -> bool {
        for rule in &self.rules {
            let method_match = rule.method == "*" || rule.method.eq_ignore_ascii_case(method);
            if method_match && path.starts_with(&rule.path_prefix) && rule.cidr.contains(&client_ip)
            {
                return rule.deny;
            }
        }
        false
    }

    /// Checks a per-key token bucket using integer arithmetic (zero `f64`).
    #[must_use]
    pub fn check_rate_limit(&self, key: &str, capacity: u32, refill_per_sec: u32) -> bool {
        let now = Instant::now();
        let mut entry = self.buckets.entry(key.to_owned()).or_insert(Bucket {
            tokens: capacity,
            capacity,
            refill_per_sec: refill_per_sec.max(1),
            last_refill: now,
        });
        let elapsed_secs = now.duration_since(entry.last_refill).as_secs();
        if elapsed_secs > 0 {
            let added = u32::try_from(elapsed_secs)
                .unwrap_or(u32::MAX)
                .saturating_mul(entry.refill_per_sec);
            entry.tokens = entry.tokens.saturating_add(added).min(entry.capacity);
            entry.last_refill = now;
        }
        if entry.tokens > 0 {
            entry.tokens -= 1;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn trusted_proxy_and_rate_limiter() -> Result<(), Box<dyn std::error::Error>> {
        let proxy_net = IpNet::from_str("10.0.0.0/8")?;
        let denied_net = IpNet::from_str("203.0.113.0/24")?;
        let fw = FirewallState::new(
            vec![proxy_net],
            vec![FirewallRule {
                cidr: denied_net,
                path_prefix: "/api/v2/auth".to_owned(),
                method: "POST".to_owned(),
                deny: true,
            }],
        );
        // Untrusted peer cannot spoof X-Forwarded-For!
        let direct_peer = IpAddr::from_str("198.51.100.5")?;
        assert_eq!(
            fw.resolve_client_ip(direct_peer, Some("203.0.113.7")),
            direct_peer
        );
        // Trusted proxy XFF honored.
        let proxy_peer = IpAddr::from_str("10.1.2.3")?;
        let real = fw.resolve_client_ip(proxy_peer, Some("203.0.113.7, 10.1.2.3"));
        assert_eq!(real, IpAddr::from_str("203.0.113.7")?);
        assert!(fw.is_denied(real, "/api/v2/auth/login", "POST"));
        assert!(!fw.is_denied(real, "/api/v2/health", "GET"));

        assert!(fw.check_rate_limit("k", 2, 1));
        assert!(fw.check_rate_limit("k", 2, 1));
        assert!(!fw.check_rate_limit("k", 2, 1));
        Ok(())
    }
}
