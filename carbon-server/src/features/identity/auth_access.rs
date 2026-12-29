//! IP/CIDR allowlist, session revocation, and TOTP management handlers.
//! Extracted from `identity/auth.rs`.

use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, Request, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;

use super::auth::{
    build_cookie, constant_time_eq, random_hex, request_is_secure, save_config, verify_password,
    ActiveSession, AuthState, PanelConfig, SESSION_TTL_SECS,
};
use crate::core::time::now_secs;

// ---------- Panel access guardrails (SEC-04) ----------

/// True if `peer` matches any allowlist entry (exact IP or CIDR range).
pub fn ip_allowed(peer: std::net::IpAddr, allowlist: &[String]) -> bool {
    allowlist.iter().any(|entry| ip_matches(peer, entry.trim()))
}

fn ip_matches(peer: std::net::IpAddr, entry: &str) -> bool {
    match entry.split_once('/') {
        None => entry
            .parse::<std::net::IpAddr>()
            .map(|ip| ip == peer)
            .unwrap_or(false),
        Some((network, prefix)) => {
            let Ok(prefix_len): Result<u32, _> = prefix.parse() else {
                return false;
            };
            match (peer, network.parse::<std::net::IpAddr>()) {
                (std::net::IpAddr::V4(peer4), Ok(std::net::IpAddr::V4(net4))) => {
                    if prefix_len > 32 {
                        return false;
                    }
                    if prefix_len == 0 {
                        return true;
                    }
                    let mask = u32::MAX << (32 - prefix_len);
                    u32::from(peer4) & mask == u32::from(net4) & mask
                }
                (std::net::IpAddr::V6(peer6), Ok(std::net::IpAddr::V6(net6))) => {
                    if prefix_len > 128 {
                        return false;
                    }
                    if prefix_len == 0 {
                        return true;
                    }
                    let mask = u128::MAX << (128 - prefix_len);
                    u128::from(peer6) & mask == u128::from(net6) & mask
                }
                _ => false,
            }
        }
    }
}

pub(super) fn valid_access_entry(entry: &str) -> bool {
    let e = entry.trim();
    if e.is_empty() || e.len() > 64 {
        return false;
    }
    match e.split_once('/') {
        None => e.parse::<std::net::IpAddr>().is_ok(),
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

pub async fn get_access(State(auth): State<AuthState>, req: Request<Body>) -> impl IntoResponse {
    let cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let peer_ip = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|p| p.0.ip().to_string());
    Json(serde_json::json!({
        "bind": cfg.bind,
        "ip_allowlist": cfg.ip_allowlist,
        "peer_ip": peer_ip,
        "secret_path": cfg.secret_path,
    }))
}

#[derive(Deserialize)]
pub struct AccessBody {
    pub ip_allowlist: Vec<String>,
    #[serde(default)]
    pub bind: Option<String>,
    #[serde(default)]
    pub secret_path: Option<String>,
}

pub async fn save_access(
    State(auth): State<AuthState>,
    Json(body): Json<AccessBody>,
) -> impl IntoResponse {
    let entries: Vec<String> = body
        .ip_allowlist
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(bad) = entries.iter().find(|e| !valid_access_entry(e)) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": format!("invalid allowlist entry: {bad}") })),
        )
            .into_response();
    }
    let mut cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut restart_required = false;
    // Clear any legacy secret_path persisted by older builds (never enforced).
    cfg.secret_path = None;
    if let Some(bind) = body
        .bind
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
    {
        if bind.parse::<std::net::SocketAddr>().is_err() {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("invalid bind address: {bind}") })),
            )
                .into_response();
        }
        if bind != cfg.bind {
            cfg.bind = bind.to_string();
            restart_required = true;
        }
    }
    if let Some(sp) = body.secret_path {
        let trimmed = sp.trim().trim_matches('/');
        if trimmed.is_empty() {
            cfg.secret_path = None;
        } else {
            // The secret-entrance setting was stored but never enforced by
            // any middleware — a fake security control is worse than none.
            // Removed: use the IP allowlist above or Cloudflare Access on
            // the tunnel for entrance control.
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "secret entrance path is not supported; restrict access with the IP allowlist or Cloudflare Access instead" })),
            )
                .into_response();
        }
    }
    cfg.ip_allowlist = entries;
    match persist_and_store(&auth, &cfg) {
        Ok(()) => {
            crate::features::observability::activity::record(
                "auth.access",
                &format!("allowlist updated ({} entries)", cfg.ip_allowlist.len()),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "ok", "restart_required": restart_required })),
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

// ---------- Two-factor authentication (TOTP) ----------
//
// Management endpoints below are session-authenticated operator routes only.
// They are deliberately NOT exposed over MCP: agents must never enrol,
// disable, or read the operator's second factor.

/// True if `code` is a currently valid TOTP code for the config's secret.
/// Replay-safe second-factor check: returns the matched TOTP step (to be
/// persisted as `totp_last_used_step`) or `None` for invalid/replayed codes.
pub(super) fn verify_second_factor_fresh(cfg: &PanelConfig, code: &str, now: u64) -> Option<u64> {
    cfg.totp_secret.as_deref().and_then(|s| {
        crate::features::identity::totp::verify_code_fresh(s, code, now, cfg.totp_last_used_step)
    })
}

/// If `code` matches a stored recovery-code hash, remove it (single-use).
/// Caller must persist the config afterwards.
pub(super) fn consume_recovery(cfg: &mut PanelConfig, code: &str) -> bool {
    let hash = crate::features::identity::totp::hash_recovery(code);
    match cfg
        .totp_recovery_hashes
        .iter()
        .position(|h| constant_time_eq(h.as_bytes(), hash.as_bytes()))
    {
        Some(pos) => {
            cfg.totp_recovery_hashes.remove(pos);
            true
        }
        None => false,
    }
}

