//! Detect and coexist with an existing host reverse proxy.
//!
//! Real operator boxes are rarely clean: the first audited VPS already ran
//! **Caddy** owning `:80/:443` with live apps. Blindly writing Nginx vhosts on
//! such a host produces config Nginx can't serve (port bind failure) or a site
//! the actual edge proxy never reads. This module:
//!
//! 1. Detects which proxy owns ports 80/443 ([`detect_host_proxy`]).
//! 2. Renders and installs Caddy site blocks ([`upsert_caddy_site`]) using an
//!    import directory, so Carbon can publish direct-mode apps without
//!    displacing the operator's existing proxy.
//!
//! Nginx hosts keep using the existing `sites::vhosts` path unchanged.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// The reverse proxy currently bound to the public web ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HostProxy {
    Nginx,
    Caddy,
    Apache,
    /// Some other listener owns 80/443 (or multiple unknown proxies).
    Other,
    /// Nothing is listening on 80/443.
    None,
}

impl HostProxy {
    pub fn label(self) -> &'static str {
        match self {
            HostProxy::Nginx => "nginx",
            HostProxy::Caddy => "caddy",
            HostProxy::Apache => "apache",
            HostProxy::Other => "another proxy",
            HostProxy::None => "none",
        }
    }
}

/// Parse `ss -ltnp` output and identify the process serving :80/:443.
/// Pure so it can be unit-tested against captured output.
pub fn parse_proxy_from_ss(output: &str) -> HostProxy {
    let mut found: Option<HostProxy> = None;
    for line in output.lines() {
        // Local address column ends with :80 / :443 (or :::80 etc).
        let is_web_port = line.split_whitespace().any(|col| {
            let addr = col.rsplit(':').next().unwrap_or("");
            matches!(addr, "80" | "443")
        }) || line.contains(":80 ")
            || line.contains(":443 ");
        if !is_web_port {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let proxy = if lower.contains("nginx") {
            HostProxy::Nginx
        } else if lower.contains("caddy") {
            HostProxy::Caddy
        } else if lower.contains("apache2") || lower.contains("httpd") {
            HostProxy::Apache
        } else if lower.contains("users:") {
            HostProxy::Other
        } else {
            continue;
        };
        // Prefer a known proxy over "other"; conflicting known proxies -> Other.
        match (found, proxy) {
            (None, p) => found = Some(p),
            (Some(a), b) if a == b => {}
            (Some(HostProxy::Other), p) => found = Some(p),
            (Some(p), HostProxy::Other) => found = Some(p),
            (Some(_), _) => found = Some(HostProxy::Other),
        }
    }
    found.unwrap_or(HostProxy::None)
}

/// Inspect the live host (best-effort). Never errors: detection failure is
/// reported as [`HostProxy::None`] so callers preserve legacy behavior.
pub async fn detect_host_proxy() -> HostProxy {
    let out = tokio::task::spawn_blocking(|| {
        std::process::Command::new("ss")
            .args(["-ltnp"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    parse_proxy_from_ss(&out)
}

/// Directory Carbon drops per-site Caddy files into.
pub fn caddy_sites_dir() -> PathBuf {
    std::env::var("CARBON_CADDY_SITES_DIR")
        .ok()
        .map(|v| PathBuf::from(v.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("/etc/caddy/sites.d"))
}

fn caddyfile_path() -> PathBuf {
    std::env::var("CARBON_CADDYFILE")
        .ok()
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("/etc/caddy/Caddyfile"))
}

fn safe_site_name(name: &str) -> Result<String, String> {
    let slug = crate::features::sites::vhosts::slugify(name);
    if slug.is_empty()
        || !slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid site name for Caddy".into());
    }
    Ok(slug)
}

/// Strip the URL scheme/path so Caddy gets `host:port`.
fn upstream_hostport(upstream_url: &str) -> String {
    let rest = upstream_url
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or(rest)
        .to_string()
}

/// Render a managed Caddy site block. The markers let us replace/remove exactly
/// our block even if the file is later hand-edited.
pub fn render_caddy_block(name: &str, domain: &str, upstream_url: &str) -> Result<String, String> {
    let slug = safe_site_name(name)?;
    if !crate::features::sites::vhosts::is_valid_domain(domain) {
        return Err(format!("invalid domain: {domain}"));
    }
    let up = upstream_hostport(upstream_url);
    if up.is_empty() || !up.contains(':') {
        return Err("upstream must include host and port (e.g. 127.0.0.1:3000)".into());
    }
    Ok(format!(
        "# BEGIN carbon-managed {slug}\n{domain} {{\n    reverse_proxy {up}\n}}\n# END carbon-managed {slug}\n"
    ))
}

/// Ensure the main Caddyfile imports our sites directory. Returns the new
/// content if an import had to be appended (caller writes it), or None when
/// already configured. Pure transformation for testability.
pub fn ensure_import_line(caddyfile: &str, sites_dir: &Path) -> Option<String> {
    let import_glob = format!("import {}/*.caddy", sites_dir.display());
    let already = caddyfile
        .lines()
        .any(|l| l.trim() == import_glob || l.contains("carbon-managed-import"));
    if already {
        return None;
    }
    let mut content = caddyfile.to_string();
    if !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&format!(
        "\n# carbon-managed-import: sites published by Carbon Panel\n{import_glob}\n"
    ));
    Some(content)
}

/// Install (or replace) the Caddy site block, ensure the import exists, then
/// validate and reload Caddy. Requires root / permission to write /etc/caddy.
pub fn upsert_caddy_site(name: &str, domain: &str, upstream_url: &str) -> Result<PathBuf, String> {
    let slug = safe_site_name(name)?;
    let block = render_caddy_block(&slug, domain, upstream_url)?;
    let dir = caddy_sites_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let site_path = dir.join(format!("carbon-{slug}.caddy"));
    crate::platform::paths::atomic_write(&site_path, block).map_err(|e| e.to_string())?;

    // Ensure the root Caddyfile imports the sites dir (one-time, with backup).
    let cf = caddyfile_path();
    if let Ok(existing) = std::fs::read_to_string(&cf) {
        if let Some(updated) = ensure_import_line(&existing, &dir) {
            let backup = cf.with_extension("Caddyfile.carbon-bak");
            let _ = std::fs::copy(&cf, &backup);
            crate::platform::paths::atomic_write(&cf, updated).map_err(|e| e.to_string())?;
        }
    }

    validate_and_reload_caddy()?;
    Ok(site_path)
}

/// Remove a Carbon-managed Caddy site file and reload. Missing file is fine.
pub fn remove_caddy_site(name: &str) -> Result<(), String> {
    let slug = safe_site_name(name)?;
    let site_path = caddy_sites_dir().join(format!("carbon-{slug}.caddy"));
    let _ = std::fs::remove_file(&site_path);
    validate_and_reload_caddy()
}

fn validate_and_reload_caddy() -> Result<(), String> {
    // `caddy validate` catches syntax errors before reload.
    let validate = std::process::Command::new("caddy")
        .args(["validate", "--config", "/etc/caddy/Caddyfile"])
        .output();
    match validate {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            return Err(format!(
                "caddy validate failed: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ));
        }
        Err(e) => return Err(format!("caddy not available: {e}")),
    }
    // Prefer a graceful systemd reload; fall back to the CLI.
    let sysd = std::process::Command::new("systemctl")
        .args(["reload", "caddy"])
        .output();
    if matches!(sysd, Ok(o) if o.status.success()) {
        return Ok(());
    }
    let cli = std::process::Command::new("caddy")
        .args(["reload", "--config", "/etc/caddy/Caddyfile"])
        .output();
    match cli {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "caddy reload failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("caddy reload could not run: {e}")),
    }
}

/// Human guidance for when an unsupported proxy owns the web ports.
pub fn occupied_proxy_guidance(proxy: HostProxy) -> String {
    format!(
        "The host's public web ports (80/443) are already served by {}. \
         Carbon's direct mode configures Nginx/Caddy and must not disrupt it. \
         Options: (1) use Cloudflare Tunnel mode (no host ports needed); \
         (2) deploy on a free local port and add the site to your existing proxy; \
         (3) let Carbon manage the proxy after backing up its config.",
        proxy.label()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SS_NGINX: &str =
        "Netid State Recv-Q Send-Q Local Address:Port Peer Address:Port Process\n\
        tcp LISTEN 0 511 0.0.0.0:80 0.0.0.0:* users:((\"nginx\",pid=240,fd=6))\n\
        tcp LISTEN 0 511 0.0.0.0:443 0.0.0.0:* users:((\"nginx\",pid=240,fd=7))\n";
    const SS_CADDY: &str = "tcp LISTEN 0 4096 *:80 *:* users:((\"caddy\",pid=901,fd=5))\n\
        tcp LISTEN 0 4096 *:443 *:* users:((\"caddy\",pid=901,fd=6))\n";
    const SS_APACHE: &str = "tcp LISTEN 0 511 *:80 *:* users:((\"apache2\",pid=700,fd=3))\n";
    const SS_OTHER: &str = "tcp LISTEN 0 4096 *:443 *:* users:((\"node\",pid=123,fd=21))\n";

    #[test]
    fn parses_proxy_owner() {
        assert_eq!(parse_proxy_from_ss(SS_NGINX), HostProxy::Nginx);
        assert_eq!(parse_proxy_from_ss(SS_CADDY), HostProxy::Caddy);
        assert_eq!(parse_proxy_from_ss(SS_APACHE), HostProxy::Apache);
        assert_eq!(parse_proxy_from_ss(SS_OTHER), HostProxy::Other);
        assert_eq!(parse_proxy_from_ss(""), HostProxy::None);
    }

    #[test]
    fn renders_valid_caddy_block() {
        let block =
            render_caddy_block("My App", "app.example.com", "http://127.0.0.1:3000").unwrap();
        assert!(block.contains("app.example.com {"));
        assert!(block.contains("reverse_proxy 127.0.0.1:3000"));
        assert!(block.contains("BEGIN carbon-managed my-app"));
        assert!(block.contains("END carbon-managed my-app"));
        assert!(!block.contains("http://"));
    }

    #[test]
    fn rejects_bad_domain_and_upstream() {
        assert!(render_caddy_block("a", "not a domain", "http://127.0.0.1:1").is_err());
        assert!(render_caddy_block("a", "a.com", "/nohost").is_err());
    }

    #[test]
    fn import_line_added_once() {
        let dir = PathBuf::from("/etc/caddy/sites.d");
        let base = "# Caddyfile\n:80 {\n respond \"hi\"\n}\n";
        let updated = ensure_import_line(base, &dir).expect("should add import");
        assert!(updated.contains("import /etc/caddy/sites.d/*.caddy"));
        // Idempotent: the updated content already contains the exact line.
        assert!(ensure_import_line(&updated, &dir).is_none());
    }
}
