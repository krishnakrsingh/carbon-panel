//! One-click host security audit & scored remediation (`SEC-07`) — free
//! equivalent of aaPanel Pro "Security Risk Detection".

use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Serialize;
use std::fs;

#[derive(Clone, Serialize)]
pub struct AuditFinding {
    pub id: &'static str,
    pub label: &'static str,
    pub severity: &'static str, // "ok" | "low" | "medium" | "high"
    pub points_deducted: u32,
    pub detail: String,
    pub remediation: &'static str,
    pub fixable: bool,
}

/// Pure score calculator starting from 100, clamped at 0.
pub fn compute_score(findings: &[AuditFinding]) -> u32 {
    let deducted: u32 = findings.iter().map(|f| f.points_deducted).sum();
    100u32.saturating_sub(deducted)
}

pub async fn run_audit(
    State(auth): State<crate::features::identity::auth::AuthState>,
) -> impl IntoResponse {
    let cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut findings = Vec::new();

    // 1. Panel 2FA
    if cfg.totp_secret.is_some() {
        findings.push(AuditFinding {
            id: "totp",
            label: "Panel 2FA (TOTP)",
            severity: "ok",
            points_deducted: 0,
            detail: "Two-factor authentication is enabled.".into(),
            remediation: "Keep recovery codes stored offline.",
            fixable: false,
        });
    } else {
        findings.push(AuditFinding {
            id: "totp",
            label: "Panel 2FA (TOTP)",
            severity: "high",
            points_deducted: 20,
            detail: "2FA is not enabled on the admin account.".into(),
            remediation: "Enable TOTP 2FA in Settings → Security.",
            fixable: false,
        });
    }

    // 2. Panel Bind Exposure
    let bind_all = cfg.bind.starts_with("0.0.0.0") || cfg.bind.starts_with("[::]");
    if bind_all {
        findings.push(AuditFinding {
            id: "bind",
            label: "Panel bind address",
            severity: "medium",
            points_deducted: 15,
            detail: format!("Panel bound to all interfaces ({}).", cfg.bind),
            remediation: "Bind to 127.0.0.1 and expose via Nginx HTTPS or Cloudflare Tunnel.",
            fixable: true,
        });
    } else {
        findings.push(AuditFinding {
            id: "bind",
            label: "Panel bind address",
            severity: "ok",
            points_deducted: 0,
            detail: format!("Panel bound privately ({}).", cfg.bind),
            remediation: "No change needed.",
            fixable: false,
        });
    }

    // 3. WAF Enabled
    let waf = crate::features::security::waf::load_config();
    if waf.enabled {
        findings.push(AuditFinding {
            id: "waf",
            label: "Nginx WAF & rate limits",
            severity: "ok",
            points_deducted: 0,
            detail: format!(
                "Active ({} req/s, {} blocked IPs).",
                waf.rate_limit_rps,
                waf.blocked_ips.len()
            ),
            remediation: "No change needed.",
            fixable: false,
        });
    } else {
        findings.push(AuditFinding {
            id: "waf",
            label: "Nginx WAF & rate limits",
            severity: "medium",
            points_deducted: 15,
            detail: "Native Nginx WAF is currently disabled.".into(),
            remediation: "Enable WAF rules in Security → WAF & Rate Limits.",
            fixable: true,
        });
    }

    // 4. SSH Password Auth
    let ssh_cfg = crate::features::security::ssh_hardening::read_effective_summary();
    if ssh_cfg.password_auth_disabled {
        findings.push(AuditFinding {
            id: "ssh_pw",
            label: "SSH password login",
            severity: "ok",
            points_deducted: 0,
            detail: "PasswordAuthentication disabled in Carbon drop-in.".into(),
            remediation: "No change needed.",
            fixable: false,
        });
    } else {
        findings.push(AuditFinding {
            id: "ssh_pw",
            label: "SSH password login",
            severity: "high",
            points_deducted: 20,
            detail: "SSH password authentication appears enabled.".into(),
            remediation: "Add an SSH key, then disable password auth in Security → SSH Hardening.",
            fixable: false,
        });
    }

    // 5. Config permissions (Unix)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ok = fs::metadata(crate::features::identity::auth::config_path())
            .map(|m| (m.permissions().mode() & 0o777) == 0o600)
            .unwrap_or(false);
        findings.push(if ok {
            AuditFinding {
                id: "config_perms",
                label: "Panel config permissions",
                severity: "ok",
                points_deducted: 0,
                detail: "config.json is 0600.".into(),
                remediation: "No change needed.",
                fixable: false,
            }
        } else {
            AuditFinding {
                id: "config_perms",
                label: "Panel config permissions",
                severity: "high",
                points_deducted: 15,
                detail: "config.json is not restricted to 0600.".into(),
                remediation: "Run chmod 600 on config.json.",
                fixable: true,
            }
        });
    }

    // 6. IP Allowlist
    if !cfg.ip_allowlist.is_empty() {
        findings.push(AuditFinding {
            id: "allowlist",
            label: "Panel IP allowlist",
            severity: "ok",
            points_deducted: 0,
            detail: format!("{} allowlist rule(s) active.", cfg.ip_allowlist.len()),
            remediation: "No change needed.",
            fixable: false,
        });
    } else {
        findings.push(AuditFinding {
            id: "allowlist",
            label: "Panel IP allowlist",
            severity: "low",
            points_deducted: 5,
            detail: "No IP/CIDR allowlist configured.".into(),
            remediation: "Optionally restrict panel access to VPN/office CIDRs in Settings.",
            fixable: false,
        });
    }

    let score = compute_score(&findings);
    let _ = fs::metadata(crate::platform::paths::config_dir());
    Json(serde_json::json!({
        "score": score,
        "grade": if score >= 90 { "A" } else if score >= 75 { "B" } else if score >= 55 { "C" } else { "D" },
        "findings": findings,
    }))
}

