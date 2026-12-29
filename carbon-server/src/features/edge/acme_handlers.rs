//! ACME account, issuance, renewal, revocation handlers and background renewer.
//! Extracted from `edge/acme.rs`.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use std::fs;

use super::acme::{
    account_key_path, issue_certificate, load_account, save_account, IssueBody, SaveAccountBody,
    STAGING_DIRECTORY,
};
use super::acme_proto::{
    acme_directory_url, acme_post, b64url, ensure_account_key, find_or_register_account, rsa_jwk,
};
use crate::core::time::now_secs;

pub async fn get_acme_account() -> Json<serde_json::Value> {
    let acct = load_account();
    let has_key = account_key_path().exists();
    Json(serde_json::json!({
        "configured": !acct.email.is_empty(),
        "email": acct.email,
        "directory": acct.directory,
        "account_url": acct.account_url,
        "has_key": has_key,
        "created_epoch": acct.created_epoch,
    }))
}

pub async fn save_acme_account(Json(body): Json<SaveAccountBody>) -> impl IntoResponse {
    let email = body.email.trim().to_string();
    if email.is_empty() || !email.contains('@') {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"a valid email is required"})),
        )
            .into_response();
    }
    let dir = acme_directory_url(body.staging);
    let mut acct = load_account();
    acct.email = email;
    acct.directory = dir;
    acct.account_url = None; // force re-register when changed
    acct.created_epoch = now_secs();
    if let Err(e) = save_account(&acct) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":e})),
        )
            .into_response();
    }
    let _ = ensure_account_key();
    crate::features::observability::activity::record("certs", "updated ACME account email", "ok");
    (
        StatusCode::OK,
        Json(serde_json::json!({"ok":true,"email":acct.email,"directory":acct.directory})),
    )
        .into_response()
}

pub async fn issue_acme(Json(body): Json<IssueBody>) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || issue_certificate(body))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => {
            crate::features::observability::activity::record(
                "certs",
                &format!("ACME issue failed: {e}"),
                "error",
            );
            let client_err = e.contains("required")
                || e.contains("invalid")
                || e.contains("must be")
                || e.contains("set an ACME account email")
                || e.contains("no ") && e.contains("offered");
            let code = if client_err {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::BAD_GATEWAY
            };
            (code, Json(serde_json::json!({"ok":false,"error":e}))).into_response()
        }
    }
}

// ---------- renewal ----------

#[derive(Deserialize)]
pub struct RenewBody {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub force: bool,
}

/// Renew ACME-issued certificates. With `only_id` the matching cert is
/// renewed regardless of expiry; without it only certs expiring within 30
/// days are renewed (unless `force`).
pub fn renew_due_certs(
    only_id: Option<&str>,
    force: bool,
) -> Result<Vec<serde_json::Value>, String> {
    let account = load_account();
    let entries: Vec<crate::features::edge::certs::CertEntry> = fs::read_to_string(
        crate::platform::paths::config_dir()
            .join("certs")
            .join("index.json"),
    )
    .ok()
    .and_then(|s| serde_json::from_str(&s).ok())
    .unwrap_or_default();
    let now = now_secs();
    let mut targets: Vec<crate::features::edge::certs::CertEntry> = Vec::new();
    if let Some(id) = only_id {
        let Some(entry) = entries.iter().find(|e| e.id == id) else {
            return Err("certificate not found".into());
        };
        if !entry.acme || entry.domains.is_empty() {
            return Err("certificate was not issued by ACME (no domains recorded)".into());
        }
        targets.push(entry.clone());
    } else {
        for e in entries.iter().filter(|e| e.acme && !e.domains.is_empty()) {
            if force || e.expiry_epoch <= now + 30 * 86400 {
                targets.push(e.clone());
            }
        }
    }
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    if account.email.is_empty() {
        return Err("ACME account email not configured".into());
    }
    let staging = account.directory == STAGING_DIRECTORY;
    let mut results = Vec::new();
    for entry in targets {
        let challenge = if !entry.challenge.is_empty() {
            entry.challenge.clone()
        } else if crate::features::edge::tunnel::load_cf_config().is_some() {
            "dns-01".to_string()
        } else {
            "http-01".to_string()
        };
        let res = issue_certificate(IssueBody {
            domains: entry.domains.clone(),
            challenge,
            site_id: None,
            staging,
        });
        match res {
            Ok(v) => {
                // Remove the superseded cert files + index row after the new
                // cert has been stored and applied to its site.
                if let Some(new_id) = v.pointer("/cert/id").and_then(|x| x.as_str()) {
                    if new_id != entry.id {
                        let _ = crate::features::edge::certs::remove_cert_entry(&entry.id);
                    }
                }
                crate::features::observability::activity::record(
                    "certs",
                    &format!("renewed ACME cert for {}", entry.domains.join(",")),
                    "ok",
                );
                results.push(serde_json::json!({
                    "old_id": entry.id,
                    "ok": true,
                    "cert": v.get("cert"),
                    "applied": v.get("applied"),
                }));
            }
            Err(e) => {
                crate::features::observability::activity::record(
                    "certs",
                    &format!("ACME renewal failed for {}: {e}", entry.domains.join(",")),
                    "error",
                );
                results.push(serde_json::json!({ "old_id": entry.id, "ok": false, "error": e }));
            }
        }
    }
    Ok(results)
}

