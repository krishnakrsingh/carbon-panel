//! Fail2ban manager + persistent Carbon Panel IP ban list (`SEC-05`).

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, path::PathBuf, process::Command};

#[derive(Clone, Serialize, Deserialize)]
pub struct BannedIp {
    pub ip: String,
    pub reason: String,
    pub source: String, // "panel" | "waf" | "fail2ban"
    pub created_epoch: u64,
    pub expires_epoch: Option<u64>,
}

fn bans_path() -> PathBuf {
    crate::platform::paths::config_file("banned-ips.json")
}

use crate::core::time::now_secs;

pub fn load_bans() -> Vec<BannedIp> {
    let now = now_secs();
    let mut list: Vec<BannedIp> =
        crate::store::state_db::load("banned-ips", &bans_path()).unwrap_or_default();
    list.retain(|b| b.expires_epoch.map(|e| e > now).unwrap_or(true));
    list
}

fn save_bans(list: &[BannedIp]) -> Result<(), String> {
    let path = bans_path();
    crate::platform::paths::with_file_lock(&path, || {
        crate::store::state_db::save("banned-ips", &path, &list.to_vec())
    })
}

pub fn is_ip_banned(ip: &str) -> bool {
    load_bans().iter().any(|b| b.ip == ip)
}

pub fn add_persistent_ban(
    ip: &str,
    reason: &str,
    source: &str,
    ttl_secs: Option<u64>,
) -> Result<(), String> {
    if ip.parse::<IpAddr>().is_err() {
        return Err("invalid IP address".to_string());
    }
    let mut list = load_bans();
    list.retain(|b| b.ip != ip);
    let now = now_secs();
    list.push(BannedIp {
        ip: ip.to_string(),
        reason: reason.to_string(),
        source: source.to_string(),
        created_epoch: now,
        expires_epoch: ttl_secs.map(|d| now.saturating_add(d)),
    });
    save_bans(&list)
}

pub fn valid_jail_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn list_jails() -> (bool, Vec<serde_json::Value>) {
    let Ok(out) = Command::new("fail2ban-client").arg("status").output() else {
        return (false, Vec::new());
    };
    if !out.status.success() {
        return (false, Vec::new());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let jails_line = text
        .lines()
        .find(|l| l.contains("Jail list:"))
        .unwrap_or("");
    let names: Vec<String> = jails_line
        .split_once(':')
        .map(|(_, rhs)| {
            rhs.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let mut jails = Vec::new();
    for j in names {
        if !valid_jail_name(&j) {
            continue;
        }
        let detail = Command::new("fail2ban-client")
            .args(["status", &j])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let banned: Vec<String> = detail
            .lines()
            .find(|l| l.contains("Banned IP list:"))
            .and_then(|l| l.split_once(':'))
            .map(|(_, rhs)| rhs.split_whitespace().map(|s| s.to_string()).collect())
            .unwrap_or_default();
        jails.push(serde_json::json!({
            "name": j,
            "banned_count": banned.len(),
            "banned_ips": banned,
        }));
    }
    (true, jails)
}

pub async fn get_status() -> impl IntoResponse {
    let (installed, jails) = tokio::task::spawn_blocking(list_jails)
        .await
        .unwrap_or((false, Vec::new()));
    let panel_bans = load_bans();
    Json(serde_json::json!({
        "fail2ban_available": installed,
        "jails": jails,
        "panel_bans": panel_bans,
    }))
}

#[derive(Deserialize)]
pub struct BanBody {
    pub ip: String,
    #[serde(default)]
    pub jail: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub ttl_hours: Option<u64>,
}

pub async fn ban_ip(Json(body): Json<BanBody>) -> impl IntoResponse {
    let ip = body.ip.trim().to_string();
    if ip.parse::<IpAddr>().is_err() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid IP address" })),
        )
            .into_response();
    }
    let ttl = body.ttl_hours.filter(|&h| h > 0).map(|h| h * 3600);
    let reason = body
        .reason
        .as_deref()
        .unwrap_or("manual operator ban")
        .trim()
        .to_string();
    if let Err(e) = add_persistent_ban(&ip, &reason, "panel", ttl) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    let mut f2b_note = "panel ban recorded".to_string();
    if let Some(jail) = body.jail.as_deref().filter(|j| valid_jail_name(j)) {
        if let Ok((true, _, _)) = crate::core::exec::run_bounded(
            "fail2ban-client",
            &[
                "set".to_string(),
                jail.to_string(),
                "banip".to_string(),
                ip.clone(),
            ],
            15,
        )
        .await
        {
            f2b_note = format!("banned in fail2ban jail '{jail}' and panel");
        }
    }
    crate::features::observability::activity::record(
        "security.ban",
        &format!("banned IP {ip} ({f2b_note})"),
        "ok",
    );
    Json(serde_json::json!({ "status": "banned", "ip": ip, "note": f2b_note })).into_response()
}

pub async fn unban_ip(AxumPath(ip): AxumPath<String>) -> impl IntoResponse {
    if ip.parse::<IpAddr>().is_err() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid IP address" })),
        )
            .into_response();
    }
    let mut list = load_bans();
    list.retain(|b| b.ip != ip);
    let _ = save_bans(&list);
    // Best-effort unban across active fail2ban jails
    let (_, jails) = tokio::task::spawn_blocking(list_jails)
        .await
        .unwrap_or((false, Vec::new()));
    for j in jails {
        if let Some(name) = j.get("name").and_then(|v| v.as_str()) {
            let _ = Command::new("fail2ban-client")
                .args(["set", name, "unbanip", &ip])
                .output();
        }
    }
    crate::features::observability::activity::record(
        "security.ban",
        &format!("unbanned IP {ip}"),
        "ok",
    );
    Json(serde_json::json!({ "status": "unbanned", "ip": ip })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jail_name_validation() {
        assert!(valid_jail_name("sshd"));
        assert!(valid_jail_name("nginx-limit-req"));
        assert!(!valid_jail_name(""));
        assert!(!valid_jail_name("sshd;id"));
        assert!(!valid_jail_name("../etc"));
    }
}
