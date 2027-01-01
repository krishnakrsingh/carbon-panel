//! One-command Magic Pairing for MCP clients (Antigravity, Claude Code,
//! OpenCode, Cursor). Generates a single-use CSPRNG 6-char code (5-min TTL)
//! and serves a clean POSIX bootstrap script that exchanges it for a real
//! scoped bearer token and merges it into the user's MCP config with a `.bak`.

use axum::{
    extract::Query,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Mutex};

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const PAIR_TTL_SECS: u64 = 300;

#[derive(Clone)]
struct PendingPair {
    code_hash: String,
    name: String,
    scopes: Vec<String>,
    expires_days: Option<u64>,
    require_approval: bool,
    preset: Option<String>,
    toolsets: Vec<String>,
    workspace_root: Option<String>,
    expires_epoch: u64,
    used: bool,
}

type ConsumedPair = (
    String,
    Vec<String>,
    Option<u64>,
    bool,
    Option<String>,
    Vec<String>,
    Option<String>,
);

/// Per-`McpState` store of pending single-use magic pairing codes.
#[derive(Default)]
pub struct PairStore {
    pairs: Mutex<Vec<PendingPair>>,
}

impl PairStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn consume(&self, code: &str) -> Option<ConsumedPair> {
        let target = hash_code(code);
        let now = now_secs();
        let mut list = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
        for p in list.iter_mut() {
            if !p.used && p.expires_epoch >= now && p.code_hash == target {
                p.used = true;
                return Some((
                    p.name.clone(),
                    p.scopes.clone(),
                    p.expires_days,
                    p.require_approval,
                    p.preset.clone(),
                    p.toolsets.clone(),
                    p.workspace_root.clone(),
                ));
            }
        }
        None
    }
}

use crate::core::time::now_secs;

fn hash_code(code: &str) -> String {
    let norm: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let mut h = Sha256::new();
    h.update(norm.as_bytes());
    hex::encode(h.finalize())
}

pub fn generate_pair_code() -> String {
    let mut b = [0u8; 6];
    OsRng.fill_bytes(&mut b);
    let chars: Vec<char> = b
        .iter()
        .map(|x| CODE_ALPHABET[(*x as usize) % CODE_ALPHABET.len()] as char)
        .collect();
    format!(
        "{}{}{}-{}{}{}",
        chars[0], chars[1], chars[2], chars[3], chars[4], chars[5]
    )
}

#[derive(Deserialize)]
pub struct CreatePairBody {
    #[serde(default = "default_pair_name")]
    pub name: String,
    #[serde(default = "default_pair_scopes")]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub expires_days: Option<u64>,
    #[serde(default)]
    pub require_approval: Option<bool>,
    #[serde(default = "default_pair_preset")]
    pub preset: Option<String>,
    #[serde(default)]
    pub toolsets: Vec<String>,
    /// Optional per-token workspace root (confines file tools and the
    /// default container sandbox for exec tools).
    #[serde(default)]
    pub workspace_root: Option<String>,
}

fn default_pair_preset() -> Option<String> {
    Some(super::toolsets::DEFAULT_PAIR_PRESET.to_string())
}

fn default_pair_name() -> String {
    "paired-agent".to_string()
}
fn default_pair_scopes() -> Vec<String> {
    vec![
        "read".to_string(),
        "deploy".to_string(),
        "files".to_string(),
    ]
}

#[derive(Serialize)]
pub struct PairResponse {
    pub code: String,
    pub expires_epoch: u64,
    pub setup_command: String,
    pub scopes: Vec<String>,
    pub require_approval: bool,
    pub preset: Option<String>,
    pub toolsets: Vec<String>,
    pub workspace_root: Option<String>,
    /// True when `setup_command`/OAuth metadata use the operator-configured
    /// `public_url` instead of the request Host header (which is usually
    /// loopback when the panel is reached through an SSH tunnel).
    pub public_url_configured: bool,
}

/// Operator-configured external origin (`https://panel.example.com`), if set.
fn configured_public_url(state: &super::McpState) -> Option<String> {
    let cfg = state.auth.config.lock().unwrap_or_else(|e| e.into_inner());
    cfg.public_url
        .as_deref()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
}

/// Best-effort origin derived from the request (Host + X-Forwarded-Proto).
fn request_base(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("127.0.0.1:18080");
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim())
        .filter(|s| *s == "http" || *s == "https")
        .unwrap_or("http");
    format!("{proto}://{host}")
}