pub async fn renew_acme(Json(body): Json<RenewBody>) -> impl IntoResponse {
    let only = body.id.clone();
    let force = body.force || only.is_some();
    let res = tokio::task::spawn_blocking(move || renew_due_certs(only.as_deref(), force))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(results) => {
            let renewed = results
                .iter()
                .filter(|r| r.get("ok").and_then(|v| v.as_bool()) == Some(true))
                .count();
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "renewed": renewed, "results": results })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct RevokeBody {
    pub id: String,
    #[serde(default)]
    pub reason: u8,
}

/// Revokes an ACME-issued certificate by ID (`WEB-U08`) via RFC 8555 `revokeCert`.
pub async fn revoke_acme(Json(body): Json<RevokeBody>) -> impl IntoResponse {
    let id = body.id.trim().to_string();
    let reason = body.reason;
    let res = tokio::task::spawn_blocking(move || {
        let entries: Vec<crate::features::edge::certs::CertEntry> = fs::read_to_string(
            crate::platform::paths::config_dir()
                .join("certs")
                .join("index.json"),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
        let entry = entries
            .iter()
            .find(|m| m.id == id && m.acme)
            .ok_or_else(|| format!("no ACME-managed certificate found for id '{id}'"))?;
        let acct = load_account();
        if acct.email.is_empty() {
            return Err("ACME account email not configured".to_string());
        }
        let staging = acct.directory == STAGING_DIRECTORY;
        let key_path = ensure_account_key()?;
        let jwk = rsa_jwk(&key_path)?;
        let (_acct, dir, kid, mut nonce) =
            find_or_register_account(&key_path, &acct.email, staging)?;
        let revoke_url = dir
            .get("revokeCert")
            .and_then(|v| v.as_str())
            .ok_or("ACME directory missing revokeCert URL")?
            .to_string();
        let cert_path = crate::platform::paths::config_dir()
            .join("certs")
            .join(format!("{}.crt", entry.id));
        if !cert_path.exists() {
            return Err(format!(
                "certificate file not found: {}",
                cert_path.display()
            ));
        }
        let cert_out = std::process::Command::new("openssl")
            .args([
                "x509",
                "-in",
                cert_path.to_string_lossy().as_ref(),
                "-outform",
                "DER",
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !cert_out.status.success() {
            return Err(String::from_utf8_lossy(&cert_out.stderr).trim().to_string());
        }
        let payload = serde_json::json!({
            "certificate": b64url(&cert_out.stdout),
            "reason": reason,
        });
        let resp = acme_post(
            &key_path,
            &jwk,
            Some(&kid),
            &revoke_url,
            &mut nonce,
            Some(&payload),
        )?;
        if resp.status >= 200 && resp.status < 300 {
            crate::features::observability::activity::record(
                "certs",
                &format!("revoked ACME cert {id}"),
                "ok",
            );
            Ok(())
        } else {
            Err(format!(
                "ACME revoke failed (HTTP {}): {}",
                resp.status, resp.body
            ))
        }
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "revoked": true })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// Background auto-renewer: checks every 12h (override with
/// CARBON_ACME_RENEW_INTERVAL_SECS) and renews ACME certs within 30 days of
/// expiry, then applies the new material to the matching site.
pub fn spawn_renewer() {
    tokio::spawn(async {
        let interval = std::env::var("CARBON_ACME_RENEW_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(12 * 3600);
        let initial = interval.min(300);
        tokio::time::sleep(std::time::Duration::from_secs(initial)).await;
        loop {
            let res = tokio::task::spawn_blocking(|| renew_due_certs(None, false))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            if let Ok(results) = res {
                if !results.is_empty() {
                    let ok = results
                        .iter()
                        .filter(|r| r.get("ok").and_then(|v| v.as_bool()) == Some(true))
                        .count();
                    let state = if ok == results.len() { "ok" } else { "error" };
                    crate::features::observability::activity::record(
                        "certs",
                        &format!("ACME auto-renew: {ok}/{} succeeded", results.len()),
                        state,
                    );
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
        }
    });
}
