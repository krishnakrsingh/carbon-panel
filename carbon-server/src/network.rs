use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Serialize)]
pub struct ListeningPort {
    pub proto: String,
    pub state: String,
    pub local: String,
    pub port: String,
    pub process: String,
}

#[derive(Serialize)]
pub struct WifiNetwork {
    pub active: bool,
    pub ssid: String,
    pub signal: String,
    pub security: String,
    pub freq: String,
}

pub async fn list_ports() -> Json<Vec<ListeningPort>> {
    let out = tokio::task::spawn_blocking(|| Command::new("ss").args(["-tulpnH"]).output()).await;

    let mut ports = Vec::new();
    if let Ok(Ok(o)) = out {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 5 {
                continue;
            }
            let proto = cols[0].to_string();
            let state = cols[1].to_string();
            let local = cols[4].to_string();
            let port = local.rsplit(':').next().unwrap_or("").to_string();
            let process = if cols.len() >= 7 {
                cols[6..].join(" ")
            } else {
                String::new()
            };
            ports.push(ListeningPort {
                proto,
                state,
                local,
                port,
                process,
            });
        }
    }
    ports.sort_by(|a, b| {
        a.port
            .parse::<u32>()
            .unwrap_or(99999)
            .cmp(&b.port.parse::<u32>().unwrap_or(99999))
    });
    Json(ports)
}

pub async fn get_firewall() -> Json<serde_json::Value> {
    let out = tokio::task::spawn_blocking(|| {
        let status = Command::new("systemctl")
            .args(["is-active", "carbon-firewall"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unknown".to_string());

        let rules_out = Command::new("iptables")
            .args(["-L", "-n", "-v", "--line-numbers"])
            .output()
            .ok();
        let (rules, note) = match rules_out {
            Some(o) if o.status.success() => (String::from_utf8_lossy(&o.stdout).to_string(), ""),
            Some(o) => (String::new(), {
                let err = String::from_utf8_lossy(&o.stderr);
                if err.contains("Permission") || err.contains("root") {
                    "Run Carbon Panel as root (default systemd unit) to read iptables rules."
                } else {
                    "iptables output unavailable."
                }
            }),
            None => (String::new(), "iptables not found."),
        };

        let script =
            std::fs::read_to_string("/usr/local/sbin/unoq-firewall.sh").unwrap_or_default();
        (status, rules, note.to_string(), script)
    })
    .await;

    match out {
        Ok((service_status, rules, note, script)) => Json(serde_json::json!({
            "service_status": service_status,
            "rules": rules,
            "note": note,
            "script": script,
        })),
        Err(e) => Json(serde_json::json!({ "error": e.to_string() })),
    }
}

pub async fn get_wifi() -> Json<serde_json::Value> {
    let out = tokio::task::spawn_blocking(|| {
        let ip_out = Command::new("ip")
            .args(["-br", "addr"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();

        let interfaces: Vec<serde_json::Value> = ip_out
            .lines()
            .filter_map(|line| {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() < 2 {
                    return None;
                }
                Some(serde_json::json!({
                    "name": cols[0],
                    "state": cols[1],
                    "addrs": if cols.len() > 2 { cols[2..].join(", ") } else { String::new() }
                }))
            })
            .collect();

        let mut networks = Vec::new();
        if let Ok(o) = Command::new("nmcli")
            .args([
                "-t",
                "-f",
                "IN-USE,SSID,SIGNAL,SECURITY,FREQ",
                "dev",
                "wifi",
                "list",
                "--rescan",
                "no",
            ])
            .output()
        {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let parts: Vec<&str> = line.split(':').collect();
                if parts.len() >= 5 && !parts[1].is_empty() {
                    networks.push(WifiNetwork {
                        active: parts[0] == "*",
                        ssid: parts[1].to_string(),
                        signal: parts[2].to_string(),
                        security: parts[3].to_string(),
                        freq: parts[4].to_string(),
                    });
                }
            }
        }
        networks.sort_by(|a, b| {
            b.active.cmp(&a.active).then_with(|| {
                b.signal
                    .parse::<u32>()
                    .unwrap_or(0)
                    .cmp(&a.signal.parse::<u32>().unwrap_or(0))
            })
        });

        let arduino_cli = Command::new("/usr/bin/arduino-cli")
            .arg("version")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();

        let usb_out = Command::new("lsusb")
            .output()
            .ok()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        (interfaces, networks, arduino_cli, usb_out)
    })
    .await;

    match out {
        Ok((interfaces, networks, arduino_cli, usb_devices)) => Json(serde_json::json!({
            "interfaces": interfaces,
            "networks": networks,
            "arduino_cli": arduino_cli,
            "usb_devices": usb_devices,
        })),
        Err(e) => Json(serde_json::json!({ "error": e.to_string() })),
    }
}

// ---------- Firewall rule editor (NET-02) ----------
//
// Single-rule ACCEPT add/delete only — no flush, no chain surgery, no shell.
// `dry_run` returns the exact iptables argv without executing it. Deleting
// the inbound SSH allow rule is refused (operator lockout guard).

#[derive(Deserialize)]
pub struct FirewallRuleBody {
    pub action: String,   // "add" | "delete"
    pub protocol: String, // tcp | udp
    pub port: u16,
    #[serde(default)]
    pub source: Option<String>, // IP or CIDR, empty = anywhere
    #[serde(default)]
    pub direction: Option<String>, // in | out (default in)
    #[serde(default)]
    pub target: Option<String>, // ACCEPT | DROP | REJECT (default ACCEPT)
    #[serde(default)]
    pub allow_lockout: bool,
    #[serde(default)]
    pub dry_run: bool,
}

/// One-click common firewall presets (`SEC-U02`).
pub async fn firewall_presets() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "presets": [
            { "id": "ssh", "label": "SSH", "protocol": "tcp", "port": 22, "target": "ACCEPT", "direction": "in" },
            { "id": "http", "label": "HTTP", "protocol": "tcp", "port": 80, "target": "ACCEPT", "direction": "in" },
            { "id": "https", "label": "HTTPS", "protocol": "tcp", "port": 443, "target": "ACCEPT", "direction": "in" },
            { "id": "panel", "label": "Carbon Panel", "protocol": "tcp", "port": 18080, "target": "ACCEPT", "direction": "in" }
        ]
    }))
}

