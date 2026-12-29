//! Pure validators for container create/update payloads: restart
//! policies, bind-mount safety, port mappings. No IO — unit-tested.

use serde::Deserialize;

#[derive(Deserialize)]
pub struct UpdateResourcesRequest {
    pub cpus: Option<f64>,
    pub memory_mb: Option<u64>,
    pub restart: Option<String>,
}

/// Pure validator for restart policies (`DKR-06`).
pub fn valid_restart_policy(policy: &str) -> bool {
    matches!(
        policy.trim(),
        "no" | "always" | "unless-stopped" | "on-failure"
    )
}

/// Host paths a user-created container must never bind-mount (exact roots
/// plus anything beneath them): full host filesystem (`/`), credentials and
/// config (`/etc`, `/root`), kernel interfaces, and the Docker socket
/// (mounting it is equivalent to host root).
const BLOCKED_MOUNT_ROOTS: &[&str] = &[
    "/",
    "/etc",
    "/root",
    "/boot",
    "/sys",
    "/proc",
    "/dev",
    "/run/docker.sock",
    "/var/run/docker.sock",
];

/// Validate a `-v src:dst[:opts]` mount for `create_container`: named
/// volumes are fine; bind mounts may not target sensitive host trees.
pub fn valid_volume_mount(spec: &str) -> bool {
    let spec = spec.trim();
    if spec.is_empty() || spec.starts_with('-') {
        return false;
    }
    let Some((src, _rest)) = spec.split_once(':') else {
        return false; // anonymous volume: docker manages it, but require explicit form
    };
    if src.is_empty() {
        return false;
    }
    if !src.starts_with('/') {
        // Named volume (letters/digits/._-).
        return src
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    }
    let trimmed = src.trim_end_matches('/');
    let trimmed = if trimmed.is_empty() { "/" } else { trimmed };
    !BLOCKED_MOUNT_ROOTS
        .iter()
        .any(|r| trimmed == *r || trimmed.starts_with(&format!("{r}/")))
}

/// Validate a `-p` port mapping for `create_container`:
/// `[ip:]hostPort:containerPort[/tcp|udp|sctp]` or a bare `containerPort`.
/// Rejects flag-like values and non-numeric/out-of-range ports so a bad
/// spec fails with a clear 400 instead of a cryptic docker error.
pub fn valid_port_mapping(spec: &str) -> bool {
    let spec = spec.trim();
    if spec.is_empty() || spec.starts_with('-') || spec.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    let (main, proto_ok) = match spec.rsplit_once('/') {
        Some((m, p)) => (m, matches!(p, "tcp" | "udp" | "sctp")),
        None => (spec, true),
    };
    if !proto_ok || main.is_empty() {
        return false;
    }
    let valid_port = |s: &str| s.parse::<u16>().map(|n| n > 0).unwrap_or(false);
    // Bracketed IPv6 bind: [::1]:host:container
    let main_no_brackets;
    let main_ref: &str = if let Some(rest) = main.strip_prefix('[') {
        let Some((ip, tail)) = rest.split_once(']') else {
            return false;
        };
        if ip.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        let Some(stripped) = tail.strip_prefix(':') else {
            return false;
        };
        main_no_brackets = stripped.to_string();
        &main_no_brackets
    } else {
        main
    };
    let parts: Vec<&str> = main_ref.split(':').collect();
    match parts.as_slice() {
        [container] => valid_port(container),
        [host, container] => valid_port(host) && valid_port(container),
        [ip, host, container] => {
            ip.parse::<std::net::IpAddr>().is_ok() && valid_port(host) && valid_port(container)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_volume_mount_validation() {
        assert!(valid_volume_mount("mydata:/data"));
        assert!(valid_volume_mount("/var/www/app:/srv:ro"));
        assert!(valid_volume_mount("/home/user/files:/files"));
        assert!(!valid_volume_mount("/:/host"));
        assert!(!valid_volume_mount("/etc:/host-etc"));
        assert!(!valid_volume_mount("/root/.ssh:/ssh"));
        assert!(!valid_volume_mount(
            "/var/run/docker.sock:/var/run/docker.sock"
        ));
        assert!(!valid_volume_mount("-v:/oops"));
        assert!(valid_restart_policy("unless-stopped"));
        assert!(!valid_restart_policy("sometimes"));
    }

    #[test]
    fn test_port_mapping_validation() {
        assert!(valid_port_mapping("8080:80"));
        assert!(valid_port_mapping("127.0.0.1:8080:80"));
        assert!(valid_port_mapping("[::1]:8080:80"));
        assert!(valid_port_mapping("3000"));
        assert!(valid_port_mapping("8080:80/udp"));
        assert!(!valid_port_mapping("-v"));
        assert!(!valid_port_mapping("8080:99999"));
        assert!(!valid_port_mapping("abc:80"));
        assert!(!valid_port_mapping("8080:80/http"));
        assert!(!valid_port_mapping("8080:80:90:100"));
        assert!(!valid_port_mapping(""));
    }
}