fn persist_and_store(auth: &AuthState, cfg: &PanelConfig) -> Result<(), String> {
    save_config(cfg)?;
    *auth.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg.clone();
    Ok(())
}

fn session_cookie(auth: &AuthState, username: &str, secure: bool) -> String {
    let exp = now_secs() + SESSION_TTL_SECS;
    let token = auth.sign_token(username, exp);
    build_cookie(&token, SESSION_TTL_SECS, secure)
}

pub async fn list_sessions(State(auth): State<AuthState>) -> impl IntoResponse {
    let now = now_secs();
    let mut map = auth
        .active_sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.retain(|_, v| v.exp >= now);
    let mut list: Vec<ActiveSession> = map.values().cloned().collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.last_seen_epoch));
    Json(serde_json::json!({ "sessions": list }))
}

pub async fn revoke_session_by_id(
    State(auth): State<AuthState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> impl IntoResponse {
    let removed = {
        let mut map = auth
            .active_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let key = map.iter().find(|(_, v)| v.id == id).map(|(k, _)| k.clone());
        key.and_then(|k| map.remove(&k).map(|v| (k, v.exp)))
    };
    let Some((full_key, exp)) = removed else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "session not found" })),
        )
            .into_response();
    };
    auth.revoked_sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(full_key, exp);
    crate::features::observability::activity::record(
        "auth.session",
        &format!("revoked session {id}"),
        "ok",
    );
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}

pub async fn totp_status(State(auth): State<AuthState>) -> impl IntoResponse {
    let cfg = auth.config.lock().unwrap_or_else(|e| e.into_inner());
    Json(serde_json::json!({
        "enabled": cfg.totp_secret.is_some(),
        "pending": cfg.totp_pending_secret.is_some(),
        "recovery_codes_remaining": cfg.totp_recovery_hashes.len(),
    }))
}

pub async fn totp_setup(State(auth): State<AuthState>) -> impl IntoResponse {
    let mut cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if cfg.totp_secret.is_some() {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "2FA is already enabled; disable it first to re-enrol" })),
        )
            .into_response();
    }
    let secret = crate::features::identity::totp::generate_secret();
    cfg.totp_pending_secret = Some(secret.clone());
    match persist_and_store(&auth, &cfg) {
        Ok(()) => {}
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    }
    crate::features::observability::activity::record("auth.totp_setup", &cfg.username, "ok");
    let uri = crate::features::identity::totp::otpauth_uri("Carbon Panel", &cfg.username, &secret);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "secret": secret, "otpauth_uri": uri })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct TotpEnableRequest {
    pub code: String,
}

pub async fn totp_enable(
    State(auth): State<AuthState>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<TotpEnableRequest>,
) -> impl IntoResponse {
    let mut cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(pending) = cfg.totp_pending_secret.clone() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "no pending 2FA enrolment; run setup first" })),
        )
            .into_response();
    };
    let matched_step =
        crate::features::identity::totp::verify_code_fresh(&pending, &body.code, now_secs(), None);
    let Some(matched_step) = matched_step else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "invalid code; check your authenticator and try again" })),
        )
            .into_response();
    };
    let codes: Vec<String> = (0..8)
        .map(|_| crate::features::identity::totp::generate_recovery_code())
        .collect();
    cfg.totp_recovery_hashes = codes
        .iter()
        .map(|c| crate::features::identity::totp::hash_recovery(c))
        .collect();
    cfg.totp_secret = Some(pending);
    cfg.totp_pending_secret = None;
    cfg.totp_last_used_step = Some(matched_step);
    // Rotating the session secret signs out every other existing session.
    cfg.session_secret = random_hex(32);
    let username = cfg.username.clone();
    if let Err(e) = persist_and_store(&auth, &cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::features::observability::activity::record("auth.totp_enabled", &username, "ok");
    let cookie = session_cookie(
        &auth,
        &username,
        request_is_secure(&headers, Some(addr.ip())),
    );
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok", "recovery_codes": codes })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct TotpDisableRequest {
    pub password: String,
    #[serde(default)]
    pub code: Option<String>,
}

pub async fn totp_disable(
    State(auth): State<AuthState>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<TotpDisableRequest>,
) -> impl IntoResponse {
    let mut cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if !verify_password(&cfg.password_hash, &body.password) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "current password is incorrect" })),
        )
            .into_response();
    }
    if cfg.totp_secret.is_some() {
        let code = body.code.as_deref().unwrap_or("");
        let totp_ok = verify_second_factor_fresh(&cfg, code, now_secs()).is_some();
        let recovery_ok = !totp_ok && consume_recovery(&mut cfg, code);
        if !totp_ok && !recovery_ok {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "invalid authentication code" })),
            )
                .into_response();
        }
    }
    cfg.totp_secret = None;
    cfg.totp_pending_secret = None;
    cfg.totp_last_used_step = None;
    cfg.totp_recovery_hashes.clear();
    cfg.session_secret = random_hex(32);
    let username = cfg.username.clone();
    if let Err(e) = persist_and_store(&auth, &cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::features::observability::activity::record("auth.totp_disabled", &username, "ok");
    let cookie = session_cookie(
        &auth,
        &username,
        request_is_secure(&headers, Some(addr.ip())),
    );
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok" })),
    )
        .into_response()
}
