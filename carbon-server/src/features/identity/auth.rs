use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderMap, Method, Request, StatusCode},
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
    time::Instant,
};

type HmacSha256 = Hmac<Sha256>;

/// Path to the persisted panel configuration (`<config-dir>/config.json`).
pub fn config_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("config.json")
}

pub(super) const COOKIE_NAME: &str = "carbon_session";
pub(super) const SESSION_TTL_SECS: u64 = 7 * 24 * 3600;

/// Minimum password length for init / password changes (existing shorter
/// passwords still authenticate — they are simply forced to upgrade).
pub const MIN_PASSWORD_LEN: usize = 12;

pub fn validate_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(format!(
            "password must be at least {MIN_PASSWORD_LEN} characters"
        ));
    }
    Ok(())
}

fn fatal_config(msg: &str) -> ! {
    eprintln!("fatal: {msg}");
    eprintln!(
        "refusing to start with insecure defaults. Run `carbon init --user <name> --password <12+ chars>` \
         (and restore {} from backup if it was corrupted). For throwaway local dev only, \
         CARBON_ALLOW_INSECURE_DEFAULT_ADMIN=1 permits admin/admin.",
        config_path().display()
    );
    std::process::exit(2)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExposureMode {
    #[default]
    Direct,
    Tunnel,
}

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
    /// Highest accepted TOTP time-step so far; codes at or below it are
    /// rejected as replays even inside the ±1 step acceptance window.
    #[serde(default)]
    pub totp_last_used_step: Option<u64>,
    /// Panel IP allowlist: exact IPs or CIDR ranges. Empty = allow all.
    /// Loopback is always allowed (local health checks + Cloudflare Tunnel
    /// both arrive via 127.0.0.1).
    #[serde(default)]
    pub ip_allowlist: Vec<String>,
    /// Bumped on logout: invalidates every outstanding session token at once
    /// (single-operator panel — "sign out everywhere"). Mixed into the HMAC
    /// payload, so old tokens fail verification immediately.
    #[serde(default)]
    pub session_version: u64,
    /// Default publishing mode for new projects (`direct` = VPS IP + Nginx/ACME,
    /// `tunnel` = Cloudflare Tunnel).
    #[serde(default)]
    pub exposure_mode: ExposureMode,
    /// Independent Cloudflare Tunnel feature toggle. Off by default on fresh
    /// `direct` VPS installs to keep the UI calm; on by default for `tunnel`
    /// installs; can be enabled anytime in Settings so operators can use both.
    #[serde(default)]
    pub cloudflare_enabled: bool,
    /// Optional public panel origin (e.g. `https://panel.example.com`) used to
    /// render ready-to-paste MCP snippets and onboarding links.
    #[serde(default)]
    pub public_url: Option<String>,
    /// Whether the operator has finished or dismissed the onboarding checklist.
    #[serde(default)]
    pub onboarding_done: bool,
    /// Optional custom panel entrance prefix (`SEC-U05`, e.g. `/admin-secret`).
    #[serde(default)]
    pub secret_path: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct ActiveSession {
    pub id: String,
    pub username: String,
    pub ip: String,
    pub user_agent: String,
    pub created_epoch: u64,
    pub last_seen_epoch: u64,
    pub exp: u64,
}

#[derive(Clone)]
pub struct AuthState {
    pub config: Arc<Mutex<PanelConfig>>,
    attempts: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
    /// One-time CSPRNG token required to complete `POST /api/auth/setup`.
    /// Populated only while the panel is uninitialized; cleared on success.
    setup_token: Arc<Mutex<Option<String>>>,
    /// Server-side revoked individual session token digests (`sha256 -> exp`).
    pub(super) revoked_sessions: Arc<Mutex<HashMap<String, u64>>>,
    /// Active tracked browser sessions (`sha256(token) -> metadata`).
    pub(super) active_sessions: Arc<Mutex<HashMap<String, ActiveSession>>>,
}

impl AuthState {
    /// Load the persisted config. Fail-closed: a missing or corrupt config
    /// aborts startup instead of silently granting `admin/admin` (the old
    /// behaviour). The insecure fallback exists only for throwaway local dev
    /// behind `CARBON_ALLOW_INSECURE_DEFAULT_ADMIN=1`.
    pub fn load_or_default() -> Self {
        let path = config_path();
        let insecure_dev = std::env::var("CARBON_ALLOW_INSECURE_DEFAULT_ADMIN")
            .map(|v| v.trim() == "1")
            .unwrap_or(false);
        let mut generated_setup_token: Option<String> = None;
        // ARC-01: the state DB is authoritative when present; the JSON file
        // is the pre-migration fallback (and a best-effort mirror on save).
        let from_db = crate::store::state_db::load::<PanelConfig>("config", &path);
        let cfg = if let Some(c) = from_db {
            c
        } else if path.exists() {
            match fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<PanelConfig>(&s).ok())
            {
                Some(c) => c,
                None if insecure_dev => default_config("admin", "admin"),
                None => fatal_config(&format!(
                    "panel config at {} is unreadable or corrupt",
                    path.display()
                )),
            }
        } else if insecure_dev {
            eprintln!("warning: CARBON_ALLOW_INSECURE_DEFAULT_ADMIN=1 — using throwaway admin/admin, do not expose this panel");
            default_config("admin", "admin")
        } else {
            // Setup mode: no config yet. Nothing authenticates against this
            // placeholder (random password nobody knows); the first-run web
            // wizard (`POST /api/auth/setup`) creates the real config and
            // requires the one-time setup token logged below.
            let tok = random_hex(24);
            crate::core::log::info(
                "setup",
                &format!("first-run setup token (enter this in the web setup wizard): {tok}"),
            );
            generated_setup_token = Some(tok);
            default_config("admin", &random_hex(32))
        };
        Self {
            config: Arc::new(Mutex::new(cfg)),
            attempts: Arc::new(Mutex::new(HashMap::new())),
            setup_token: Arc::new(Mutex::new(generated_setup_token)),
            revoked_sessions: Arc::new(Mutex::new(HashMap::new())),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn has_setup_token(&self) -> bool {
        self.setup_token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub fn verify_setup_token(&self, candidate: &str) -> bool {
        let guard = self.setup_token.lock().unwrap_or_else(|e| e.into_inner());
        let Some(expected) = guard.as_deref() else {
            return false;
        };
        constant_time_eq(expected.as_bytes(), candidate.trim().as_bytes())
    }

    pub fn clear_setup_token(&self) {
        *self.setup_token.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    #[cfg(test)]
    pub fn from_config_for_test(cfg: PanelConfig) -> Self {
        Self {
            config: Arc::new(Mutex::new(cfg)),
            attempts: Arc::new(Mutex::new(HashMap::new())),
            setup_token: Arc::new(Mutex::new(None)),
            revoked_sessions: Arc::new(Mutex::new(HashMap::new())),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub(super) fn record_session(
        &self,
        token: &str,
        username: &str,
        ip: &str,
        user_agent: &str,
        exp: u64,
    ) {
        let key = crate::features::identity::totp::hash_recovery(token);
        let now = now_secs();
        let mut map = self
            .active_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.retain(|_, v| v.exp >= now);
        map.insert(
            key.clone(),
            ActiveSession {
                id: key[..16.min(key.len())].to_string(),
                username: username.to_string(),
                ip: ip.to_string(),
                user_agent: user_agent.chars().take(180).collect(),
                created_epoch: now,
                last_seen_epoch: now,
                exp,
            },
        );
    }

    pub(super) fn revoke_single_token(&self, token: &str) {
        let exp = token
            .split('.')
            .nth(1)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or_else(|| now_secs() + SESSION_TTL_SECS);
        let key = crate::features::identity::totp::hash_recovery(token);
        let now = now_secs();
        let mut map = self
            .revoked_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.retain(|_, v| *v >= now);
        map.insert(key.clone(), exp);
        self.active_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
    }

    fn is_token_revoked(&self, token: &str) -> bool {
        let key = crate::features::identity::totp::hash_recovery(token);
        let now = now_secs();
        let mut map = self
            .revoked_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.retain(|_, v| *v >= now);
        map.contains_key(&key)
    }

    pub(super) fn sign_token(&self, username: &str, exp: u64) -> String {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        let secret = cfg.session_secret.clone();
        let payload = format!("{username}:{exp}:{}", cfg.session_version);
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
        mac.update(payload.as_bytes());
        let sig = hex::encode(mac.finalize().into_bytes());
        format!("{username}.{exp}.{sig}")
    }

    pub fn verify_token(&self, token: &str) -> Option<String> {
        if self.is_token_revoked(token) {
            return None;
        }
        // Parse from the right (`{user}.{exp}.{sig}`): new usernames may not
        // contain '.', but configs created before that rule was enforced can
        // — a naive left split would permanently lock those operators out.
        let mut parts = token.rsplitn(3, '.');
        let sig = parts.next()?;
        let exp: u64 = parts.next()?.parse().ok()?;
        let user = parts.next()?;
        if user.is_empty() || exp < now_secs() {
            return None;
        }
        let expected = self.sign_token(user, exp);
        let exp_sig = expected.rsplit('.').next()?;
        if constant_time_eq(sig.as_bytes(), exp_sig.as_bytes()) {
            Some(user.to_string())
        } else {
            None
        }
    }

    pub(super) fn check_rate_limit(&self, key: &str) -> bool {
        let mut map = self.attempts.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let entry = map.entry(key.to_string()).or_default();
        entry.retain(|t| now.duration_since(*t).as_secs() < 60);
        entry.len() < 12
    }

    pub(super) fn record_failure(&self, key: &str) {
        let mut map = self.attempts.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(key.to_string()).or_default().push(Instant::now());
    }

    pub(super) fn clear_failures(&self, key: &str) {
        let mut map = self.attempts.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(key);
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

use crate::core::time::now_secs;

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
        .map(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok()
        })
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
        bind: "127.0.0.1:18080".to_string(),
        totp_secret: None,
        totp_pending_secret: None,
        totp_recovery_hashes: Vec::new(),
        totp_last_used_step: None,
        ip_allowlist: Vec::new(),
        session_version: 0,
        exposure_mode: ExposureMode::Direct,
        cloudflare_enabled: false,
        public_url: None,
        onboarding_done: false,
        secret_path: None,
    }
}

pub fn save_config(cfg: &PanelConfig) -> Result<(), String> {
    // DB-authoritative (ARC-01): state_db::save writes state.redb first
    // (error propagates) and mirrors to config.json best-effort.
    crate::store::state_db::save("config", &config_path(), cfg)
}

pub(super) fn extract_cookie(req: &Request<Body>) -> Option<String> {
    let raw = req.headers().get(header::COOKIE)?.to_str().ok()?;
    for pair in raw.split(';') {
        let mut kv = pair.trim().splitn(2, '=');
        if kv.next() == Some(COOKIE_NAME) {
            return kv.next().map(|s| s.to_string());
        }
    }
    None
}

/// Authority (`host[:port]`) of an Origin header value, lowercased, with a
/// default port stripped so `https://panel.example` matches `panel.example`.
fn origin_authority(origin: &str) -> Option<String> {
    let rest = origin.split("://").nth(1).unwrap_or(origin);
    let authority = rest.split('/').next()?;
    let authority = authority.rsplit('@').next()?;
    Some(normalize_authority(authority))
}

fn normalize_authority(authority: &str) -> String {
    let a = authority.trim().to_ascii_lowercase();
    for suffix in [":443", ":80"] {
        if let Some(stripped) = a.strip_suffix(suffix) {
            return stripped.to_string();
        }
    }
    a
}

/// CSRF / cross-site WebSocket guard. State-changing requests (and WS
/// upgrades) carrying an `Origin` must be same-host; `Sec-Fetch-Site:
/// cross-site` is always refused. Requests without Origin (curl, agents,
/// same-origin navigations) pass — combined with `SameSite=Lax` cookies and
/// JSON content-types on mutations, cross-origin form posts cannot ride the
/// session. Pure — unit-tested.
pub fn csrf_ok(headers: &HeaderMap, method: &Method) -> bool {
    let is_ws_upgrade = headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("websocket"))
        .unwrap_or(false);
    let guarded =
        !matches!(method, &Method::GET | &Method::HEAD | &Method::OPTIONS) || is_ws_upgrade;
    if !guarded {
        return true;
    }
    if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        if site.trim().eq_ignore_ascii_case("cross-site") {
            return false;
        }
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let Some(origin_auth) = origin_authority(origin) else {
            return false;
        };
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(normalize_authority);
        return match host {
            Some(h) => origin_auth == h,
            None => false,
        };
    }
    true
}

/// True when `peer` is loopback or listed in `CARBON_TRUSTED_PROXIES`
/// (comma-separated exact IPs or CIDR ranges). Forwarded headers are only
/// honoured from trusted proxies so arbitrary clients cannot spoof them.
pub fn is_trusted_proxy(peer: std::net::IpAddr) -> bool {
    if peer.is_loopback() {
        return true;
    }
    if let Ok(raw) = std::env::var("CARBON_TRUSTED_PROXIES") {
        let list: Vec<String> = raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !list.is_empty() && ip_allowed(peer, &list) {
            return true;
        }
    }
    false
}

/// Derive the client IP string used for login/setup rate limiting. Only
/// honours `CF-Connecting-IP` / `X-Forwarded-For` when the direct peer is a
/// trusted proxy (loopback or `CARBON_TRUSTED_PROXIES`).
pub fn client_rate_key(prefix: &str, peer: std::net::IpAddr, headers: &HeaderMap) -> String {
    let ip = if is_trusted_proxy(peer) {
        headers
            .get("cf-connecting-ip")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| s.parse::<std::net::IpAddr>().is_ok())
            .map(str::to_string)
            .or_else(|| {
                headers
                    .get("x-forwarded-for")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.split(',').next())
                    .map(str::trim)
                    .filter(|s| s.parse::<std::net::IpAddr>().is_ok())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| peer.to_string())
    } else {
        peer.to_string()
    };
    if prefix.is_empty() {
        ip
    } else {
        format!("{prefix}:{ip}")
    }
}

/// Whether session cookies should carry `Secure`: explicit env override wins,
/// otherwise trust forwarded-proto headers only from trusted proxies
/// (loopback or `CARBON_TRUSTED_PROXIES`).
pub fn request_is_secure(headers: &HeaderMap, peer: Option<std::net::IpAddr>) -> bool {
    match std::env::var("CARBON_COOKIE_SECURE") {
        Ok(v) if v.trim() == "1" => return true,
        Ok(v) if v.trim() == "0" => return false,
        _ => {}
    }
    let Some(peer_ip) = peer else {
        return false;
    };
    if !is_trusted_proxy(peer_ip) {
        return false;
    }
    for name in [
        "x-forwarded-proto",
        "x-forwarded-protocol",
        "forwarded-proto",
    ] {
        if let Some(v) = headers.get(name).and_then(|v| v.to_str().ok()) {
            return v
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("https");
        }
    }
    false
}

pub(super) fn build_cookie(token: &str, max_age: u64, secure: bool) -> String {
    let secure_attr = if secure { "; Secure" } else { "" };
    format!("{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax{secure_attr}; Max-Age={max_age}")
}

pub async fn require_auth(
    State(auth): State<AuthState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if !csrf_ok(req.headers(), req.method()) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "cross-origin request refused" })),
        )
            .into_response();
    }
    // Panel exposure guardrail (SEC-04): when an allowlist is configured,
    // only matching peers (plus loopback, which the tunnel and local
    // tooling use) may reach protected routes at all.
    {
        let allowlist = auth
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ip_allowlist
            .clone();
        if !allowlist.is_empty() {
            if let Some(ci) = req
                .extensions()
                .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
            {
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

#[cfg(test)]
use super::auth_access::{consume_recovery, valid_access_entry, verify_second_factor_fresh};
pub use super::auth_access::{
    get_access, ip_allowed, list_sessions, revoke_session_by_id, save_access, totp_disable,
    totp_enable, totp_setup, totp_status,
};
#[cfg(test)]
use super::auth_handlers::validate_setup_input;
pub use super::auth_handlers::{
    change_password, is_initialized, login, logout, me, read_config_snapshot, setup, setup_status,
    validate_username,
};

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
        assert_eq!(cfg.session_version, 0);
    }

    #[test]
    fn test_setup_input_validation() {
        assert_eq!(
            validate_setup_input("admin", "long-enough-password", None).unwrap(),
            ("admin".to_string(), "127.0.0.1:18080".to_string())
        );
        assert!(validate_setup_input("bad user!", "long-enough-password", None).is_err());
        // Dotted usernames break the dot-delimited session token — reject them.
        assert!(validate_setup_input("admin.evil", "long-enough-password", None).is_err());
        assert!(validate_username("admin.evil").is_err());
        assert!(validate_username("ok-user_1").is_ok());
        assert!(validate_setup_input("admin", "short", None).is_err());
        assert!(validate_setup_input("longusername1", "LongUsername1", None).is_err());
        assert!(validate_setup_input("admin", "long-enough-password", Some("nonsense")).is_err());
        assert_eq!(
            validate_setup_input(" ops ", "long-enough-password", Some("0.0.0.0:18080"))
                .unwrap()
                .1,
            "0.0.0.0:18080"
        );
    }

    #[test]
    fn test_totp_replay_rejected_after_consumption() {
        let mut cfg = default_config("admin", "long-enough-password");
        // RFC 4226 ASCII secret "12345678901234567890" in Base32.
        cfg.totp_secret = Some("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".to_string());
        let step = verify_second_factor_fresh(&cfg, "287082", 59).expect("first use accepted");
        assert_eq!(step, 1);
        cfg.totp_last_used_step = Some(step);
        assert!(verify_second_factor_fresh(&cfg, "287082", 59).is_none());
        assert!(verify_second_factor_fresh(&cfg, "287082", 89).is_none());
    }

    #[test]
    fn test_password_policy() {
        assert!(validate_password("short").is_err());
        assert!(validate_password("12345678901").is_err());
        assert!(validate_password("correct horse battery").is_ok());
    }

    #[test]
    fn test_csrf_origin_rules() {
        let mut h = HeaderMap::new();
        // safe method passes regardless
        assert!(csrf_ok(&h, &Method::GET));
        // mutation without Origin (non-browser client) passes
        assert!(csrf_ok(&h, &Method::POST));
        // same-host origin passes, cross-host refused
        h.insert(header::HOST, "panel.example.com:18080".parse().unwrap());
        h.insert(
            header::ORIGIN,
            "http://panel.example.com:18080".parse().unwrap(),
        );
        assert!(csrf_ok(&h, &Method::POST));
        h.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!csrf_ok(&h, &Method::POST));
        // cross-site fetch metadata refused even same-host-looking origin
        h.insert(
            header::ORIGIN,
            "http://panel.example.com:18080".parse().unwrap(),
        );
        h.insert("sec-fetch-site", "cross-site".parse().unwrap());
        assert!(!csrf_ok(&h, &Method::POST));
        // default-port origin matches bare host
        let mut h2 = HeaderMap::new();
        h2.insert(header::HOST, "panel.example.com".parse().unwrap());
        h2.insert(header::ORIGIN, "https://panel.example.com".parse().unwrap());
        assert!(csrf_ok(&h2, &Method::DELETE));
    }

    #[test]
    fn test_session_version_revokes_tokens() {
        let state = AuthState {
            config: Arc::new(Mutex::new(default_config("tester", "pw1234567890"))),
            attempts: Arc::new(Mutex::new(HashMap::new())),
            setup_token: Arc::new(Mutex::new(None)),
            revoked_sessions: Arc::new(Mutex::new(HashMap::new())),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
        };
        let tok = state.sign_token("tester", now_secs() + 60);
        assert!(state.verify_token(&tok).is_some());
        state
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_version += 1;
        assert!(
            state.verify_token(&tok).is_none(),
            "logout bump must revoke old tokens"
        );
    }

    #[test]
    fn test_single_session_revocation_keeps_other_sessions() {
        let state = AuthState {
            config: Arc::new(Mutex::new(default_config("tester", "pw1234567890"))),
            attempts: Arc::new(Mutex::new(HashMap::new())),
            setup_token: Arc::new(Mutex::new(None)),
            revoked_sessions: Arc::new(Mutex::new(HashMap::new())),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
        };
        let tok1 = state.sign_token("tester", now_secs() + 60);
        let tok2 = state.sign_token("tester", now_secs() + 120);
        state.revoke_single_token(&tok1);
        assert!(state.verify_token(&tok1).is_none());
        assert!(state.verify_token(&tok2).is_some());
    }

    #[test]
    fn test_setup_token_verification_and_clear() {
        let state = AuthState {
            config: Arc::new(Mutex::new(default_config("tester", "pw1234567890"))),
            attempts: Arc::new(Mutex::new(HashMap::new())),
            setup_token: Arc::new(Mutex::new(Some("secret-setup-token".into()))),
            revoked_sessions: Arc::new(Mutex::new(HashMap::new())),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
        };
        assert!(state.has_setup_token());
        assert!(!state.verify_setup_token("wrong"));
        assert!(state.verify_setup_token("secret-setup-token"));
        state.clear_setup_token();
        assert!(!state.has_setup_token());
        assert!(!state.verify_setup_token("secret-setup-token"));
    }

    #[test]
    fn test_request_is_secure_only_trusts_trusted_proxy() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-proto", "https".parse().unwrap());
        let untrusted = "203.0.113.9".parse().unwrap();
        let loopback = "127.0.0.1".parse().unwrap();
        assert!(!request_is_secure(&h, None));
        assert!(!request_is_secure(&h, Some(untrusted)));
        assert!(request_is_secure(&h, Some(loopback)));
    }

    #[test]
    fn test_client_rate_key_only_trusts_proxy_headers_from_loopback() {
        let mut h = HeaderMap::new();
        h.insert("cf-connecting-ip", "198.51.100.7".parse().unwrap());
        let untrusted = "203.0.113.9".parse().unwrap();
        let loopback = "127.0.0.1".parse().unwrap();
        assert_eq!(client_rate_key("", untrusted, &h), "203.0.113.9");
        assert_eq!(client_rate_key("", loopback, &h), "198.51.100.7");
    }

    #[test]
    fn test_recovery_code_single_use() {
        let mut cfg = default_config("tester", "pw123456");
        let code = crate::features::identity::totp::generate_recovery_code();
        cfg.totp_recovery_hashes = vec![crate::features::identity::totp::hash_recovery(&code)];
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
        assert!(!ip_allowed(
            v4("10.0.0.1"),
            &["nonsense".into(), "10.0.0.0/99".into()]
        ));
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
            setup_token: Arc::new(Mutex::new(None)),
            revoked_sessions: Arc::new(Mutex::new(HashMap::new())),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
        };
        let tok = state.sign_token("tester", now_secs() + 60);
        assert_eq!(state.verify_token(&tok).as_deref(), Some("tester"));
        assert!(state.verify_token(&format!("{tok}x")).is_none());
    }
}
