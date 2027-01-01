//! Setup, login, logout, session identity, and password-change handlers.
//! Extracted from `identity/auth.rs`.

use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, Request, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use std::fs;

use super::auth::{
    build_cookie, client_rate_key, config_path, default_config, extract_cookie, hash_password,
    random_hex, request_is_secure, save_config, validate_password, verify_password, AuthState,
    ChangePasswordRequest, ExposureMode, LoginRequest, PanelConfig, SESSION_TTL_SECS,
};
use super::auth_access::{consume_recovery, verify_second_factor_fresh};
use crate::core::time::now_secs;

/// True when a valid panel config exists on disk. The first-run wizard and
/// `/api/auth/me` use this; in setup mode every protected route stays locked
/// because no token can be minted against the placeholder config.
pub fn is_initialized() -> bool {
    if crate::store::state_db::has("config") {
        return true;
    }
    let path = config_path();
    path.exists()
        && fs::read_to_string(&path)
            .map(|s| serde_json::from_str::<PanelConfig>(&s).is_ok())
            .unwrap_or(false)
}

#[derive(Deserialize)]
pub struct SetupRequest {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub bind: Option<String>,
    #[serde(default)]
    pub setup_token: Option<String>,
    #[serde(default)]
    pub exposure_mode: Option<ExposureMode>,
    #[serde(default)]
    pub cloudflare_enabled: Option<bool>,
    /// Optional public origin for this panel (e.g. `https://panel.example.com`)
    /// used for pairing commands, OAuth metadata and GitHub webhooks.
    #[serde(default)]
    pub public_url: Option<String>,
}

/// Validate a panel username. Session tokens are dot-delimited
/// (`{user}.{exp}.{sig}`), so '.' is rejected — a dotted username would
/// otherwise be unusable for authentication.
pub fn validate_username(username: &str) -> Result<String, String> {
    let user = username.trim().to_string();
    if user.is_empty()
        || user.len() > 64
        || !user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("username must be 1-64 chars of letters, digits, - _".to_string());
    }
    Ok(user)
}

/// Read the persisted config without generating a setup token or aborting.
/// Background loops use this instead of `AuthState::load_or_default()` —
/// the latter mints (and logs) a fresh one-time setup token on every call
/// while uninitialized, and only the startup state's token is accepted.
pub fn read_config_snapshot() -> Option<PanelConfig> {
    crate::store::state_db::load("config", &config_path())
}

/// Pure setup-input validation. Returns `(username, bind)`.
pub fn validate_setup_input(
    username: &str,
    password: &str,
    bind: Option<&str>,
) -> Result<(String, String), String> {
    let user = validate_username(username)?;
    validate_password(password)?;
    if password.eq_ignore_ascii_case(&user) {
        return Err("password must differ from the username".to_string());
    }
    let bind = bind
        .map(|b| b.trim())
        .filter(|b| !b.is_empty())
        .unwrap_or("127.0.0.1:18080");
    if bind.parse::<std::net::SocketAddr>().is_err() {
        return Err(format!("invalid bind address: {bind}"));
    }
    Ok((user, bind.to_string()))
}

/// `GET /api/auth/setup/status` — public, used by the UI to pick wizard vs login.
pub async fn setup_status(State(auth): State<AuthState>) -> impl IntoResponse {
    Json(serde_json::json!({
        "initialized": is_initialized(),
        "setup_token_required": auth.has_setup_token(),
    }))
}

