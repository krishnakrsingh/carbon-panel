//! Pure Nginx virtual-host validation, slugging, and config rendering.
//! Extracted from `sites/vhosts.rs` (zero Axum or filesystem writes).

use std::fmt::Write as _;
use std::path::Path;

use super::vhosts::Site;

pub fn is_valid_site_name(name: &str) -> bool {
    let n = name.trim();
    (1..=64).contains(&n.len())
        && !n.contains("..")
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !n.starts_with('-')
        && !n.starts_with('.')
}

/// Hostname/wildcard domain: labels of [a-z0-9-], no leading/trailing dash,
/// optional single leading `*.` wildcard. Max 253 chars.
pub fn is_valid_domain(domain: &str) -> bool {
    let d = domain.trim().to_ascii_lowercase();
    if d.is_empty() || d.len() > 253 {
        return false;
    }
    let rest = d.strip_prefix("*.").unwrap_or(&d);
    if rest.is_empty() || rest.contains('*') {
        return false;
    }
    rest.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// Reverse-proxy upstream like `http://127.0.0.1:3000` (http/https only).
pub fn is_valid_proxy_target(target: &str) -> bool {
    let t = target.trim();
    let Some((scheme, rest)) = t.split_once("://") else {
        return false;
    };
    if scheme != "http" && scheme != "https" {
        return false;
    }
    if rest.is_empty()
        || rest.contains(char::is_whitespace)
        || rest
            .chars()
            .any(|c| matches!(c, ';' | '{' | '}' | '"' | '\'' | '\\' | '#'))
        || rest.contains('/') && !rest.ends_with('/')
    {
        return false;
    }
    let authority = rest.trim_end_matches('/');
    if authority.is_empty() {
        return false;
    }
    // host[:port], or [ipv6][:port]. Bracketed hosts must be a real IPv6
    // literal — a blanket `starts_with('[')` bypass let `http://[x;}#]`
    // inject arbitrary nginx config through `proxy_pass`.
    let (host, port): (&str, Option<&str>) = if let Some(stripped) = authority.strip_prefix('[') {
        let Some(close) = stripped.find(']') else {
            return false;
        };
        let inside = &stripped[..close];
        if inside.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        let after = &stripped[close + 1..];
        if after.is_empty() {
            (inside, None)
        } else if let Some(p) = after.strip_prefix(':') {
            (inside, Some(p))
        } else {
            return false;
        }
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h, Some(p)),
            _ => (authority, None),
        }
    };
    if host.is_empty() {
        return false;
    }
    if let Some(p) = port {
        if p.parse::<u16>().map(|n| n == 0).unwrap_or(true) {
            return false;
        }
    }
    if authority.starts_with('[') {
        // Already validated as an IPv6 literal above.
        return true;
    }
    host.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in name.trim().to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-').to_string();
    if trimmed.is_empty() {
        "site".to_string()
    } else {
        trimmed
    }
}

pub fn config_file_name(name: &str) -> String {
    format!("carbon-{name}.conf")
}

const PROTECTED_ROOTS: &[&str] = &[
    "/",
    "/etc",
    "/bin",
    "/sbin",
    "/usr",
    "/var",
    "/boot",
    "/lib",
    "/root",
    "/home",
    "/home/arduino",
    "/proc",
    "/sys",
    "/dev",
];

/// Generic absolute-path policy for any path we read/write (cert files too).
pub(super) fn is_valid_dir_path(path: &str) -> bool {
    let trimmed = path.trim();
    // Paths are interpolated unescaped into nginx `root`/`ssl_certificate`
    // lines, so whitespace and nginx metacharacters are config injection.
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, ';' | '{' | '}' | '"' | '\'' | '#' | '\\'))
    {
        return false;
    }
    // Note: `Path::is_absolute()` is false for "/x" on Windows, so use the
    // same leading-slash policy as the files module.
    let p = Path::new(trimmed);
    trimmed.starts_with('/')
        && !trimmed.contains("..")
        && crate::features::host::files::is_safe_path(p)
}

/// Docroots additionally must not be a protected system root.
pub(super) fn is_valid_docroot(path: &str) -> bool {
    if !is_valid_dir_path(path) {
        return false;
    }
    let norm = path.trim().trim_end_matches('/');
    !PROTECTED_ROOTS
        .iter()
        .any(|r| norm == r.trim_end_matches('/'))
}

// ---------- rendering (pure) ----------