pub fn valid_source(source: &str) -> bool {
    let s = source.trim();
    if s.is_empty() {
        return true;
    }
    match s.split_once('/') {
        None => s.parse::<std::net::IpAddr>().is_ok(),
        Some((network, prefix)) => {
            let Ok(ip) = network.parse::<std::net::IpAddr>() else {
                return false;
            };
            let Ok(len): Result<u32, _> = prefix.parse() else {
                return false;
            };
            match ip {
                std::net::IpAddr::V4(_) => len <= 32,
                std::net::IpAddr::V6(_) => len <= 128,
            }
        }
    }
}

/// Pure: validate a rule request and build the iptables argv. Err is a
/// user-facing message.
pub fn build_rule_args(body: &FirewallRuleBody) -> Result<Vec<String>, String> {
    let proto = body.protocol.trim().to_ascii_lowercase();
    if proto != "tcp" && proto != "udp" {
        return Err("protocol must be tcp or udp".to_string());
    }
    if body.port == 0 {
        return Err("port must be 1-65535".to_string());
    }
    let direction = body
        .direction
        .as_deref()
        .unwrap_or("in")
        .trim()
        .to_ascii_lowercase();
    let chain = match direction.as_str() {
        "in" => "INPUT",
        "out" => "OUTPUT",
        _ => return Err("direction must be in or out".to_string()),
    };
    let source = body.source.as_deref().unwrap_or("").trim();
    if !valid_source(source) {
        return Err("source must be an IP address or CIDR range".to_string());
    }
    let target = body
        .target
        .as_deref()
        .unwrap_or("ACCEPT")
        .trim()
        .to_ascii_uppercase();
    if !matches!(target.as_str(), "ACCEPT" | "DROP" | "REJECT") {
        return Err("target must be ACCEPT, DROP, or REJECT".to_string());
    }
    let verb = match body.action.trim().to_ascii_lowercase().as_str() {
        "add" => {
            if !body.allow_lockout
                && chain == "INPUT"
                && proto == "tcp"
                && source.is_empty()
                && matches!(target.as_str(), "DROP" | "REJECT")
                && matches!(body.port, 22 | 18080)
            {
                return Err(format!(
                    "refusing to {target} unrestricted inbound port {} (lockout guard); narrow by source CIDR or confirm explicitly",
                    body.port
                ));
            }
            "-A"
        }
        "delete" => {
            if !body.allow_lockout
                && chain == "INPUT"
                && proto == "tcp"
                && body.port == 22
                && source.is_empty()
                && target == "ACCEPT"
            {
                return Err("refusing to delete the inbound SSH allow rule (lockout guard); pass a specific source CIDR to narrow it instead".to_string());
            }
            "-D"
        }
        _ => return Err("action must be add or delete".to_string()),
    };
    let mut args = vec![
        verb.to_string(),
        chain.to_string(),
        "-p".to_string(),
        proto,
        "--dport".to_string(),
        body.port.to_string(),
    ];
    if !source.is_empty() {
        args.push("-s".to_string());
        args.push(source.to_string());
    }
    args.push("-j".to_string());
    args.push(target);
    Ok(args)
}

