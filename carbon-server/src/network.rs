use axum::Json;
use serde::Serialize;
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
    let out = tokio::task::spawn_blocking(|| {
        Command::new("ss").args(["-tulpnH"]).output()
    })
    .await;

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
            ports.push(ListeningPort { proto, state, local, port, process });
        }
    }
    ports.sort_by(|a, b| a.port.parse::<u32>().unwrap_or(99999).cmp(&b.port.parse::<u32>().unwrap_or(99999)));
    Json(ports)
}

pub async fn get_firewall() -> Json<serde_json::Value> {
    let out = tokio::task::spawn_blocking(|| {
        let status = Command::new("systemctl")
            .args(["is-active", "unoq-firewall"])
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

        let script = std::fs::read_to_string("/usr/local/sbin/unoq-firewall.sh").unwrap_or_default();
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
                if cols.len() < 2 { return None; }
                Some(serde_json::json!({
                    "name": cols[0],
                    "state": cols[1],
                    "addrs": if cols.len() > 2 { cols[2..].join(", ") } else { String::new() }
                }))
            })
            .collect();

        let mut networks = Vec::new();
        if let Ok(o) = Command::new("nmcli")
            .args(["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY,FREQ", "dev", "wifi", "list", "--rescan", "no"])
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
        networks.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| b.signal.parse::<u32>().unwrap_or(0).cmp(&a.signal.parse::<u32>().unwrap_or(0))));

        let arduino_cli = Command::new("/usr/bin/arduino-cli")
            .arg("version")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();

        let usb_out = Command::new("lsusb")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(|s| s.to_string()).collect::<Vec<_>>())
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
