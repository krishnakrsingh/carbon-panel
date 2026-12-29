//! Native Nginx WAF & Anti-Abuse (`SEC-08`) — free equivalent of aaPanel Pro
//! Website Firewall & 1Panel Pro WAF.
//!
//! Renders `carbon-waf-global.conf` + per-site include snippets inside the
//! Nginx dir, validates via `nginx -t` before reloading, and parses Nginx
//! access logs for `403`/`429`/`444` attack spikes with 1-click IP banning.

use axum::{extract::Query, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap, fmt::Write as _, fs, net::IpAddr, path::PathBuf, process::Command,
};

#[derive(Clone, Serialize, Deserialize)]
pub struct WafConfig {
    pub enabled: bool,
    pub block_sqli_xss: bool,
    pub block_bad_bots: bool,
    pub block_dotfiles: bool,
    pub block_xmlrpc: bool,
    pub rate_limit_rps: u32,
    pub rate_limit_burst: u32,
    pub conn_limit_per_ip: u32,
    pub blocked_ips: Vec<String>,
    pub allow_ips: Vec<String>,
    pub hotlink_protection: bool,
}

impl Default for WafConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            block_sqli_xss: true,
            block_bad_bots: true,
            block_dotfiles: true,
            block_xmlrpc: true,
            rate_limit_rps: 20,
            rate_limit_burst: 40,
            conn_limit_per_ip: 30,
            blocked_ips: Vec::new(),
            allow_ips: Vec::new(),
            hotlink_protection: false,
        }
    }
}

fn waf_path() -> PathBuf {
    crate::platform::paths::config_file("waf.json")
}

