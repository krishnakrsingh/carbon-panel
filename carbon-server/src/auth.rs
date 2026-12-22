use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    body::Body,
    extract::State,
    http::{header, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{
    collections::HashMap,
    fs,
    sync::{Arc, Mutex},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

type HmacSha256 = Hmac<Sha256>;

/// Path to the persisted panel configuration (`<config-dir>/config.json`).
pub fn config_path() -> std::path::PathBuf {
    crate::paths::config_file("config.json")
}

const COOKIE_NAME: &str = "carbon_session";
const SESSION_TTL_SECS: u64 = 7 * 24 * 3600;

#[derive(Clone, Serialize, Deserialize)]
pub struct PanelConfig {
    pub username: String,
    pub password_hash: String,
    pub session_secret: String,
    pub bind: String,
    /// Enabled TOTP secret (Base32); `None` until 2FA enrolment completes.
    #[serde(default)]
    pub totp_secret: Option<String>,
    /// Secret awaiting confirmation in the enrolment flow.
    #[serde(default)]
    pub totp_pending_secret: Option<String>,
    /// SHA-256 hashes of single-use recovery codes (plaintext is shown once).
    #[serde(default)]
    pub totp_recovery_hashes: Vec<String>,
    /// Panel IP allowlist: exact IPs or CIDR ranges. Empty = allow all.
    /// Loopback is always allowed (local health checks + Cloudflare Tunnel
    /// both arrive via 127.0.0.1).
    #[serde(default)]
    pub ip_allowlist: Vec<String>,
}

#[derive(Clone)]
pub struct AuthState {
    pub config: Arc<Mutex<PanelConfig>>,
    attempts: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl AuthState {
    pub fn load_or_default() -> Self {
        let path = config_path();
        let cfg = if path.exists() {
            fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<PanelConfig>(&s).ok())
                .unwrap_or_else(|| default_config("admin", "admin"))
        } else {
            default_config("admin", "admin")
        };
        Self {
            config: Arc::new(Mutex::new(cfg)),
            attempts: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn sign_token(&self, username: &str, exp: u64) -> String {
        let secret = self.config.lock().unwrap().session_secret.clone();
        let payload = format!("{username}:{exp}");
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
        mac.update(payload.as_bytes());
        let sig = hex::encode(mac.finalize().into_bytes());
        format!("{username}.{exp}.{sig}")
    }

    pub fn verify_token(&self, token: &str) -> Option<String> {
        let mut parts = token.splitn(3, '.');
        let user = parts.next()?;
        let exp: u64 = parts.next()?.parse().ok()?;
        let sig = parts.next()?;
        if exp < now_secs() {
            return None;
        }
        let expected = self.sign_token(user, exp);
        let exp_sig = expected.splitn(3, '.').nth(2)?;
        if constant_time_eq(sig.as_bytes(), exp_sig.as_bytes()) {
            Some(user.to_string())
        } else {
            None
        }
    }

    fn check_rate_limit(&self, key: &str) -> bool {
        let mut map = self.attempts.lock().unwrap();
        let now = Instant::now();
        let entry = map.entry(key.to_string()).or_default();
        entry.retain(|t| now.duration_since(*t).as_secs() < 60);
        entry.len() < 12
    }

    fn record_failure(&self, key: &str) {
        let mut map = self.attempts.lock().unwrap();
        map.entry(key.to_string()).or_default().push(Instant::now());
    }
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash)
        .ok()
        .map(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok())
        .unwrap_or(false)
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn default_config(user: &str, password: &str) -> PanelConfig {
    PanelConfig {
        username: user.to_string(),
        password_hash: hash_password(password).expect("argon2 hash"),
        session_secret: random_hex(32),
        bind: "0.0.0.0:18080".to_string(),
        totp_secret: None,
        totp_pending_secret: None,
        totp_recovery_hashes: Vec::new(),
        ip_allowlist: Vec::new(),
    }
}

pub fn save_config(cfg: &PanelConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn extract_cookie(req: &Request<Body>) -> Option<String> {
    let raw = req.headers().get(header::COOKIE)?.to_str().ok()?;
    for pair in raw.split(';') {
        let mut kv = pair.trim().splitn(2, '=');
        if kv.next() == Some(COOKIE_NAME) {
            return kv.next().map(|s| s.to_string());
        }
    }
    None
}

pub async fn require_auth(
    State(auth): State<AuthState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    // Panel exposure guardrail (SEC-04): when an allowlist is configured,
    // only matching peers (plus loopback, which the tunnel and local
    // tooling use) may reach protected routes at all.
    {
        let allowlist = auth.config.lock().unwrap().ip_allowlist.clone();
        if !allowlist.is_empty() {
            if let Some(ci) = req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>() {
                let peer = ci.0.ip();
                if !peer.is_loopback() && !ip_allowed(peer, &allowlist) {
                    return (
                        StatusCode::FORBIDDEN,
                        Json(serde_json::json!({ "error": "ip not in panel allowlist" })),
                    )
                        .into_response();
                }
            }
        }
    }
    if let Some(tok) = extract_cookie(&req) {
        if auth.verify_token(&tok).is_some() {
            return next.run(req).await;
        }
    }
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": "unauthorized" })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    /// Second factor: 6-digit TOTP code or a single-use recovery code.
    /// Required only when 2FA is enabled; the first login attempt without it
    /// returns `{"totp_required": true}` so the UI can prompt for the code.
    #[serde(default)]
    pub totp_code: Option<String>,
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
    pub new_username: Option<String>,
}

pub async fn login(
    State(auth): State<AuthState>,
    Json(body): Json<LoginRequest>,
) -> impl IntoResponse {
    if !auth.check_rate_limit("global") {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "error": "too many login attempts, wait 1 minute" })),
        )
            .into_response();
    }
    let cfg_snapshot = auth.config.lock().unwrap().clone();
    let user = cfg_snapshot.username.clone();
    if body.username != user || !verify_password(&cfg_snapshot.password_hash, &body.password) {
        auth.record_failure("global");
        crate::activity::record("auth.login_failed", &body.username, "err");
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "invalid username or password" })),
        )
            .into_response();
    }
    // Second factor (only when 2FA is enrolled).
    if cfg_snapshot.totp_secret.is_some() {
        let Some(code) = body.totp_code.as_deref().map(str::trim).filter(|c| !c.is_empty()) else {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "totp_required", "totp_required": true })),
            )
                .into_response();
        };
        if !verify_second_factor(&cfg_snapshot, code, now_secs()) {
            // Recovery-code path consumes the code (single-use); TOTP codes are not consumed.
            let consumed = {
                let mut cfg = auth.config.lock().unwrap();
                consume_recovery(&mut cfg, code)
            };
            if consumed {
                if let Err(e) = save_config(&auth.config.lock().unwrap().clone()) {
                    eprintln!("warning: failed to persist recovery-code consumption: {e}");
                }
            } else {
                auth.record_failure("global");
                crate::activity::record("auth.login_failed", &format!("{user} (second factor)"), "err");
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": "invalid authentication code" })),
                )
                    .into_response();
            }
        }
    }
    crate::activity::record("auth.login", &user, "ok");
    let exp = now_secs() + SESSION_TTL_SECS;
    let token = auth.sign_token(&user, exp);
    let cookie = format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_TTL_SECS}"
    );
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok", "username": user })),
    )
        .into_response()
}

