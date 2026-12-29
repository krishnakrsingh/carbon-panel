//! Safe SSH hardening drop-in manager (`SEC-06`):
//! writes `/etc/ssh/sshd_config.d/99-carbon.conf`, refuses disabling password
//! auth if zero `authorized_keys` exist (lockout guard), validates with
//! `sshd -t`, and rolls back automatically on failure.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Serialize, Deserialize)]
pub struct SshHardeningConfig {
    pub password_auth: bool,
    pub permit_root_login: String, // "no" | "prohibit-password" | "yes"
    pub port: u16,
    pub max_auth_tries: u8,
    #[serde(default)]
    pub allow_users: Vec<String>,
}

impl Default for SshHardeningConfig {
    fn default() -> Self {
        Self {
            password_auth: true,
            permit_root_login: "prohibit-password".to_string(),
            port: 22,
            max_auth_tries: 4,
            allow_users: Vec::new(),
        }
    }
}

pub struct SshSummary {
    pub password_auth_disabled: bool,
}

fn dropin_path() -> PathBuf {
    PathBuf::from("/etc/ssh/sshd_config.d/99-carbon.conf")
}

pub fn read_effective_summary() -> SshSummary {
    let text = fs::read_to_string(dropin_path()).unwrap_or_default();
    let disabled = text
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case("PasswordAuthentication no"));
    SshSummary {
        password_auth_disabled: disabled,
    }
}

pub fn render_dropin(cfg: &SshHardeningConfig) -> Result<String, String> {
    if cfg.port == 0 {
        return Err("SSH port must be 1-65535".to_string());
    }
    let root = cfg.permit_root_login.trim().to_ascii_lowercase();
    if !matches!(root.as_str(), "no" | "prohibit-password" | "yes") {
        return Err("permit_root_login must be no, prohibit-password, or yes".to_string());
    }
    let tries = cfg.max_auth_tries.clamp(1, 10);
    let mut out = String::from("# Managed by Carbon Panel SSH Hardening\n");
    out.push_str(&format!("Port {}\n", cfg.port));
    out.push_str(&format!(
        "PasswordAuthentication {}\n",
        if cfg.password_auth { "yes" } else { "no" }
    ));
    out.push_str(&format!("PermitRootLogin {root}\n"));
    out.push_str(&format!("MaxAuthTries {tries}\n"));
    let users: Vec<String> = cfg
        .allow_users
        .iter()
        .map(|u| u.trim().to_string())
        .filter(|u| {
            !u.is_empty()
                && u.len() <= 32
                && u.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        })
        .collect();
    if !users.is_empty() {
        out.push_str(&format!("AllowUsers {}\n", users.join(" ")));
    }
    Ok(out)
}

fn authorized_keys_count() -> usize {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    let path = PathBuf::from(home).join(".ssh/authorized_keys");
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .count()
}

pub async fn get_ssh_hardening() -> impl IntoResponse {
    let current = fs::read_to_string(dropin_path()).unwrap_or_default();
    let keys = authorized_keys_count();
    Json(serde_json::json!({
        "dropin_path": dropin_path().to_string_lossy(),
        "content": current,
        "authorized_keys_count": keys,
        "password_auth_disabled": read_effective_summary().password_auth_disabled,
    }))
}

pub async fn apply_ssh_hardening(Json(cfg): Json<SshHardeningConfig>) -> impl IntoResponse {
    let keys = authorized_keys_count();
    if !cfg.password_auth && keys == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Refusing to disable SSH password auth: 0 authorized_keys found (lockout guard). Add an SSH public key first."
            })),
        )
            .into_response();
    }
    let rendered = match render_dropin(&cfg) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };
    let path = dropin_path();
    let prev = fs::read_to_string(&path).ok();
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    if let Err(e) = crate::platform::paths::atomic_write(&path, &rendered) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    if let Ok((ok, _, stderr)) =
        crate::core::exec::run_bounded("sshd", &["-t".to_string()], 15).await
    {
        if !ok {
            match prev {
                Some(p) => {
                    let _ = crate::platform::paths::atomic_write(&path, p);
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
            return crate::core::error::CarbonError::bad_request(format!(
                "sshd -t failed (rolled back): {}",
                stderr.trim()
            ))
            .into_response();
        }
        let reloaded = crate::core::exec::run_bounded(
            "systemctl",
            &["reload".to_string(), "ssh".to_string()],
            15,
        )
        .await
        .map(|(ok, _, _)| ok)
        .unwrap_or(false);
        if !reloaded {
            let _ = crate::core::exec::run_bounded(
                "systemctl",
                &["reload".to_string(), "sshd".to_string()],
                15,
            )
            .await;
        }
    }
    crate::features::observability::activity::record(
        "security.ssh",
        &format!(
            "updated SSH hardening (password_auth={}, port={})",
            cfg.password_auth, cfg.port
        ),
        "ok",
    );
    Json(serde_json::json!({ "status": "applied", "content": rendered })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_dropin_validates_and_sanitizes() {
        let cfg = SshHardeningConfig {
            password_auth: false,
            permit_root_login: "no".into(),
            port: 2222,
            max_auth_tries: 3,
            allow_users: vec!["deploy".into(), "bad;user".into()],
        };
        let out = render_dropin(&cfg).unwrap();
        assert!(out.contains("PasswordAuthentication no"));
        assert!(out.contains("Port 2222"));
        assert!(out.contains("AllowUsers deploy"));
        assert!(!out.contains("bad;user"));
    }
}