fn nginx_dir() -> PathBuf {
    std::env::var("CARBON_NGINX_DIR")
        .ok()
        .map(|v| PathBuf::from(v.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("/etc/nginx/conf.d"))
}

pub fn valid_ip_or_cidr(s: &str) -> bool {
    let t = s.trim();
    match t.split_once('/') {
        None => t.parse::<IpAddr>().is_ok(),
        Some((ip, prefix)) => {
            let Ok(addr) = ip.parse::<IpAddr>() else {
                return false;
            };
            let Ok(len) = prefix.parse::<u32>() else {
                return false;
            };
            match addr {
                IpAddr::V4(_) => len <= 32,
                IpAddr::V6(_) => len <= 128,
            }
        }
    }
}

pub fn load_config() -> WafConfig {
    crate::store::state_db::load("waf", &waf_path()).unwrap_or_default()
}

pub fn save_config(cfg: &WafConfig) -> Result<(), String> {
    let path = waf_path();
    crate::platform::paths::with_file_lock(&path, || {
        crate::store::state_db::save("waf", &path, cfg)
    })
}

/// Pure renderer for `carbon-waf-global.conf` (`http {}` context).
pub fn render_waf_global(cfg: &WafConfig) -> String {
    let mut out = String::from("# Managed by Carbon Panel WAF — edits are overwritten.\n");
    if !cfg.enabled {
        out.push_str("# WAF disabled.\n");
        return out;
    }
    let rps = cfg.rate_limit_rps.clamp(1, 1000);
    let _ = writeln!(
        out,
        "limit_req_zone $binary_remote_addr zone=carbon_waf_req:10m rate={rps}r/s;"
    );
    out.push_str("limit_conn_zone $binary_remote_addr zone=carbon_waf_conn:10m;\n");
    if !cfg.blocked_ips.is_empty() || !cfg.allow_ips.is_empty() {
        out.push_str("geo $carbon_waf_blocked {\n    default 0;\n");
        for ip in &cfg.allow_ips {
            if valid_ip_or_cidr(ip) {
                let _ = writeln!(out, "    {ip} 0;");
            }
        }
        for ip in &cfg.blocked_ips {
            if valid_ip_or_cidr(ip) {
                let _ = writeln!(out, "    {ip} 1;");
            }
        }
        out.push_str("}\n");
    }
    if cfg.block_bad_bots {
        out.push_str(
            "map $http_user_agent $carbon_waf_bad_bot {\n\
             \x20   default 0;\n\
             \x20   ~*(sqlmap|nikto|nmap|masscan|acunetix|nessus|zgrab|havij|dirbuster|gobuster) 1;\n\
             }\n",
        );
    }
    out
}

/// Pure renderer for per-site `carbon-waf-rules.inc` (`server {}` context).
pub fn render_waf_rules_inc(cfg: &WafConfig) -> String {
    let mut out = String::from("# Managed by Carbon Panel WAF — server-level include.\n");
    if !cfg.enabled {
        return out;
    }
    let burst = cfg.rate_limit_burst.clamp(1, 2000);
    let conn = cfg.conn_limit_per_ip.clamp(1, 1000);
    let _ = writeln!(out, "limit_req zone=carbon_waf_req burst={burst} nodelay;");
    let _ = writeln!(out, "limit_conn carbon_waf_conn {conn};");
    if !cfg.blocked_ips.is_empty() {
        out.push_str("if ($carbon_waf_blocked) { return 403; }\n");
    }
    if cfg.block_bad_bots {
        out.push_str("if ($carbon_waf_bad_bot) { return 403; }\n");
    }
    if cfg.block_dotfiles {
        out.push_str(
            "location ~ /\\.(?!well-known) { deny all; access_log off; log_not_found off; }\n\
             location ~* \\.(bak|config|sql|fla|psd|ini|log|sh|inc|swp|dist|env)$ { deny all; }\n",
        );
    }
    if cfg.block_xmlrpc {
        out.push_str("location = /xmlrpc.php { deny all; }\n");
    }
    if cfg.block_sqli_xss {
        out.push_str(
            "if ($query_string ~* \"(union.*select|concat\\(|benchmark\\(|sleep\\(|<script|%3cscript|\\.\\./|etc/passwd)\") { return 403; }\n",
        );
    }
    if cfg.hotlink_protection {
        out.push_str(
            "location ~* \\.(gif|png|jpe?g|webp|svg|css|js)$ {\n\
             \x20   valid_referers none blocked server_names;\n\
             \x20   if ($invalid_referer) { return 403; }\n\
             }\n",
        );
    }
    out
}

/// Per-site rules include. Deliberately NOT in the nginx `conf.d` include
/// path: the rules are server-context directives (`location`, `if`), which
/// nginx rejects at http level — previously this file sat in conf.d and
/// broke `nginx -t` (and no vhost included it, so rules never applied).
pub fn rules_inc_path() -> PathBuf {
    nginx_dir().join("snippets").join("carbon-waf-rules.inc")
}

/// Guarantee both WAF files exist, rendered from the persisted config.
/// Called before writing any site vhost: vhosts include the rules file,
/// which references variables (`$carbon_waf_bad_bot`, …) defined only in
/// the global file — recreating just the include (e.g. after a restart
/// cleared the conf.d directory) made `nginx -t` fail with
/// "unknown variable" and broke site creation.
pub fn ensure_waf_files() {
    let dir = nginx_dir();
    let _ = fs::create_dir_all(&dir);
    let global_path = dir.join("carbon-waf-global.conf");
    let inc_path = rules_inc_path();
    if let Some(parent) = inc_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let cfg = load_config();
    if !global_path.exists() {
        let _ = crate::platform::paths::atomic_write(&global_path, render_waf_global(&cfg));
    }
    if !inc_path.exists() {
        let _ = crate::platform::paths::atomic_write(&inc_path, render_waf_rules_inc(&cfg));
    }
}

pub fn apply_waf_files(cfg: &WafConfig) -> Result<String, String> {
    let dir = nginx_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let global_path = dir.join("carbon-waf-global.conf");
    let inc_path = rules_inc_path();
    if let Some(parent) = inc_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let prev_global = fs::read_to_string(&global_path).ok();
    let prev_inc = fs::read_to_string(&inc_path).ok();
    crate::platform::paths::atomic_write(&global_path, render_waf_global(cfg))
        .map_err(|e| e.to_string())?;
    crate::platform::paths::atomic_write(&inc_path, render_waf_rules_inc(cfg))
        .map_err(|e| e.to_string())?;
    // Existing vhosts must pick up the include (new sites get it from
    // render_server_block); refresh them so toggling the WAF takes effect
    // without recreating every site.
    let _ = crate::features::sites::vhosts::refresh_all_site_configs();
    let nginx_ok = Command::new("nginx")
        .arg("-v")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !nginx_ok {
        return Ok("waf config written (nginx not installed)".to_string());
    }
    let test = Command::new("nginx")
        .arg("-t")
        .output()
        .map_err(|e| e.to_string())?;
    if !test.status.success() {
        // Automatic rollback
        match prev_global {
            Some(p) => {
                let _ = crate::platform::paths::atomic_write(&global_path, p);
            }
            None => {
                let _ = fs::remove_file(&global_path);
            }
        }
        match prev_inc {
            Some(p) => {
                let _ = crate::platform::paths::atomic_write(&inc_path, p);
            }
            None => {
                let _ = fs::remove_file(&inc_path);
            }
        }
        let _ = crate::features::sites::vhosts::refresh_all_site_configs();
        return Err(format!(
            "nginx -t failed (rolled back): {}",
            String::from_utf8_lossy(&test.stderr).trim()
        ));
    }
    let _ = crate::features::sites::vhosts::reload_nginx();
    Ok("waf rules applied and nginx reloaded".to_string())
}

#[derive(Serialize)]
pub struct WafHit {
    pub ip: String,
    pub status: u16,
    pub method: String,
    pub uri: String,
    pub raw: String,
}

/// Pure parser over Nginx combined access log lines extracting 403/429/444 hits.
pub fn parse_waf_hits(log_text: &str, max_hits: usize) -> (Vec<WafHit>, Vec<(String, usize)>) {
    let mut hits = Vec::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for line in log_text.lines().rev() {
        let ip = line.split_whitespace().next().unwrap_or("").to_string();
        if ip.parse::<IpAddr>().is_err() {
            continue;
        }
        let Some(q1) = line.find('"') else { continue };
        let Some(q2_rel) = line[q1 + 1..].find('"') else {
            continue;
        };
        let req = &line[q1 + 1..q1 + 1 + q2_rel];
        let after = line[q1 + 1 + q2_rel + 1..].trim_start();
        let status: u16 = after
            .split_whitespace()
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if !matches!(status, 403 | 429 | 444) {
            continue;
        }
        *counts.entry(ip.clone()).or_insert(0) += 1;
        if hits.len() < max_hits {
            let mut rp = req.split_whitespace();
            let method = rp.next().unwrap_or("-").to_string();
            let uri = rp.next().unwrap_or("-").to_string();
            hits.push(WafHit {
                ip,
                status,
                method,
                uri,
                raw: line.chars().take(240).collect(),
            });
        }
    }
    let mut top_ips: Vec<(String, usize)> = counts.into_iter().collect();
    top_ips.sort_by_key(|a| std::cmp::Reverse(a.1));
    top_ips.truncate(10);
    (hits, top_ips)
}

// ---------- REST Handlers ----------

pub async fn get_waf() -> impl IntoResponse {
    let cfg = load_config();
    Json(serde_json::json!({
        "config": cfg,
        "global_preview": render_waf_global(&cfg),
        "rules_preview": render_waf_rules_inc(&cfg),
    }))
}

pub async fn save_waf(Json(mut cfg): Json<WafConfig>) -> impl IntoResponse {
    cfg.blocked_ips.retain(|ip| valid_ip_or_cidr(ip));
    cfg.allow_ips.retain(|ip| valid_ip_or_cidr(ip));
    cfg.rate_limit_rps = cfg.rate_limit_rps.clamp(1, 1000);
    cfg.rate_limit_burst = cfg.rate_limit_burst.clamp(1, 2000);
    cfg.conn_limit_per_ip = cfg.conn_limit_per_ip.clamp(1, 1000);
    // Apply to nginx first, persist only on success — otherwise a config
    // that fails `nginx -t` is saved while the live files are rolled back,
    // and the panel shows a config that is not actually in effect.
    match apply_waf_files(&cfg) {
        Ok(msg) => {
            if let Err(e) = save_config(&cfg) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response();
            }
            crate::features::observability::activity::record(
                "security.waf",
                &format!("updated WAF config (enabled={})", cfg.enabled),
                "ok",
            );
            Json(serde_json::json!({ "status": "ok", "message": msg, "config": cfg }))
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct IpBody {
    pub ip: String,
}

pub async fn block_ip(Json(body): Json<IpBody>) -> impl IntoResponse {
    let ip = body.ip.trim().to_string();
    if !valid_ip_or_cidr(&ip) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid IP or CIDR" })),
        )
            .into_response();
    }
    let mut cfg = load_config();
    if !cfg.blocked_ips.contains(&ip) {
        cfg.blocked_ips.push(ip.clone());
    }
    if let Err(e) = save_config(&cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    let msg = apply_waf_files(&cfg).unwrap_or_else(|e| e);
    crate::features::observability::activity::record(
        "security.waf",
        &format!("blocked IP {ip}"),
        "ok",
    );
    Json(serde_json::json!({ "status": "blocked", "ip": ip, "message": msg })).into_response()
}

pub async fn get_waf_hits(Query(q): Query<HashMap<String, String>>) -> impl IntoResponse {
    let max = q
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    let mut combined = String::new();
    if let Ok(rd) = fs::read_dir("/var/log/nginx") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".access.log") || name == "access.log" {
                if let Ok(content) = fs::read_to_string(e.path()) {
                    let start = content.len().saturating_sub(256 * 1024);
                    combined.push_str(&content[start..]);
                    combined.push('\n');
                }
            }
        }
    }
    let (hits, top_ips) = parse_waf_hits(&combined, max);
    Json(serde_json::json!({ "hits": hits, "top_ips": top_ips }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waf_render_and_ip_validation() {
        assert!(valid_ip_or_cidr("1.2.3.4"));
        assert!(valid_ip_or_cidr("10.0.0.0/8"));
        assert!(!valid_ip_or_cidr("10.0.0.0/99"));
        assert!(!valid_ip_or_cidr("bad; return 200;"));
        let cfg = WafConfig {
            enabled: true,
            blocked_ips: vec!["1.2.3.4".into(), "invalid;evil".into()],
            ..Default::default()
        };
        let g = render_waf_global(&cfg);
        assert!(g.contains("limit_req_zone"));
        assert!(g.contains("1.2.3.4 1;"));
        assert!(!g.contains("invalid;evil"));
        let inc = render_waf_rules_inc(&cfg);
        assert!(inc.contains("carbon_waf_blocked"));
        assert!(inc.contains("xmlrpc.php"));
    }

    #[test]
    fn parse_waf_hits_extracts_blocks() {
        let log = "198.51.100.5 - - [25/Dec/2026:01:00:00 +0000] \"GET /.env HTTP/1.1\" 403 153 \"-\" \"sqlmap\"\n\
                   198.51.100.5 - - [25/Dec/2026:01:00:01 +0000] \"GET /api HTTP/1.1\" 429 120 \"-\" \"curl\"\n\
                   203.0.113.2 - - [25/Dec/2026:01:00:02 +0000] \"GET / HTTP/1.1\" 200 512 \"-\" \"Mozilla\"\n";
        let (hits, top) = parse_waf_hits(log, 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(top[0], ("198.51.100.5".to_string(), 2));
    }
}