pub async fn apply_fix(
    AxumPath(id): AxumPath<String>,
    State(auth): State<crate::features::identity::auth::AuthState>,
) -> impl IntoResponse {
    match id.as_str() {
        "waf" => {
            let mut cfg = crate::features::security::waf::load_config();
            cfg.enabled = true;
            match crate::features::security::waf::save_config(&cfg) {
                Ok(_) => {
                    crate::features::observability::activity::record(
                        "security",
                        "auto-enabled Nginx WAF",
                        "ok",
                    );
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({ "ok": true, "message": "WAF enabled. Apply rules in WAF tab to reload Nginx." })),
                    )
                        .into_response()
                }
                Err(e) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response(),
            }
        }
        "bind" => {
            let mut cfg = auth
                .config
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let port = cfg.bind.rsplit(':').next().unwrap_or("18080");
            cfg.bind = format!("127.0.0.1:{port}");
            match crate::features::identity::auth::save_config(&cfg) {
                Ok(_) => {
                    *auth.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg.clone();
                    crate::features::observability::activity::record(
                        "security",
                        &format!("restricted bind to {}", cfg.bind),
                        "ok",
                    );
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({ "ok": true, "message": format!("Updated bind to {}. Restart Carbon service to take effect.", cfg.bind) })),
                    )
                        .into_response()
                }
                Err(e) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response(),
            }
        }
        "config_perms" => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let p = crate::features::identity::auth::config_path();
                match fs::set_permissions(&p, fs::Permissions::from_mode(0o600)) {
                    Ok(_) => (
                        StatusCode::OK,
                        Json(serde_json::json!({ "ok": true, "message": "Set config.json permissions to 0600." })),
                    )
                        .into_response(),
                    Err(e) => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": e.to_string() })),
                    )
                        .into_response(),
                }
            }
            #[cfg(not(unix))]
            {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "POSIX chmod 0600 only applies on Linux/Unix." })),
                )
                    .into_response()
            }
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "This finding requires manual remediation." })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_score_clamps_cleanly() {
        let f = vec![
            AuditFinding {
                id: "a",
                label: "A",
                severity: "high",
                points_deducted: 20,
                detail: String::new(),
                remediation: "",
                fixable: false,
            },
            AuditFinding {
                id: "b",
                label: "B",
                severity: "medium",
                points_deducted: 15,
                detail: String::new(),
                remediation: "",
                fixable: false,
            },
        ];
        assert_eq!(compute_score(&f), 65);
    }
}