pub async fn logout() -> impl IntoResponse {
    let cookie = format!("{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok" })),
    )
}

pub async fn me(State(auth): State<AuthState>, req: Request<Body>) -> impl IntoResponse {
    if let Some(tok) = extract_cookie(&req) {
        if let Some(user) = auth.verify_token(&tok) {
            let totp_enabled = auth.config.lock().unwrap().totp_secret.is_some();
            return (
                StatusCode::OK,
                Json(serde_json::json!({ "authenticated": true, "username": user, "totp_enabled": totp_enabled })),
            )
                .into_response();
        }
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({ "authenticated": false })),
    )
        .into_response()
}

pub async fn change_password(
    State(auth): State<AuthState>,
    Json(body): Json<ChangePasswordRequest>,
) -> impl IntoResponse {
    if body.new_password.len() < 6 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "password must be at least 6 characters" })),
        )
            .into_response();
    }
    let mut cfg = auth.config.lock().unwrap().clone();
    if !verify_password(&cfg.password_hash, &body.current_password) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "current password is incorrect" })),
        )
            .into_response();
    }
    match hash_password(&body.new_password) {
        Ok(h) => cfg.password_hash = h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    }
    if let Some(u) = body.new_username {
        if !u.trim().is_empty() {
            cfg.username = u.trim().to_string();
        }
    }
    cfg.session_secret = random_hex(32);
    if let Err(e) = save_config(&cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    *auth.config.lock().unwrap() = cfg.clone();
    let exp = now_secs() + SESSION_TTL_SECS;
    let token = auth.sign_token(&cfg.username, exp);
    let cookie = format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_TTL_SECS}"
    );
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok", "username": cfg.username })),
    )
        .into_response()
}