/// `POST /api/auth/setup` — first-run admin creation. Only works while no
/// config exists; once initialized it is permanently closed (409). Requires
/// the one-time setup token logged on startup when present. The chosen bind
/// applies on next service restart.
pub async fn setup(
    State(auth): State<AuthState>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<SetupRequest>,
) -> impl IntoResponse {
    if is_initialized() {
        return crate::core::error::CarbonError::conflict("panel is already initialized")
            .into_response();
    }
    let rate_key = client_rate_key("setup", addr.ip(), &headers);
    if !auth.check_rate_limit(&rate_key) {
        return crate::core::error::CarbonError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many setup attempts, wait 1 minute",
        )
        .into_response();
    }
    if auth.has_setup_token() {
        let supplied = body
            .setup_token
            .as_deref()
            .or_else(|| headers.get("x-setup-token").and_then(|v| v.to_str().ok()))
            .unwrap_or("");
        if supplied.trim().is_empty() || !auth.verify_setup_token(supplied) {
            auth.record_failure(&rate_key);
            crate::features::observability::activity::record(
                "auth.setup_denied",
                "invalid setup token",
                "err",
            );
            return crate::core::error::CarbonError::forbidden(
                "invalid or missing setup token (check journalctl -u carbon)",
            )
            .into_response();
        }
    }
    let (user, bind) =
        match validate_setup_input(&body.username, &body.password, body.bind.as_deref()) {
            Ok(v) => v,
            Err(e) => {
                auth.record_failure(&rate_key);
                return crate::core::error::CarbonError::bad_request(e).into_response();
            }
        };
    let parsed_public_url = match body.public_url.as_deref() {
        Some(raw) => match crate::features::edge::profile::validate_public_url(raw) {
            Ok(v) => v,
            Err(e) => {
                auth.record_failure(&rate_key);
                return crate::core::error::CarbonError::bad_request(e).into_response();
            }
        },
        None => None,
    };
    // The running process is still bound to the pre-setup address. Only ask
    // the operator to restart when the chosen bind actually differs from it.
    let previous_bind = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .bind
        .clone();
    let restart_required = bind != previous_bind;
    let mut cfg = default_config(&user, &body.password);
    cfg.bind = bind.clone();
    cfg.public_url = parsed_public_url;
    let mode = body.exposure_mode.unwrap_or(ExposureMode::Direct);
    cfg.cloudflare_enabled = body
        .cloudflare_enabled
        .unwrap_or(mode == ExposureMode::Tunnel);
    cfg.exposure_mode = mode;
    let exposure_mode = cfg.exposure_mode.clone();
    let cloudflare_enabled = cfg.cloudflare_enabled;
    match save_config(&cfg) {
        Ok(()) => {}
        Err(e) => {
            return crate::core::error::CarbonError::internal(e).into_response();
        }
    }
    auth.clear_setup_token();
    crate::features::observability::activity::record("auth.setup", &user, "ok");
    *auth.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    let exp = now_secs() + SESSION_TTL_SECS;
    let token = auth.sign_token(&user, exp);
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown");
    auth.record_session(&token, &user, &addr.ip().to_string(), ua, exp);
    let cookie = build_cookie(
        &token,
        SESSION_TTL_SECS,
        request_is_secure(&headers, Some(addr.ip())),
    );
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({
            "status": "ok",
            "username": user,
            "bind": bind,
            "exposure_mode": exposure_mode,
            "cloudflare_enabled": cloudflare_enabled,
            "restart_required": restart_required
        })),
    )
        .into_response()
}

pub async fn login(
    State(auth): State<AuthState>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> impl IntoResponse {
    // Per-source-IP budget (12/min): honours forwarded IP headers only when
    // arriving through a trusted proxy (loopback / CARBON_TRUSTED_PROXIES).
    let rate_key = client_rate_key("", addr.ip(), &headers);
    if crate::features::security::fail2ban::is_ip_banned(&rate_key) {
        return crate::core::error::CarbonError::forbidden("your IP is temporarily banned")
            .into_response();
    }
    if !auth.check_rate_limit(&rate_key) {
        return crate::core::error::CarbonError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many login attempts, wait 1 minute",
        )
        .into_response();
    }
    let cfg_snapshot = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let user = cfg_snapshot.username.clone();
    if body.username != user || !verify_password(&cfg_snapshot.password_hash, &body.password) {
        auth.record_failure(&rate_key);
        crate::features::observability::activity::record(
            "auth.login_failed",
            &body.username,
            "err",
        );
        return crate::core::error::CarbonError::unauthorized("invalid username or password")
            .into_response();
    }
    // Second factor (only when 2FA is enrolled).
    if cfg_snapshot.totp_secret.is_some() {
        let Some(code) = body
            .totp_code
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        else {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "totp_required", "totp_required": true })),
            )
                .into_response();
        };
        match verify_second_factor_fresh(&cfg_snapshot, code, now_secs()) {
            Some(step) => {
                // Consume the code (replay protection): remember this step
                // so the same code cannot be reused within its window.
                let mut cfg = auth.config.lock().unwrap_or_else(|e| e.into_inner());
                cfg.totp_last_used_step = Some(step);
                let snapshot = cfg.clone();
                drop(cfg);
                if let Err(e) = save_config(&snapshot) {
                    eprintln!("warning: failed to persist TOTP replay state: {e}");
                }
            }
            None => {
                let consumed = {
                    let mut cfg = auth.config.lock().unwrap_or_else(|e| e.into_inner());
                    consume_recovery(&mut cfg, code)
                };
                if consumed {
                    if let Err(e) = save_config(
                        &auth
                            .config
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone(),
                    ) {
                        eprintln!("warning: failed to persist recovery-code consumption: {e}");
                    }
                } else {
                    auth.record_failure(&rate_key);
                    crate::features::observability::activity::record(
                        "auth.login_failed",
                        &format!("{user} (second factor)"),
                        "err",
                    );
                    return crate::core::error::CarbonError::unauthorized(
                        "invalid authentication code",
                    )
                    .into_response();
                }
            }
        }
    }
    auth.clear_failures(&rate_key);
    crate::features::observability::activity::record("auth.login", &user, "ok");
    let exp = now_secs() + SESSION_TTL_SECS;
    let token = auth.sign_token(&user, exp);
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown");
    auth.record_session(&token, &user, &addr.ip().to_string(), ua, exp);
    let cookie = build_cookie(
        &token,
        SESSION_TTL_SECS,
        request_is_secure(&headers, Some(addr.ip())),
    );
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok", "username": user })),
    )
        .into_response()
}