/// Pure base-URL resolver: configured `public_url` wins over request headers.
fn resolve_base(configured: Option<&str>, headers: &HeaderMap) -> (String, bool) {
    match configured
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty())
    {
        Some(url) => (url.to_string(), true),
        None => (request_base(headers), false),
    }
}

/// Public origin used in copy-paste pairing commands and MCP endpoints.
/// Prefers the operator-configured `public_url` so commands printed while the
/// operator is on an SSH-forwarded `127.0.0.1:18080` tab still work on the
/// machine where the agent runs.
pub fn resolve_public_base(state: &super::McpState, headers: &HeaderMap) -> (String, bool) {
    let configured = configured_public_url(state);
    resolve_base(configured.as_deref(), headers)
}

pub async fn create_pair(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
    headers: HeaderMap,
    Json(body): Json<CreatePairBody>,
) -> impl IntoResponse {
    let preset = match super::toolsets::normalize_preset(body.preset.as_deref()) {
        Ok(p) => p,
        Err(e) => return crate::core::error::CarbonError::bad_request(e).into_response(),
    };
    let toolsets = match super::toolsets::clean_toolsets(body.toolsets) {
        Ok(t) => t,
        Err(e) => return crate::core::error::CarbonError::bad_request(e).into_response(),
    };
    let workspace_root = match super::tokens::clean_workspace_root(body.workspace_root) {
        Ok(w) => w,
        Err(e) => return crate::core::error::CarbonError::bad_request(e).into_response(),
    };
    let code = generate_pair_code();
    let now = now_secs();
    let expires_epoch = now + PAIR_TTL_SECS;
    let require_approval =
        super::tokens::resolve_require_approval(&body.scopes, body.require_approval);
    {
        let mut list = state.pair.pairs.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|p| !p.used && p.expires_epoch > now);
        if list.len() > 20 {
            let drop_n = list.len() - 20;
            list.drain(0..drop_n);
        }
        list.push(PendingPair {
            code_hash: hash_code(&code),
            name: body.name.trim().to_string(),
            scopes: body.scopes.clone(),
            expires_days: body.expires_days,
            require_approval,
            preset: preset.clone(),
            toolsets: toolsets.clone(),
            workspace_root: workspace_root.clone(),
            expires_epoch,
            used: false,
        });
    }
    let (base, public_url_configured) = resolve_public_base(&state, &headers);
    let setup_command = format!("curl -fsSL \"{base}/mcp/setup.sh?code={code}\" | bash");
    crate::features::observability::activity::record(
        "mcp.pair.create",
        &format!(
            "created 5-min pairing code for '{}' (preset={})",
            body.name.trim(),
            preset.as_deref().unwrap_or("full")
        ),
        "ok",
    );
    Json(PairResponse {
        code,
        expires_epoch,
        setup_command,
        scopes: body.scopes,
        require_approval,
        preset,
        toolsets,
        workspace_root,
        public_url_configured,
    })
    .into_response()
}

#[derive(Deserialize)]
pub struct ExchangeBody {
    pub code: String,
}

pub async fn exchange_pair(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
    headers: HeaderMap,
    Json(body): Json<ExchangeBody>,
) -> impl IntoResponse {
    let Some((name, scopes, days, require_approval, preset, toolsets, workspace_root)) =
        state.pair.consume(&body.code)
    else {
        return crate::core::error::CarbonError::unauthorized(
            "invalid, expired, or already-used pairing code",
        )
        .into_response();
    };
    let expires = super::TokenStore::expiry_from_days(days);
    match state.tokens.create_with_profile_in_workspace(
        &name,
        scopes,
        expires,
        require_approval,
        preset,
        toolsets,
        workspace_root,
    ) {
        Ok((record, token)) => {
            let (base, _) = resolve_public_base(&state, &headers);
            crate::features::observability::activity::record(
                "mcp.pair.exchange",
                &format!(
                    "paired MCP agent '{}' ({}, preset={})",
                    record.name,
                    record.display,
                    record.preset.as_deref().unwrap_or("full")
                ),
                "ok",
            );
            Json(serde_json::json!({
                "endpoint": format!("{base}/mcp"),
                "token": token,
                "name": record.name,
                "scopes": record.scopes,
                "preset": record.preset,
                "toolsets": record.toolsets,
                "workspace_root": record.workspace_root,
                "require_approval": record.require_approval,
            }))
            .into_response()
        }
        Err(e) => crate::core::error::CarbonError::bad_request(e).into_response(),
    }
}