// ---------- Panel access guardrails (SEC-04) ----------

/// True if `peer` matches any allowlist entry (exact IP or CIDR range).
pub fn ip_allowed(peer: std::net::IpAddr, allowlist: &[String]) -> bool {
    allowlist.iter().any(|entry| ip_matches(peer, entry.trim()))
}

fn ip_matches(peer: std::net::IpAddr, entry: &str) -> bool {
    match entry.split_once('/') {
        None => entry.parse::<std::net::IpAddr>().map(|ip| ip == peer).unwrap_or(false),
        Some((network, prefix)) => {
            let Ok(prefix_len): Result<u32, _> = prefix.parse() else { return false };
            match (peer, network.parse::<std::net::IpAddr>()) {
                (std::net::IpAddr::V4(peer4), Ok(std::net::IpAddr::V4(net4))) => {
                    if prefix_len > 32 { return false; }
                    if prefix_len == 0 { return true; }
                    let mask = u32::MAX << (32 - prefix_len);
                    u32::from(peer4) & mask == u32::from(net4) & mask
                }
                (std::net::IpAddr::V6(peer6), Ok(std::net::IpAddr::V6(net6))) => {
                    if prefix_len > 128 { return false; }
                    if prefix_len == 0 { return true; }
                    let mask = u128::MAX << (128 - prefix_len);
                    u128::from(peer6) & mask == u128::from(net6) & mask
                }
                _ => false,
            }
        }
    }
}

fn valid_access_entry(entry: &str) -> bool {
    let e = entry.trim();
    if e.is_empty() || e.len() > 64 {
        return false;
    }
    match e.split_once('/') {
        None => e.parse::<std::net::IpAddr>().is_ok(),
        Some((network, prefix)) => {
            let Ok(ip) = network.parse::<std::net::IpAddr>() else { return false };
            let Ok(len): Result<u32, _> = prefix.parse() else { return false };
            match ip {
                std::net::IpAddr::V4(_) => len <= 32,
                std::net::IpAddr::V6(_) => len <= 128,
            }
        }
    }
}

pub async fn get_access(
    State(auth): State<AuthState>,
    req: Request<Body>,
) -> impl IntoResponse {
    let cfg = auth.config.lock().unwrap().clone();
    let peer_ip = req.extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|p| p.0.ip().to_string());
    Json(serde_json::json!({
        "bind": cfg.bind,
        "ip_allowlist": cfg.ip_allowlist,
        "peer_ip": peer_ip,
    }))
}

#[derive(Deserialize)]
pub struct AccessBody {
    pub ip_allowlist: Vec<String>,
    #[serde(default)]
    pub bind: Option<String>,
}

