//! Private Mesh VPN helper (`SEC-U03` / `NET-05`): read-only detection and
//! guided connect/disconnect controls for Tailscale and WireGuard.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Serialize;
use std::process::Command;

#[derive(Clone, Serialize, Default)]
pub struct VpnPeer {
    pub name: String,
    pub ip: String,
    pub online: bool,
}

#[derive(Clone, Serialize, Default)]
pub struct TailscaleStatus {
    pub installed: bool,
    pub connected: bool,
    pub version: Option<String>,
    pub backend_state: String,
    pub ip: Option<String>,
    pub dns_name: Option<String>,
    pub auth_url: Option<String>,
    pub peers: Vec<VpnPeer>,
}

#[derive(Clone, Serialize, Default)]
pub struct WireGuardStatus {
    pub installed: bool,
    pub interfaces: Vec<String>,
    pub raw_summary: Option<String>,
}

pub fn parse_tailscale_status(raw: &str) -> TailscaleStatus {
    let mut st = TailscaleStatus {
        installed: true,
        ..Default::default()
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return st;
    };
    st.backend_state = v["BackendState"].as_str().unwrap_or("Unknown").to_string();
    st.connected = st.backend_state == "Running";
    st.version = v["Version"].as_str().map(str::to_string);
    st.auth_url = v["AuthURL"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(self_node) = v.get("Self") {
        st.dns_name = self_node["DNSName"]
            .as_str()
            .map(|s| s.trim_end_matches('.').to_string());
        st.ip = self_node["TailscaleIPs"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|x| x.as_str())
            .map(str::to_string);
    }
    if let Some(peers) = v["Peer"].as_object() {
        for peer in peers.values().take(32) {
            let name = peer["HostName"].as_str().unwrap_or("peer").to_string();
            let ip = peer["TailscaleIPs"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let online = peer["Online"].as_bool().unwrap_or(false);
            st.peers.push(VpnPeer { name, ip, online });
        }
    }
    st
}

fn collect_status() -> (TailscaleStatus, WireGuardStatus) {
    let ts = match Command::new("tailscale")
        .args(["status", "--json"])
        .output()
    {
        Ok(out) if !out.stdout.is_empty() => {
            parse_tailscale_status(&String::from_utf8_lossy(&out.stdout))
        }
        Ok(_) => TailscaleStatus {
            installed: true,
            backend_state: "Stopped".into(),
            ..Default::default()
        },
        Err(_) => TailscaleStatus::default(),
    };

    let wg = match Command::new("wg").args(["show", "interfaces"]).output() {
        Ok(out) => {
            let ifaces: Vec<String> = String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .map(str::to_string)
                .collect();
            let summary = if ifaces.is_empty() {
                None
            } else {
                Command::new("wg")
                    .arg("show")
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .filter(|s| !s.is_empty())
            };
            WireGuardStatus {
                installed: true,
                interfaces: ifaces,
                raw_summary: summary,
            }
        }
        Err(_) => WireGuardStatus::default(),
    };

    (ts, wg)
}

pub async fn get_status() -> impl IntoResponse {
    let (tailscale, wireguard) = tokio::task::spawn_blocking(collect_status)
        .await
        .unwrap_or_default();
    Json(serde_json::json!({
        "tailscale": tailscale,
        "wireguard": wireguard,
    }))
}

pub async fn tailscale_up() -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(|| {
        Command::new("tailscale")
            .args(["up", "--timeout=5s"])
            .output()
    })
    .await;
    match res {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            crate::features::observability::activity::record(
                "vpn",
                "tailscale up",
                if out.status.success() { "ok" } else { "err" },
            );
            (
                if out.status.success() {
                    StatusCode::OK
                } else {
                    StatusCode::BAD_REQUEST
                },
                Json(serde_json::json!({
                    "ok": out.status.success(),
                    "output": if stdout.is_empty() { stderr } else { stdout },
                })),
            )
        }
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "ok": false,
                "error": "tailscale binary not found on this host"
            })),
        ),
    }
}

pub async fn tailscale_down() -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(|| Command::new("tailscale").arg("down").output()).await;
    match res {
        Ok(Ok(out)) => {
            crate::features::observability::activity::record(
                "vpn",
                "tailscale down",
                if out.status.success() { "ok" } else { "err" },
            );
            (
                if out.status.success() {
                    StatusCode::OK
                } else {
                    StatusCode::BAD_REQUEST
                },
                Json(serde_json::json!({ "ok": out.status.success() })),
            )
        }
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "ok": false,
                "error": "tailscale binary not found on this host"
            })),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tailscale_status_extracts_ip_and_peers() {
        let sample = r#"{
            "BackendState": "Running",
            "Version": "1.78.0",
            "Self": { "DNSName": "vps.tailnet.ts.net.", "TailscaleIPs": ["100.64.0.10"] },
            "Peer": {
                "node1": { "HostName": "laptop", "TailscaleIPs": ["100.64.0.2"], "Online": true }
            }
        }"#;
        let st = parse_tailscale_status(sample);
        assert!(st.installed);
        assert!(st.connected);
        assert_eq!(st.ip.as_deref(), Some("100.64.0.10"));
        assert_eq!(st.dns_name.as_deref(), Some("vps.tailnet.ts.net"));
        assert_eq!(st.peers.len(), 1);
        assert_eq!(st.peers[0].name, "laptop");
        assert!(st.peers[0].online);
    }
}
