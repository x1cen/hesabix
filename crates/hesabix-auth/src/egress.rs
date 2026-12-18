//! Connect-time DNS-pinning SSRF egress protection (`R-12`, `G7`).
//!
//! Unlike pre-flight `getaddrinfo` checks (vulnerable to DNS rebinding TOCTOU),
//! `PinnedPublicResolver` resolves once inside `reqwest::dns::Resolve`, validates
//! EVERY returned IP address (including IPv4-mapped IPv6), and hands only verified
//! `SocketAddr`s directly to the socket connector.

use crate::error::AuthError;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

/// Returns `true` if `ip` belongs to any non-public, internal, reserved, CGNAT, or metadata range.
#[must_use]
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_ipv4(mapped);
            }
            let seg0 = v6.segments()[0];
            v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                // Unique-local IPv6 `fc00::/7`
                || (seg0 & 0xfe00) == 0xfc00
                // Link-local IPv6 `fe80::/10`
                || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

fn is_blocked_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_unspecified()          // 0.0.0.0/8
        || v4.is_loopback()      // 127.0.0.0/8
        || v4.is_private()       // 10/8, 172.16/12, 192.168/16
        || v4.is_link_local()    // 169.254.0.0/16 (incl. cloud metadata 169.254.169.254)
        || v4.is_multicast()     // 224.0.0.0/4
        || v4.is_broadcast()     // 255.255.255.255
        || o[0] == 0             // 0.0.0.0/8 ("this host")
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // CGNAT 100.64.0.0/10
        || o[0] >= 240 // Reserved 240.0.0.0/4
}

/// Validates a host literal or slice of resolved IPs.
pub fn validate_resolved_ips(host: &str, ips: &[IpAddr]) -> Result<(), AuthError> {
    if ips.is_empty() {
        return Err(AuthError::EgressBlocked(format!(
            "host resolved empty: {host}"
        )));
    }
    for &ip in ips {
        if is_blocked_ip(ip) {
            return Err(AuthError::EgressBlocked(format!(
                "blocked non-public IP {ip} for host {host}"
            )));
        }
    }
    Ok(())
}

/// Custom `reqwest` DNS resolver pinning validated public socket addresses at connect time.
#[derive(Debug, Default)]
pub struct PinnedPublicResolver;

impl Resolve for PinnedPublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let trimmed = host.trim_matches(['[', ']']);
            if let Ok(ip) = trimmed.parse::<IpAddr>() {
                validate_resolved_ips(&host, &[ip])
                    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
                let addrs: Addrs = Box::new(std::iter::once(SocketAddr::new(ip, 0)));
                return Ok(addrs);
            }

            let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();
            let ips: Vec<IpAddr> = resolved.iter().map(SocketAddr::ip).collect();
            validate_resolved_ips(&host, &ips)
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;

            let addrs: Addrs = Box::new(resolved.into_iter());
            Ok(addrs)
        })
    }
}

/// Constructs a hardened outbound `reqwest::Client` using `PinnedPublicResolver`,
/// `rustls`, disabled redirects (`Policy::none()`), and explicit timeouts.
pub fn build_safe_client(timeout: Duration) -> Result<reqwest::Client, AuthError> {
    reqwest::Client::builder()
        .dns_resolver(Arc::new(PinnedPublicResolver))
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(timeout)
        .https_only(true)
        .build()
        .map_err(|e| AuthError::EgressBlocked(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn blocks_all_internal_cgnat_metadata_and_mapped_ipv6() -> Result<(), Box<dyn std::error::Error>>
    {
        let blocked = [
            "0.0.0.0",
            "127.0.0.1",
            "10.0.0.1",
            "172.16.5.1",
            "192.168.1.10",
            "100.64.0.1",
            "169.254.169.254",
            "224.0.0.1",
            "240.0.0.1",
            "::",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:10.0.0.5",
        ];
        for s in blocked {
            let ip = IpAddr::from_str(s)?;
            assert!(is_blocked_ip(ip), "expected blocked IP: {s}");
            assert!(validate_resolved_ips("rebinding.example", &[ip]).is_err());
        }

        // Public IP allowed.
        let public = IpAddr::from_str("93.184.216.34")?;
        assert!(!is_blocked_ip(public));
        validate_resolved_ips("example.com", &[public])?;

        // Mixed DNS answer (one public + one private) MUST be rejected!
        let mixed = [public, IpAddr::from_str("127.0.0.1")?];
        assert!(validate_resolved_ips("evil.example", &mixed).is_err());
        Ok(())
    }
}