pub fn render_setup_script(base_url: &str, code: &str) -> String {
    let safe_code: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let safe_base: String = base_url
        .chars()
        .filter(|c| !matches!(c, '"' | '\'' | '$' | '`' | ';' | '\n' | '\r'))
        .collect();
    format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
BASE="{safe_base}"
CODE="{safe_code}"
echo "Pairing with Carbon Panel at $BASE..."
RESP="$(curl -fsSL -X POST -H "Content-Type: application/json" -d "{{\"code\":\"$CODE\"}}" "$BASE/mcp/pair/exchange")"
ENDPOINT="$(printf '%s' "$RESP" | python3 -c 'import sys,json; print(json.load(sys.stdin)["endpoint"])')"
TOKEN="$(printf '%s' "$RESP" | python3 -c 'import sys,json; print(json.load(sys.stdin)["token"])')"
PRESET="$(printf '%s' "$RESP" | python3 -c 'import sys,json; print(json.load(sys.stdin).get("preset") or "full")')"

merge_cfg() {{
  local file="$1" key="$2" url_field="$3" extra_type="$4"
  mkdir -p "$(dirname "$file")"
  [ -f "$file" ] && cp "$file" "$file.bak"
  python3 - "$file" "$key" "$url_field" "$extra_type" "$ENDPOINT" "$TOKEN" <<'PY'
import json, os, sys
path, key, url_field, extra_type, ep, tok = sys.argv[1:]
data = {{}}
if os.path.exists(path):
    try:
        with open(path) as f: data = json.load(f)
    except Exception: data = {{}}
entry = {{
    url_field: ep,
    "headers": {{"Authorization": f"Bearer {{tok}}"}}
}}
if extra_type:
    entry["type"] = extra_type
data.setdefault(key, {{}})["carbon"] = entry
with open(path, "w") as f: json.dump(data, f, indent=2)
print(f"  ✓ Updated {{path}} (backup: {{path}}.bak)")
PY
}}

# Auto-detect installed MCP clients and merge cleanly (with .bak backup).
[ -d "$HOME/.gemini" ] && merge_cfg "$HOME/.gemini/config/mcp_config.json" "mcpServers" "serverUrl" "" || true
[ -d "$HOME/.cursor" ] && merge_cfg "$HOME/.cursor/mcp.json" "mcpServers" "url" "" || true
[ -d "$HOME/.codeium/windsurf" ] && merge_cfg "$HOME/.codeium/windsurf/mcp_config.json" "mcpServers" "serverUrl" "" || true
[ -f "$HOME/.claude.json" ] && merge_cfg "$HOME/.claude.json" "mcpServers" "url" "http" || true
[ -d "$HOME/.vscode" ] && merge_cfg "$HOME/.vscode/mcp.json" "servers" "url" "http" || true
[ -f "$HOME/.config/opencode/opencode.json" ] && merge_cfg "$HOME/.config/opencode/opencode.json" "mcp" "url" "remote" || true
[ -f "$HOME/.opencode.json" ] && merge_cfg "$HOME/.opencode.json" "mcp" "url" "remote" || true
# OpenAI Codex CLI uses TOML (~/.codex/config.toml); append a managed block
# only when no carbon server is configured yet (duplicate tables are invalid).
if [ -d "$HOME/.codex" ] && ! grep -q "mcp_servers.carbon" "$HOME/.codex/config.toml" 2>/dev/null; then
  mkdir -p "$HOME/.codex"
  [ -f "$HOME/.codex/config.toml" ] && cp "$HOME/.codex/config.toml" "$HOME/.codex/config.toml.bak"
  printf '\n# BEGIN carbon-pair\n[mcp_servers.carbon]\nurl = "%s"\n\n[mcp_servers.carbon.http_headers]\nAuthorization = "Bearer %s"\n# END carbon-pair\n' "$ENDPOINT" "$TOKEN" >> "$HOME/.codex/config.toml"
  echo "  ✓ Updated $HOME/.codex/config.toml (backup: config.toml.bak)"
fi
echo "✓ Carbon MCP paired! Endpoint: $ENDPOINT (preset: $PRESET)"
echo "  (Restart your agent client to load the carbon MCP server.)"
"#
    )
}

pub async fn setup_script(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let code = q.get("code").map(|s| s.trim()).unwrap_or("");
    let (base, _) = resolve_public_base(&state, &headers);
    let script = render_setup_script(&base, code);
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")],
        script,
    )
}