#[derive(Deserialize, Default)]
pub struct LogoutRequest {
    #[serde(default)]
    pub logout_all: bool,
}

pub async fn logout(
    State(auth): State<AuthState>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    req: Request<Body>,
) -> impl IntoResponse {
    let query_all = req
        .uri()
        .query()
        .map(|q| q.split('&').any(|p| p == "all=1" || p == "logout_all=true"))
        .unwrap_or(false);
    let raw_tok = extract_cookie(&req);
    let body_bytes = axum::body::to_bytes(req.into_body(), 1024)
        .await
        .unwrap_or_default();
    let body_all = serde_json::from_slice::<LogoutRequest>(&body_bytes)
        .map(|b| b.logout_all)
        .unwrap_or(false);

    if query_all || body_all {
        let mut cfg = auth
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        cfg.session_version = cfg.session_version.wrapping_add(1);
        if let Err(e) = save_config(&cfg) {
            // Do not pretend "sign out everywhere" succeeded when the
            // revocation was not persisted — other sessions stay valid.
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(header::SET_COOKIE, String::new())],
                Json(serde_json::json!({ "error": format!("failed to revoke sessions: {e}") })),
            );
        }
        *auth.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    } else if let Some(tok) = raw_tok {
        auth.revoke_single_token(&tok);
    }

    let cookie = build_cookie("", 0, request_is_secure(&headers, Some(addr.ip())));
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok" })),
    )
}

pub async fn me(State(auth): State<AuthState>, req: Request<Body>) -> impl IntoResponse {
    if let Some(tok) = extract_cookie(&req) {
        if let Some(user) = auth.verify_token(&tok) {
            let (totp_enabled, exposure_mode, cloudflare_enabled, public_url, onboarding_done) = {
                let cfg = auth.config.lock().unwrap_or_else(|e| e.into_inner());
                (
                    cfg.totp_secret.is_some(),
                    cfg.exposure_mode.clone(),
                    cfg.cloudflare_enabled,
                    cfg.public_url.clone(),
                    cfg.onboarding_done,
                )
            };
            return (
                StatusCode::OK,
                Json(serde_json::json!({
                    "authenticated": true,
                    "initialized": true,
                    "username": user,
                    "totp_enabled": totp_enabled,
                    "exposure_mode": exposure_mode,
                    "cloudflare_enabled": cloudflare_enabled,
                    "public_url": public_url,
                    "onboarding_done": onboarding_done,
                })),
            )
                .into_response();
        }
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({ "authenticated": false, "initialized": is_initialized() })),
    )
        .into_response()
}

pub async fn change_password(
    State(auth): State<AuthState>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordRequest>,
) -> impl IntoResponse {
    if let Err(e) = validate_password(&body.new_password) {
        return crate::core::error::CarbonError::bad_request(e).into_response();
    }
    let mut cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if !verify_password(&cfg.password_hash, &body.current_password) {
        return crate::core::error::CarbonError::unauthorized("current password is incorrect")
            .into_response();
    }
    let new_name = body
        .new_username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&cfg.username);
    if body.new_password.eq_ignore_ascii_case(new_name) {
        return crate::core::error::CarbonError::bad_request(
            "password must differ from the username",
        )
        .into_response();
    }
    match hash_password(&body.new_password) {
        Ok(h) => cfg.password_hash = h,
        Err(e) => return crate::core::error::CarbonError::internal(e).into_response(),
    }
    if let Some(u) = body.new_username {
        if !u.trim().is_empty() {
            match validate_username(&u) {
                Ok(v) => cfg.username = v,
                Err(e) => return crate::core::error::CarbonError::bad_request(e).into_response(),
            }
        }
    }
    cfg.session_secret = random_hex(32);
    if let Err(e) = save_config(&cfg) {
        return crate::core::error::CarbonError::internal(e).into_response();
    }
    *auth.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg.clone();
    let exp = now_secs() + SESSION_TTL_SECS;
    let token = auth.sign_token(&cfg.username, exp);
    let cookie = build_cookie(
        &token,
        SESSION_TTL_SECS,
        request_is_secure(&headers, Some(addr.ip())),
    );
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok", "username": cfg.username })),
    )
        .into_response()
}
