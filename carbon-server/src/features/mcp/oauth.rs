//! MCP-spec OAuth 2.1 + PKCE (`S256`) + Dynamic Client Registration.
//! Lets Claude Code, Cursor, VS Code, and Antigravity connect with just the
//! panel URL — auto-discovering auth endpoints with zero manual JSON editing.

use axum::{
    extract::Query,
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect},
    Json,
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Mutex};

#[derive(Clone, Serialize, Deserialize)]
struct OAuthClient {
    client_id: String,
    client_name: String,
    redirect_uris: Vec<String>,
}

#[derive(Clone)]
struct AuthCode {
    code: String,
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    scopes: Vec<String>,
    preset: Option<String>,
    require_approval: bool,
    expires_epoch: u64,
    used: bool,
}

/// Per-`McpState` in-memory OAuth 2.1 client and auth-code store.
#[derive(Default)]
pub struct OAuthStore {
    clients: Mutex<HashMap<String, OAuthClient>>,
    codes: Mutex<Vec<AuthCode>>,
}

impl OAuthStore {
    pub fn new() -> Self {
        Self::default()
    }
}

use crate::core::time::now_secs;

fn rand_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    hex::encode(buf)
}

fn base64url_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        }
    }
    out
}

/// Constant-time PKCE S256 verification.
pub fn verify_pkce_s256(verifier: &str, challenge: &str) -> bool {
    if verifier.len() < 43 || verifier.len() > 128 {
        return false;
    }
    let mut h = Sha256::new();
    h.update(verifier.as_bytes());
    let computed = base64url_encode(&h.finalize());
    if computed.len() != challenge.len() {
        return false;
    }
    computed
        .bytes()
        .zip(challenge.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

pub fn valid_redirect_uri(uri: &str) -> bool {
    let u = uri.trim();
    if u.is_empty() || u.len() > 512 || u.chars().any(char::is_whitespace) {
        return false;
    }
    u.starts_with("https://")
        || u.starts_with("http://127.0.0.1")
        || u.starts_with("http://localhost")
        || u.starts_with("cursor://")
        || u.starts_with("vscode://")
        || u.starts_with("antigravity://")
}

fn origin_from_headers(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("127.0.0.1:18080");
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");
    format!("{proto}://{host}")
}

/// `GET /.well-known/oauth-protected-resource`
pub async fn protected_resource_metadata(headers: HeaderMap) -> impl IntoResponse {
    let base = origin_from_headers(&headers);
    Json(serde_json::json!({
        "resource": format!("{base}/mcp"),
        "authorization_servers": [base],
        "bearer_methods_supported": ["header"],
        "scopes_supported": super::SCOPES,
    }))
}

/// `GET /.well-known/oauth-authorization-server`
pub async fn authorization_server_metadata(headers: HeaderMap) -> impl IntoResponse {
    let base = origin_from_headers(&headers);
    Json(serde_json::json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/mcp/oauth/authorize"),
        "token_endpoint": format!("{base}/mcp/oauth/token"),
        "registration_endpoint": format!("{base}/mcp/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": super::SCOPES,
    }))
}

#[derive(Deserialize)]
pub struct RegisterBody {
    #[serde(default)]
    pub client_name: Option<String>,
    #[serde(default)]
    pub redirect_uris: Vec<String>,
}

/// `POST /mcp/oauth/register` — RFC 7591 dynamic client registration.
pub async fn register_client(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
    Json(body): Json<RegisterBody>,
) -> impl IntoResponse {
    if body.redirect_uris.is_empty() || !body.redirect_uris.iter().all(|u| valid_redirect_uri(u)) {
        return crate::core::error::CarbonError::bad_request("invalid_redirect_uri")
            .into_response();
    }
    let client_id = format!("carbon-{}", rand_hex(8));
    let client = OAuthClient {
        client_id: client_id.clone(),
        client_name: body.client_name.unwrap_or_else(|| "MCP Client".to_string()),
        redirect_uris: body.redirect_uris.clone(),
    };
    state
        .oauth
        .clients
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(client_id.clone(), client.clone());
    (
        StatusCode::CREATED,
        Json(serde_json::json!({
            "client_id": client_id,
            "client_name": client.client_name,
            "redirect_uris": client.redirect_uris,
            "token_endpoint_auth_method": "none",
        })),
    )
        .into_response()
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `GET /mcp/oauth/authorize` — minimal operator consent form.
pub async fn authorize_get(
    axum::Extension(state_ext): axum::Extension<std::sync::Arc<super::McpState>>,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let client_id = q.get("client_id").cloned().unwrap_or_default();
    let redirect_uri = q.get("redirect_uri").cloned().unwrap_or_default();
    let state = q.get("state").cloned().unwrap_or_default();
    let challenge = q.get("code_challenge").cloned().unwrap_or_default();
    if !valid_redirect_uri(&redirect_uri) || challenge.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Html("<h3>Invalid OAuth request: valid redirect_uri and PKCE code_challenge required.</h3>".to_string()),
        )
            .into_response();
    }
    let cname = state_ext
        .oauth
        .clients
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&client_id)
        .map(|c| c.client_name.clone())
        .unwrap_or_else(|| client_id.clone());

    let html = format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>Authorize MCP Agent — Carbon Panel</title>