/// Internal self-test returning endpoint readiness, visible tool count & auth state.
pub async fn test_endpoint(
    axum::Extension(st): axum::Extension<std::sync::Arc<super::McpState>>,
) -> impl IntoResponse {
    Json(serde_json::json!({
        "ok": true,
        "endpoint": "/mcp",
        "transport": "streamable-http",
        "paused_all": super::policy::is_globally_paused(),
        "active_tokens": st.tokens.list().iter().filter(|t| t.is_active()).count(),
        "live_sessions": st.sessions.list_sessions().len(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_code_is_single_use_and_case_insensitive() {
        let store = PairStore::new();
        let code = generate_pair_code();
        assert_eq!(code.len(), 7);
        {
            let mut list = store.pairs.lock().unwrap_or_else(|e| e.into_inner());
            list.push(PendingPair {
                code_hash: hash_code(&code),
                name: "test".into(),
                scopes: vec!["read".into()],
                expires_days: None,
                require_approval: true,
                preset: Some("launchpad".into()),
                toolsets: Vec::new(),
                workspace_root: None,
                expires_epoch: now_secs() + 60,
                used: false,
            });
        }
        let consumed = store.consume(&code.to_lowercase()).expect("should consume");
        assert_eq!(consumed.4.as_deref(), Some("launchpad"));
        assert_eq!(consumed.6, None);
        assert!(store.consume(&code).is_none());
    }

    #[test]
    fn pairing_code_carries_workspace_root_to_exchange() {
        let store = PairStore::new();
        let code = generate_pair_code();
        {
            let mut list = store.pairs.lock().unwrap_or_else(|e| e.into_inner());
            list.push(PendingPair {
                code_hash: hash_code(&code),
                name: "op-agent".into(),
                scopes: vec!["read".into(), "exec".into()],
                expires_days: None,
                require_approval: true,
                preset: Some("operator".into()),
                toolsets: Vec::new(),
                workspace_root: Some("/srv/my-app".into()),
                expires_epoch: now_secs() + 60,
                used: false,
            });
        }
        let consumed = store.consume(&code).expect("should consume");
        assert_eq!(consumed.6.as_deref(), Some("/srv/my-app"));
        assert!(store.consume(&code).is_none());
    }

    #[test]
    fn configured_public_url_overrides_loopback_host_header() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "127.0.0.1:18080".parse().unwrap());
        headers.insert("x-forwarded-proto", "http".parse().unwrap());

        let (base, configured) = resolve_base(Some("https://panel.example.com/"), &headers);
        assert_eq!(base, "https://panel.example.com");
        assert!(configured);

        // Empty/whitespace public_url falls back to the request origin.
        let (base, configured) = resolve_base(Some("   "), &headers);
        assert_eq!(base, "http://127.0.0.1:18080");
        assert!(!configured);

        // Header fallback honours X-Forwarded-Proto only for http/https.
        let mut proxied = HeaderMap::new();
        proxied.insert(header::HOST, "panel.example.com".parse().unwrap());
        proxied.insert("x-forwarded-proto", "https".parse().unwrap());
        assert_eq!(
            resolve_base(None, &proxied),
            ("https://panel.example.com".to_string(), false)
        );
        proxied.insert("x-forwarded-proto", "javascript".parse().unwrap());
        assert_eq!(
            resolve_base(None, &proxied),
            ("http://panel.example.com".to_string(), false)
        );
    }

    #[test]
    fn setup_script_detects_major_vibecoder_clients() {
        let s = render_setup_script("https://panel.example.com", "ABC-123");
        assert!(s.contains(".gemini/config/mcp_config.json"));
        assert!(s.contains(".cursor/mcp.json"));
        assert!(s.contains(".codeium/windsurf/mcp_config.json"));
        assert!(s.contains(".claude.json"));
        assert!(s.contains(".vscode/mcp.json"));
        assert!(s.contains(".config/opencode/opencode.json"));
        assert!(s.contains("\"mcp\""));
        assert!(s.contains(".codex/config.toml"));
        assert!(s.contains("[mcp_servers.carbon]"));
        assert!(s.contains("mcp_servers.carbon.http_headers"));
        // The token/code are interpolated, never left as placeholders.
        assert!(s.contains("ABC-123"));
        assert!(s.contains("https://panel.example.com"));
    }

    #[cfg(unix)]
    #[test]
    fn setup_script_is_valid_bash() {
        let s = render_setup_script("http://127.0.0.1:18080", "ABC-123");
        let dir = std::env::temp_dir().join(format!("carbon-pair-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("setup.sh");
        std::fs::write(&path, s).unwrap();
        let out = std::process::Command::new("bash")
            .args(["-n", path.to_string_lossy().as_ref()])
            .output()
            .expect("bash available");
        assert!(
            out.status.success(),
            "bash -n failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