pub async fn apply_firewall_rule(Json(body): Json<FirewallRuleBody>) -> impl IntoResponse {
    let args = match build_rule_args(&body) {
        Ok(a) => a,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };
    if body.dry_run {
        return (
            StatusCode::OK,
            Json(serde_json::json!({ "dry_run": true, "command": std::iter::once("iptables".to_string()).chain(args).collect::<Vec<_>>() })),
        )
            .into_response();
    }
    match crate::docker::run_bounded("iptables", &args, 15).await {
        Ok((true, _, _)) => {
            crate::activity::record(
                "firewall",
                &format!(
                    "iptables {} {} dport {}{}",
                    body.action,
                    body.protocol,
                    body.port,
                    body.source
                        .as_deref()
                        .map(|s| format!(" from {s}"))
                        .unwrap_or_default()
                ),
                "ok",
            );
            (StatusCode::OK, Json(serde_json::json!({ "status": "applied", "command": std::iter::once("iptables".to_string()).chain(args).collect::<Vec<_>>() }))).into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim().to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(action: &str, proto: &str, port: u16, source: &str) -> FirewallRuleBody {
        FirewallRuleBody {
            action: action.into(),
            protocol: proto.into(),
            port,
            source: Some(source.into()),
            direction: Some("in".into()),
            target: None,
            allow_lockout: false,
            dry_run: false,
        }
    }

    #[test]
    fn firewall_rule_validation() {
        assert_eq!(
            build_rule_args(&body("add", "tcp", 8080, "")).unwrap(),
            vec!["-A", "INPUT", "-p", "tcp", "--dport", "8080", "-j", "ACCEPT"]
        );
        assert!(build_rule_args(&body("add", "tcp", 8080, "10.0.0.0/8"))
            .unwrap()
            .contains(&"10.0.0.0/8".to_string()));
        assert!(build_rule_args(&body("add", "sctp", 1, "")).is_err());
        assert!(build_rule_args(&body("add", "tcp", 0, "")).is_err());
        assert!(build_rule_args(&body("flush", "tcp", 80, "")).is_err());
        assert!(build_rule_args(&body("add", "tcp", 80, "not-an-ip")).is_err());
        assert!(build_rule_args(&body("add", "tcp", 80, "10.0.0.0/99")).is_err());
        // IPv6 CIDR bounds
        assert!(build_rule_args(&body("add", "tcp", 443, "2001:db8::/32")).is_ok());
        assert!(build_rule_args(&body("add", "tcp", 443, "2001:db8::/129")).is_err());
        // SSH lockout guard only triggers on the unrestricted delete
        assert!(build_rule_args(&body("delete", "tcp", 22, "")).is_err());
        assert!(build_rule_args(&body("delete", "tcp", 22, "192.168.1.0/24")).is_ok());
        assert!(build_rule_args(&body("add", "tcp", 22, "")).is_ok());
        // DROP/REJECT validation & lockout guards
        let mut drop_ssh = body("add", "tcp", 22, "");
        drop_ssh.target = Some("DROP".into());
        assert!(build_rule_args(&drop_ssh).is_err());
        drop_ssh.source = Some("203.0.113.5".into());
        assert_eq!(
            build_rule_args(&drop_ssh)
                .unwrap()
                .last()
                .map(|s| s.as_str()),
            Some("DROP")
        );
        let mut drop_panel = body("add", "tcp", 18080, "");
        drop_panel.target = Some("REJECT".into());
        assert!(build_rule_args(&drop_panel).is_err());
        drop_panel.allow_lockout = true;
        assert!(build_rule_args(&drop_panel).is_ok());
        let mut bad_target = body("add", "tcp", 80, "");
        bad_target.target = Some("MASQUERADE".into());
        assert!(build_rule_args(&bad_target).is_err());
    }
}
