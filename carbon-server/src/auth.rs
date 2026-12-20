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
    let (user, hash) = {
        let cfg = auth.config.lock().unwrap();
        (cfg.username.clone(), cfg.password_hash.clone())
    };
    if body.username != user || !verify_password(&hash, &body.password) {
        auth.record_failure("global");
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "invalid username or password" })),
        )
            .into_response();
    }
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
            return (
                StatusCode::OK,
                Json(serde_json::json!({ "authenticated": true, "username": user })),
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