pub async fn save_access(
    State(auth): State<AuthState>,
    Json(body): Json<AccessBody>,
) -> impl IntoResponse {
    let entries: Vec<String> = body.ip_allowlist.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if let Some(bad) = entries.iter().find(|e| !valid_access_entry(e)) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": format!("invalid allowlist entry: {bad}") })),
        )
            .into_response();
    }
    let mut cfg = auth.config.lock().unwrap().clone();
    let mut restart_required = false;
    if let Some(bind) = body.bind.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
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
    cfg.ip_allowlist = entries;
    match persist_and_store(&auth, &cfg) {
        Ok(()) => {
            crate::activity::record("auth.access", &format!("allowlist updated ({} entries)", cfg.ip_allowlist.len()), "ok");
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
fn verify_second_factor(cfg: &PanelConfig, code: &str, now: u64) -> bool {
    cfg.totp_secret
        .as_deref()
        .map(|s| crate::totp::verify_code(s, code, now))
        .unwrap_or(false)
}

/// If `code` matches a stored recovery-code hash, remove it (single-use).
/// Caller must persist the config afterwards.
fn consume_recovery(cfg: &mut PanelConfig, code: &str) -> bool {
    let hash = crate::totp::hash_recovery(code);
    match cfg.totp_recovery_hashes.iter().position(|h| constant_time_eq(h.as_bytes(), hash.as_bytes())) {
        Some(pos) => {
            cfg.totp_recovery_hashes.remove(pos);
            true
        }
        None => false,
    }
}

fn persist_and_store(auth: &AuthState, cfg: &PanelConfig) -> Result<(), String> {
    save_config(cfg)?;
    *auth.config.lock().unwrap() = cfg.clone();
    Ok(())
}

fn session_cookie(auth: &AuthState, username: &str) -> String {
    let exp = now_secs() + SESSION_TTL_SECS;
    let token = auth.sign_token(username, exp);
    format!("{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_TTL_SECS}")
}

pub async fn totp_status(State(auth): State<AuthState>) -> impl IntoResponse {
    let cfg = auth.config.lock().unwrap();
    Json(serde_json::json!({
        "enabled": cfg.totp_secret.is_some(),
        "pending": cfg.totp_pending_secret.is_some(),
        "recovery_codes_remaining": cfg.totp_recovery_hashes.len(),
    }))
}

pub async fn totp_setup(State(auth): State<AuthState>) -> impl IntoResponse {
    let mut cfg = auth.config.lock().unwrap().clone();
    if cfg.totp_secret.is_some() {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "2FA is already enabled; disable it first to re-enrol" })),
        )
            .into_response();
    }
    let secret = crate::totp::generate_secret();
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
    crate::activity::record("auth.totp_setup", &cfg.username, "ok");
    let uri = crate::totp::otpauth_uri("Carbon Panel", &cfg.username, &secret);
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
    Json(body): Json<TotpEnableRequest>,
) -> impl IntoResponse {
    let mut cfg = auth.config.lock().unwrap().clone();
    let Some(pending) = cfg.totp_pending_secret.clone() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "no pending 2FA enrolment; run setup first" })),
        )
            .into_response();
    };
    if !crate::totp::verify_code(&pending, &body.code, now_secs()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "invalid code; check your authenticator and try again" })),
        )
            .into_response();
    }
    let codes: Vec<String> = (0..8).map(|_| crate::totp::generate_recovery_code()).collect();
    cfg.totp_recovery_hashes = codes.iter().map(|c| crate::totp::hash_recovery(c)).collect();
    cfg.totp_secret = Some(pending);
    cfg.totp_pending_secret = None;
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
    crate::activity::record("auth.totp_enabled", &username, "ok");
    let cookie = session_cookie(&auth, &username);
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
    Json(body): Json<TotpDisableRequest>,
) -> impl IntoResponse {
    let mut cfg = auth.config.lock().unwrap().clone();
    if !verify_password(&cfg.password_hash, &body.password) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "current password is incorrect" })),
        )
            .into_response();
    }
    if cfg.totp_secret.is_some() {
        let code = body.code.as_deref().unwrap_or("");
        let totp_ok = verify_second_factor(&cfg, code, now_secs());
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
    crate::activity::record("auth.totp_disabled", &username, "ok");
    let cookie = session_cookie(&auth, &username);
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(serde_json::json!({ "status": "ok" })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_argon2_roundtrip() {
        let h = hash_password("secret123!").unwrap();
        assert!(verify_password(&h, "secret123!"));
        assert!(!verify_password(&h, "wrong"));
    }

    #[test]
    fn test_old_config_without_totp_fields_loads() {
        let legacy = r#"{"username":"admin","password_hash":"x","session_secret":"s","bind":"0.0.0.0:18080"}"#;
        let cfg: PanelConfig = serde_json::from_str(legacy).expect("legacy config must parse");
        assert!(cfg.totp_secret.is_none());
        assert!(cfg.totp_pending_secret.is_none());
        assert!(cfg.totp_recovery_hashes.is_empty());
    }

    #[test]
    fn test_recovery_code_single_use() {
        let mut cfg = default_config("tester", "pw123456");
        let code = crate::totp::generate_recovery_code();
        cfg.totp_recovery_hashes = vec![crate::totp::hash_recovery(&code)];
        assert!(consume_recovery(&mut cfg, &code));
        assert!(cfg.totp_recovery_hashes.is_empty());
        assert!(!consume_recovery(&mut cfg, &code), "second use must fail");
        assert!(!consume_recovery(&mut cfg, "nope-nope"));
    }

    #[test]
    fn test_ip_allowlist_matching() {
        use std::net::IpAddr;
        let v4 = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(ip_allowed(v4("192.168.1.50"), &["192.168.1.50".into()]));
        assert!(!ip_allowed(v4("192.168.1.51"), &["192.168.1.50".into()]));
        assert!(ip_allowed(v4("10.229.27.67"), &["10.229.27.0/24".into()]));
        assert!(!ip_allowed(v4("10.229.28.67"), &["10.229.27.0/24".into()]));
        assert!(ip_allowed(v4("203.0.113.9"), &["0.0.0.0/0".into()]));
        assert!(ip_allowed(v4("192.168.1.50"), &["192.168.1.50/32".into()]));
        assert!(!ip_allowed(v4("192.168.1.51"), &["192.168.1.50/32".into()]));
        // mixed families never match
        assert!(!ip_allowed(v4("10.0.0.1"), &["2001:db8::/32".into()]));
        assert!(ip_allowed(v4("2001:db8::1"), &["2001:db8::/32".into()]));
        // garbage entries never match
        assert!(!ip_allowed(v4("10.0.0.1"), &["nonsense".into(), "10.0.0.0/99".into()]));
    }

    #[test]
    fn test_access_entry_validation() {
        assert!(valid_access_entry("192.168.1.1"));
        assert!(valid_access_entry("10.0.0.0/8"));
        assert!(valid_access_entry("::1"));
        assert!(valid_access_entry("2001:db8::/32"));
        assert!(!valid_access_entry("10.0.0.0/33"));
        assert!(!valid_access_entry("999.1.1.1"));
        assert!(!valid_access_entry(""));
        assert!(!valid_access_entry("not-an-ip"));
    }

    #[test]
    fn test_hmac_session_token() {
        let state = AuthState {
            config: Arc::new(Mutex::new(default_config("tester", "pw123456"))),
            attempts: Arc::new(Mutex::new(HashMap::new())),
        };
        let tok = state.sign_token("tester", now_secs() + 60);
        assert_eq!(state.verify_token(&tok).as_deref(), Some("tester"));
        assert!(state.verify_token(&format!("{tok}x")).is_none());
    }
}
