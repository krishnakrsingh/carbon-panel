//! Domain DNS readiness checker (`DOM-02`).
//!
//! Resolves `A`/`AAAA` records for a hostname and compares them against the
//! host's detected public IPv4 address (or checks whether the domain is behind
//! Cloudflare's proxy network) so beginners catch DNS mistakes before ACME.

use axum::{extract::Query, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Deserialize)]
pub struct DnsCheckQuery {
    pub host: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DnsCheckResult {
    pub host: String,
    pub resolved_ips: Vec<String>,
    pub expected_ip: Option<String>,
    pub matches: bool,
    pub behind_cloudflare_proxy: bool,
    pub hint: String,
}

/// Best-effort detection of the host's public IPv4 address.
/// Tries `curl -fsS --max-time 3 https://api.ipify.org` first, then falls back
/// to `hostname -I` filtered to non-private, non-loopback IPv4 addresses.
pub fn detect_public_ipv4() -> Option<String> {
    if let Ok(out) = std::process::Command::new("curl")
        .args(["-fsS", "--max-time", "3", "https://api.ipify.org"])
        .output()
    {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if let Ok(std::net::IpAddr::V4(ip)) = s.parse::<IpAddr>() {
                if !ip.is_private() && !ip.is_loopback() {
                    return Some(ip.to_string());
                }
            }
        }
    }
    if let Ok(out) = std::process::Command::new("hostname").arg("-I").output() {
        if out.status.success() {
            for tok in String::from_utf8_lossy(&out.stdout).split_whitespace() {
                if let Ok(IpAddr::V4(ip)) = tok.parse::<IpAddr>() {
                    if !ip.is_private() && !ip.is_loopback() && !ip.is_link_local() {
                        return Some(ip.to_string());
                    }
                }
            }
        }
    }
    None
}

/// True when `ip` falls inside well-known Cloudflare proxy IPv4 prefixes.
pub fn is_cloudflare_ip(ip: &IpAddr) -> bool {
    let IpAddr::V4(v4) = ip else {
        return false;
    };
    let cf_cidrs = [
        "173.245.48.0/20",
        "103.21.244.0/22",
        "103.22.200.0/22",
        "103.31.4.0/22",
        "141.101.64.0/18",
        "108.162.192.0/18",
        "190.93.240.0/20",
        "188.114.96.0/20",
        "197.234.240.0/22",
        "198.41.128.0/17",
        "162.158.0.0/15",
        "104.16.0.0/13",
        "104.24.0.0/14",
        "172.64.0.0/13",
        "131.0.72.0/22",
    ];
    crate::features::identity::auth::ip_allowed(
        *ip,
        &cf_cidrs.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    ) && !v4.is_loopback()
}

/// Pure classification of resolved IPs vs. expected VPS IP.
pub fn classify_dns_result(
    host: &str,
    resolved: &[IpAddr],
    expected_ip: Option<&str>,
) -> DnsCheckResult {
    let resolved_ips: Vec<String> = resolved.iter().map(|ip| ip.to_string()).collect();
    let behind_cf = resolved.iter().any(is_cloudflare_ip);
    let matches = expected_ip
        .map(|exp| resolved_ips.iter().any(|ip| ip == exp))
        .unwrap_or(false);

    let hint = if resolved_ips.is_empty() {
        format!(
            "No DNS A/AAAA records found for {host}. Create an A record pointing to your VPS IP."
        )
    } else if matches {
        format!(
            "{host} resolves directly to this VPS ({}). Ready for Let's Encrypt HTTP-01.",
            expected_ip.unwrap_or("")
        )
    } else if behind_cf {
        format!("{host} is proxied through Cloudflare. Use Cloudflare Tunnel or DNS-01 SSL (HTTP-01 may work in Flexible/Full mode).")
    } else if let Some(exp) = expected_ip {
        format!("{host} resolves to {}, not this VPS ({exp}). Update the A record and wait for DNS propagation.", resolved_ips.join(", "))
    } else {
        format!(
            "{host} resolves to {}. Could not auto-detect this host's public IPv4 to compare.",
            resolved_ips.join(", ")
        )
    };

    DnsCheckResult {
        host: host.to_string(),
        resolved_ips,
        expected_ip: expected_ip.map(|s| s.to_string()),
        matches,
        behind_cloudflare_proxy: behind_cf,
        hint,
    }
}

/// Core async check reused by both REST and MCP.
pub async fn check_host(host: &str) -> Result<DnsCheckResult, String> {
    let clean = host.trim().to_ascii_lowercase();
    if !crate::features::sites::vhosts::is_valid_domain(&clean) {
        return Err("invalid domain name".to_string());
    }
    let lookup_target = format!("{clean}:80");
    let resolved: Vec<IpAddr> = tokio::net::lookup_host(&lookup_target)
        .await
        .map(|iter| {
            let mut ips = Vec::new();
            for addr in iter {
                if !ips.contains(&addr.ip()) {
                    ips.push(addr.ip());
                }
            }
            ips
        })
        .unwrap_or_default();

    let expected = tokio::task::spawn_blocking(detect_public_ipv4)
        .await
        .ok()
        .flatten();
    Ok(classify_dns_result(&clean, &resolved, expected.as_deref()))
}

/// `GET /api/domains/check?host=app.example.com`
pub async fn check_dns(Query(q): Query<DnsCheckQuery>) -> impl IntoResponse {
    match check_host(&q.host).await {
        Ok(res) => (StatusCode::OK, Json(serde_json::json!(res))).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_match_mismatch_empty_and_cf_proxy() {
        let empty = classify_dns_result("app.example.com", &[], Some("198.51.100.5"));
        assert!(!empty.matches);
        assert!(!empty.behind_cloudflare_proxy);
        assert!(empty.hint.contains("No DNS"));

        let ok = classify_dns_result(
            "app.example.com",
            &["198.51.100.5".parse().unwrap()],
            Some("198.51.100.5"),
        );
        assert!(ok.matches);
        assert!(!ok.behind_cloudflare_proxy);

        let mismatch = classify_dns_result(
            "app.example.com",
            &["203.0.113.9".parse().unwrap()],
            Some("198.51.100.5"),
        );
        assert!(!mismatch.matches);
        assert!(mismatch.hint.contains("203.0.113.9"));

        let cf = classify_dns_result(
            "app.example.com",
            &["104.21.10.20".parse().unwrap()],
            Some("198.51.100.5"),
        );
        assert!(!cf.matches);
        assert!(cf.behind_cloudflare_proxy);
    }
}