<style>body{{font-family:system-ui,sans-serif;background:#fafafa;color:#171717;display:grid;place-items:center;min-height:100vh;margin:0}}
.card{{background:#fff;border:1px solid #ebebeb;border-radius:12px;padding:28px;max-width:420px;width:90%;box-shadow:0 4px 24px rgba(0,0,0,.04)}}
button{{background:#171717;color:#fff;border:0;border-radius:8px;padding:10px 16px;font-weight:600;cursor:pointer;width:100%;margin-top:14px}}
label{{display:flex;gap:8px;align-items:center;font-size:13px;margin:6px 0}}</style></head>
<body><div class="card"><h2 style="margin-top:0">Authorize AI Agent</h2>
<p style="font-size:13px;color:#555"><strong>{}</strong> is requesting MCP access to Carbon Panel.</p>
<form method="POST" action="/mcp/oauth/authorize/approve">
<input type="hidden" name="client_id" value="{}">
<input type="hidden" name="redirect_uri" value="{}">
<input type="hidden" name="state" value="{}">
<input type="hidden" name="code_challenge" value="{}">
<label style="flex-direction:column;align-items:flex-start;margin-bottom:10px"><span><strong>Tool preset</strong> (smaller = smarter agent, fewer tokens)</span>
<select name="preset" style="width:100%;padding:8px;border:1px solid #ebebeb;border-radius:6px;font-size:13px">
<option value="launchpad" selected>Launchpad (~22 tools — deploy, DB, SSL, backups, undo)</option>
<option value="autopilot">Autopilot (zero-human GitHub + Cloudflare + VPS)</option>
<option value="observer">Observer (~18 tools — read-only diagnostics &amp; logs)</option>
<option value="deployer">Deployer (apps, containers, DBs, sites, backups, tunnels)</option>
<option value="files">Files (file editor, search, archives, undo)</option>
<option value="operator">Operator (full ops + security + shell)</option>
<option value="full">Full (all tools in granted scopes — highest context)</option>
</select></label>
<label><input type="checkbox" name="scope_read" value="1" checked> read (telemetry, logs, DB stats)</label>
<label><input type="checkbox" name="scope_files" value="1"> files (read/write/patch files)</label>
<label><input type="checkbox" name="scope_deploy" value="1" checked> deploy (stacks, deploys, DBs, backups)</label>
<label><input type="checkbox" name="scope_exec" value="1"> exec (shell commands — sandboxed in container by default)</label>
<label><input type="checkbox" name="require_approval" value="1" checked> Require operator approval for privileged calls</label>
<button type="submit">Approve Access</button></form></div></body></html>"#,
        escape_html(&cname),
        escape_html(&client_id),
        escape_html(&redirect_uri),
        escape_html(&state),
        escape_html(&challenge),
    );
    Html(html).into_response()
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex_str = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex_str, 16) {
                    out.push(v);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_form(body: &str) -> HashMap<String, String> {
    body.split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((url_decode(k), url_decode(v)))
        })
        .collect()
}

/// `POST /mcp/oauth/authorize/approve` — protected by panel cookie session!
pub async fn authorize_approve(
    axum::Extension(state_ext): axum::Extension<std::sync::Arc<super::McpState>>,
    body: String,
) -> impl IntoResponse {
    let f = parse_form(&body);
    let redirect_uri = f.get("redirect_uri").cloned().unwrap_or_default();
    if !valid_redirect_uri(&redirect_uri) {
        return (StatusCode::BAD_REQUEST, "invalid redirect_uri").into_response();
    }
    let mut scopes = Vec::new();
    if f.contains_key("scope_read") {
        scopes.push("read".to_string());
    }
    if f.contains_key("scope_files") {
        scopes.push("files".to_string());
    }
    if f.contains_key("scope_deploy") {
        scopes.push("deploy".to_string());
    }
    if f.contains_key("scope_exec") {
        scopes.push("exec".to_string());
    }
    if scopes.is_empty() {
        scopes.push("read".to_string());
    }
    let preset = f
        .get("preset")
        .map(|s| s.as_str())
        .and_then(|s| super::toolsets::normalize_preset(Some(s)).ok().flatten())
        .or_else(|| Some(super::toolsets::DEFAULT_PAIR_PRESET.to_string()));
    let code = rand_hex(16);
    {
        let mut list = state_ext
            .oauth
            .codes
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let now = now_secs();
        list.retain(|c| !c.used && c.expires_epoch > now);
        list.push(AuthCode {
            code: code.clone(),
            client_id: f.get("client_id").cloned().unwrap_or_default(),
            redirect_uri: redirect_uri.clone(),
            code_challenge: f.get("code_challenge").cloned().unwrap_or_default(),
            scopes,
            preset,
            require_approval: f.contains_key("require_approval"),
            expires_epoch: now + 60,
            used: false,
        });
    }
    let state = f.get("state").cloned().unwrap_or_default();
    let sep = if redirect_uri.contains('?') { "&" } else { "?" };
    let target = if state.is_empty() {
        format!("{redirect_uri}{sep}code={code}")
    } else {
        format!("{redirect_uri}{sep}code={code}&state={state}")
    };
    Redirect::to(&target).into_response()
}

/// `POST /mcp/oauth/token` — exchanges PKCE-verified authorization code for a
/// real hashed `TokenStore` bearer token.
pub async fn token_exchange(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
    body: String,
) -> impl IntoResponse {
    let f = parse_form(&body);
    if f.get("grant_type").map(|s| s.as_str()) != Some("authorization_code") {
        return crate::core::error::CarbonError::bad_request("unsupported_grant_type")
            .into_response();
    }
    let code_param = f.get("code").map(|s| s.as_str()).unwrap_or("");
    let redirect_uri = f.get("redirect_uri").map(|s| s.as_str()).unwrap_or("");
    let code_verifier = f.get("code_verifier").map(|s| s.as_str()).unwrap_or("");
    let now = now_secs();
    let matched = {
        let mut list = state.oauth.codes.lock().unwrap_or_else(|e| e.into_inner());
        let mut found = None;
        for c in list.iter_mut() {
            if !c.used && c.expires_epoch >= now && c.code == code_param {
                c.used = true;
                found = Some(c.clone());
                break;
            }
        }
        found
    };
    let Some(auth_code) = matched else {
        return crate::core::error::CarbonError::bad_request("invalid_grant").into_response();
    };
    if !redirect_uri.is_empty() && redirect_uri != auth_code.redirect_uri {
        return crate::core::error::CarbonError::bad_request("redirect_uri_mismatch")
            .into_response();
    }
    if !verify_pkce_s256(code_verifier, &auth_code.code_challenge) {
        return crate::core::error::CarbonError::bad_request("invalid_code_verifier")
            .into_response();
    }
    let name = format!(
        "oauth-{}",
        auth_code.client_id.chars().take(12).collect::<String>()
    );
    match state.tokens.create_with_profile(
        &name,
        auth_code.scopes.clone(),
        None,
        auth_code.require_approval,
        auth_code.preset.clone(),
        Vec::new(),
    ) {
        Ok((record, token)) => {
            crate::features::observability::activity::record(
                "mcp.oauth.token",
                &format!(
                    "issued OAuth token '{}' ({}, preset={})",
                    record.name,
                    record.display,
                    record.preset.as_deref().unwrap_or("full")
                ),
                "ok",
            );
            Json(serde_json::json!({
                "access_token": token,
                "token_type": "Bearer",
                "scope": auth_code.scopes.join(" "),
                "preset": record.preset,
            }))
            .into_response()
        }
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_s256_rfc7636_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(verify_pkce_s256(verifier, challenge));
        assert!(!verify_pkce_s256(verifier, "wrong"));
        assert!(!verify_pkce_s256("short", challenge));
    }

    #[test]
    fn redirect_uri_validation() {
        assert!(valid_redirect_uri("http://127.0.0.1:4321/cb"));
        assert!(valid_redirect_uri(
            "https://claude.ai/api/mcp/auth_callback"
        ));
        assert!(valid_redirect_uri("cursor://anysphere.cursor/oauth"));
        assert!(!valid_redirect_uri("javascript:alert(1)"));
        assert!(!valid_redirect_uri("http://evil.example.com/cb"));
    }
}