pub(super) fn render_server_block(out: &mut String, site: &Site, ssl: bool) {
    let domains = site.domains.join(" ");
    let log_base = format!("/var/log/nginx/carbon-{}", site.name);
    let listen = if ssl { "443 ssl" } else { "80" };
    out.push_str("server {\n");
    let _ = writeln!(out, "    listen {listen};");
    let _ = writeln!(out, "    listen [::]:{listen};");
    let _ = writeln!(out, "    server_name {domains};");
    let _ = writeln!(out, "    root {};", site.docroot);
    out.push_str("    index index.html index.htm;\n");
    // WAF rules (rate limits, bad-bot/SQLi blocks) live in a server-context
    // include; `write_site_config` guarantees the file exists before any
    // vhost that references it is written.
    let _ = writeln!(
        out,
        "    include {};",
        crate::features::security::waf::rules_inc_path().to_string_lossy()
    );
    out.push('\n');
    let _ = writeln!(out, "    access_log {log_base}.access.log;");
    let _ = writeln!(out, "    error_log {log_base}.error.log;");
    if site.max_body_mb > 0 {
        let _ = writeln!(out, "    client_max_body_size {}m;", site.max_body_mb);
    }
    if site.gzip {
        out.push_str("    gzip on;\n");
        out.push_str("    gzip_types text/plain text/css application/json application/javascript text/xml application/xml image/svg+xml;\n");
    }
    if let Some(ref origin) = site.cors_origin {
        if !origin.trim().is_empty() {
            let _ = writeln!(
                out,
                "    add_header Access-Control-Allow-Origin \"{}\" always;",
                origin.trim()
            );
            out.push_str("    add_header Access-Control-Allow-Methods \"GET, POST, PUT, DELETE, OPTIONS\" always;\n");
            out.push_str("    add_header Access-Control-Allow-Headers \"Authorization, Content-Type\" always;\n");
        }
    }
    if let (Some(_), Some(ref htfile)) = (&site.basic_auth_user, &site.basic_auth_file) {
        out.push_str("    auth_basic \"Restricted\";\n");
        let _ = writeln!(out, "    auth_basic_user_file {htfile};");
    }
    if ssl {
        if let Some(ssl_cfg) = &site.ssl {
            let _ = writeln!(out, "    ssl_certificate {};", ssl_cfg.cert_path);
            let _ = writeln!(out, "    ssl_certificate_key {};", ssl_cfg.key_path);
            out.push_str("    ssl_protocols TLSv1.2 TLSv1.3;\n");
            out.push_str("    ssl_session_cache shared:SSL:10m;\n");
            if site.hsts {
                out.push_str("    add_header Strict-Transport-Security \"max-age=63072000; includeSubDomains\" always;\n");
            }
        }
    }
    for rd in &site.redirects {
        let _ = writeln!(
            out,
            "\n    location = {} {{\n        return {} {};\n    }}",
            rd.from, rd.code, rd.to
        );
    }
    // ACME HTTP-01 challenges are served from a dedicated, nginx-readable
    // webroot for every site (static or proxied). The panel data dir can live
    // under /root (mode 0700), whose docroots nginx workers cannot traverse;
    // this location must therefore not depend on the site docroot. `^~` also
    // wins over the dotfile-deny regex in the WAF include.
    out.push_str("\n    location ^~ /.well-known/acme-challenge/ {\n");
    let _ = writeln!(
        out,
        "        root {};",
        crate::platform::paths::acme_webroot_nginx_path()
    );
    out.push_str("        default_type text/plain;\n    }\n");
    for rule in &site.proxy_rules {
        let _ = writeln!(out, "\n    location {} {{", rule.path);
        let _ = writeln!(out, "        proxy_pass {};", rule.upstream);
        out.push_str("        proxy_http_version 1.1;\n");
        out.push_str("        proxy_set_header Host $host;\n");
        out.push_str("        proxy_set_header X-Real-IP $remote_addr;\n");
        out.push_str("        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n");
        out.push_str("        proxy_set_header X-Forwarded-Proto $scheme;\n");
        if rule.websocket {
            out.push_str("        proxy_set_header Upgrade $http_upgrade;\n");
            out.push_str("        proxy_set_header Connection \"upgrade\";\n");
        }
        if site.proxy_timeout_secs > 0 {
            let _ = writeln!(
                out,
                "        proxy_read_timeout {}s;",
                site.proxy_timeout_secs
            );
            let _ = writeln!(
                out,
                "        proxy_send_timeout {}s;",
                site.proxy_timeout_secs
            );
        }
        out.push_str("    }\n");
    }
    out.push_str("\n    location / {\n");
    match &site.proxy_to {
        Some(upstream) => {
            let _ = writeln!(out, "        proxy_pass {upstream};");
            out.push_str("        proxy_http_version 1.1;\n");
            out.push_str("        proxy_set_header Host $host;\n");
            out.push_str("        proxy_set_header X-Real-IP $remote_addr;\n");
            out.push_str("        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n");
            out.push_str("        proxy_set_header X-Forwarded-Proto $scheme;\n");
            if site.websocket {
                out.push_str("        proxy_set_header Upgrade $http_upgrade;\n");
                out.push_str("        proxy_set_header Connection \"upgrade\";\n");
            }
            if site.proxy_timeout_secs > 0 {
                let _ = writeln!(
                    out,
                    "        proxy_read_timeout {}s;",
                    site.proxy_timeout_secs
                );
                let _ = writeln!(
                    out,
                    "        proxy_send_timeout {}s;",
                    site.proxy_timeout_secs
                );
            }
        }
        None => {
            if site.spa_fallback {
                out.push_str("        try_files $uri $uri/ /index.html;\n");
            } else {
                out.push_str("        try_files $uri $uri/ =404;\n");
            }
        }
    }
    out.push_str("    }\n}\n");
}

pub fn render_nginx_config(site: &Site) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Managed by Carbon Panel - site '{}' ({}). Edits are overwritten.",
        site.name, site.id
    );
    if site.ssl.is_some() && site.force_https {
        let domains = site.domains.join(" ");
        out.push_str("server {\n    listen 80;\n    listen [::]:80;\n");
        let _ = writeln!(out, "    server_name {domains};");
        out.push_str(
            "    location / {\n        return 301 https://$host$request_uri;\n    }\n}\n\n",
        );
        render_server_block(&mut out, site, true);
    } else if site.ssl.is_some() {
        render_server_block(&mut out, site, false);
        out.push('\n');
        render_server_block(&mut out, site, true);
    } else {
        render_server_block(&mut out, site, false);
    }
    out
}

// ---------- nginx integration ----------
