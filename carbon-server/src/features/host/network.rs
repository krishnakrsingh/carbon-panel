use axum::Json;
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
    let engine = crate::platform::distro::detect_firewall();
    let out = tokio::task::spawn_blocking(move || {
        let status = Command::new("systemctl")
            .args(["is-active", "carbon-firewall"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unknown".to_string());

        let (rules, note) = match engine {
            crate::platform::distro::FirewallEngine::Iptables => {
                match Command::new("iptables")
                    .args(["-L", "-n", "-v", "--line-numbers"])
                    .output()
                {
                    Ok(o) if o.status.success() => {
                        (String::from_utf8_lossy(&o.stdout).to_string(), String::new())
                    }
                    Ok(o) => {
                        let err = String::from_utf8_lossy(&o.stderr);
                        let note = if err.contains("Permission") || err.contains("root") {
                            "Run Carbon Panel as root (default systemd unit) to read iptables rules."
                        } else {
                            "iptables output unavailable."
                        };
                        (String::new(), note.to_string())
                    }
                    Err(_) => (String::new(), "iptables not found.".to_string()),
                }
            }
            crate::platform::distro::FirewallEngine::Nftables => {
                match Command::new("nft").args(["list", "table", "inet", "carbon_panel"]).output() {
                    Ok(o) if o.status.success() => {
                        (String::from_utf8_lossy(&o.stdout).to_string(), String::new())
                    }
                    Ok(o) => {
                        let err = String::from_utf8_lossy(&o.stderr).to_string();
                        let note = if err.contains("No such file") {
                            "No carbon_panel nftables table yet — add a rule to create it."
                        } else {
                            "nft output unavailable."
                        };
                        (String::new(), note.to_string())
                    }
                    Err(_) => (String::new(), "nft not found.".to_string()),
                }
            }
            crate::platform::distro::FirewallEngine::Ufw => {
                match Command::new("ufw").args(["status", "verbose"]).output() {
                    Ok(o) => (String::from_utf8_lossy(&o.stdout).to_string(), String::new()),
                    Err(_) => (String::new(), "ufw not found.".to_string()),
                }
            }
            crate::platform::distro::FirewallEngine::Firewalld => {
                match Command::new("firewall-cmd").args(["--list-all"]).output() {
                    Ok(o) if o.status.success() => {
                        (String::from_utf8_lossy(&o.stdout).to_string(), String::new())
                    }
                    Ok(o) => (
                        String::new(),
                        format!("firewall-cmd unavailable: {}", String::from_utf8_lossy(&o.stderr).trim()),
                    ),
                    Err(_) => (String::new(), "firewall-cmd not found.".to_string()),
                }
            }
            crate::platform::distro::FirewallEngine::None => (
                String::new(),
                "No supported firewall engine detected (iptables/nftables/ufw/firewalld).".to_string(),
            ),
        };

        let script =
            std::fs::read_to_string("/usr/local/sbin/unoq-firewall.sh").unwrap_or_default();
        (status, rules, note, script)
    })
    .await;

    match out {
        Ok((service_status, rules, note, script)) => Json(serde_json::json!({
            "service_status": service_status,
            "rules": rules,
            "note": note,
            "script": script,
            "engine": engine,
            "editable": engine != crate::platform::distro::FirewallEngine::None,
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

pub use super::firewall_rules::apply_firewall_rule;
#[cfg(test)]
use super::firewall_rules::{
    build_firewalld_commands, build_nft_add_commands, build_rule_args, build_ufw_args,
    parse_nft_handle, rule_spec,
};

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
    fn nft_ufw_firewalld_builders() {
        let spec = rule_spec(&FirewallRuleBody {
            action: "add".into(),
            protocol: "tcp".into(),
            port: 8443,
            source: Some("10.0.0.0/8".into()),
            direction: Some("in".into()),
            target: Some("DROP".into()),
            allow_lockout: false,
            dry_run: false,
        });
        let nft = build_nft_add_commands(&spec);
        assert_eq!(nft[0], vec!["nft", "add", "table", "inet", "carbon_panel"]);
        assert!(nft[1].iter().any(|a| a.contains("hook input")));
        assert_eq!(
            nft[2],
            vec![
                "nft",
                "add",
                "rule",
                "inet",
                "carbon_panel",
                "input",
                "ip saddr 10.0.0.0/8 tcp dport 8443 drop"
            ]
        );
        let ufw = build_ufw_args(&spec);
        assert_eq!(
            ufw,
            vec![
                "deny",
                "from",
                "10.0.0.0/8",
                "to",
                "any",
                "port",
                "8443",
                "proto",
                "tcp"
            ]
        );
        let fwd = build_firewalld_commands(&spec);
        assert!(fwd[0]
            .iter()
            .any(|a| a == "--add-rich-rule=rule family=\"ipv4\" source address=\"10.0.0.0/8\" port port=\"8443\" protocol=\"tcp\" drop"));
        assert_eq!(fwd[1], vec!["firewall-cmd", "--reload"]);

        // ufw simple form + delete prefix
        let simple = rule_spec(&FirewallRuleBody {
            action: "delete".into(),
            protocol: "tcp".into(),
            port: 80,
            source: None,
            direction: None,
            target: None,
            allow_lockout: false,
            dry_run: false,
        });
        assert_eq!(build_ufw_args(&simple), vec!["delete", "allow", "80/tcp"]);
        // firewalld simple port form
        let fwd2 = build_firewalld_commands(&simple);
        assert!(fwd2[0].iter().any(|a| a == "--remove-port=80/tcp"));
    }

    #[test]
    fn parse_nft_handle_finds_matching_rule() {
        let listing = "table inet carbon_panel {\n\tchain input { type filter hook input priority 0; policy accept; }\n\t\tip saddr 10.0.0.0/8 tcp dport 8443 drop # handle 7\n\t\ttcp dport 80 accept # handle 9\n\t}\n";
        assert_eq!(
            parse_nft_handle(listing, "tcp", 8443, "drop", "10.0.0.0/8"),
            Some(7)
        );
        assert_eq!(parse_nft_handle(listing, "tcp", 80, "accept", ""), Some(9));
        assert_eq!(parse_nft_handle(listing, "tcp", 443, "accept", ""), None);
        assert_eq!(parse_nft_handle(listing, "udp", 8443, "drop", ""), None);
        assert_eq!(parse_nft_handle(listing, "tcp", 8443, "accept", ""), None);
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
