//! 1-Click GitHub App Manifest Flow (Coolify / Dokploy style).
//!
//! Zero token pasting, zero pre-registered OAuth Client ID:
//!   1. UI fetches `/api/github/app/manifest` and submits a standard POST form
//!      to `https://github.com/settings/apps/new`.
//!   2. User clicks ONE button ("Create GitHub App") on GitHub.
//!   3. GitHub redirects back to `/api/github/app/callback?code=...&state=...`.
//!   4. Carbon converts the manifest code into a private GitHub App (App ID,
//!      RSA PEM, webhook secret), saves it at `0600`, and redirects to
//!      `https://github.com/apps/{slug}/installations/new` to pick repos.
//!   5. GitHub redirects to `/api/github/app/setup?installation_id=...`, which
//!      mints a short-lived installation token (RS256 JWT via `openssl`) and
//!      activates the panel's shared GitHub connection (`auth_kind="app"`).

use axum::{
    extract::Query as AxumQuery,
    http::{header, HeaderMap},
    response::{IntoResponse, Redirect},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf};

use super::github::{self, GitHubConfig};
use crate::core::error::CarbonError;
use crate::core::exec::{http_json_request, redact_secret, run_bounded_opts};
use crate::core::time::now_secs;
use crate::features::identity::auth::{constant_time_eq, random_hex};
use crate::features::observability::activity;

const STATE_TTL_SECS: u64 = 600;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitHubAppConfig {
    pub app_id: u64,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(with = "crate::core::secrets::sealed_string")]
    pub pem: String,
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub webhook_secret: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub installation_id: Option<u64>,
    #[serde(default)]
    pub account_login: Option<String>,
    #[serde(default)]
    pub created_epoch: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PendingState {
    state: String,
    expires_epoch: u64,
}

fn app_path() -> PathBuf {
    crate::platform::paths::config_file("github-app.json")
}

fn state_path() -> PathBuf {
    crate::platform::paths::config_file("github-app-state.json")
}

pub fn load_app_config() -> Option<GitHubAppConfig> {
    crate::store::state_db::load("github-app", &app_path())
}

pub fn save_app_config(cfg: &GitHubAppConfig) -> Result<(), String> {
    crate::store::state_db::save("github-app", &app_path(), cfg)
}

fn save_pending_state(state: &str) -> Result<(), String> {
    let mut list: Vec<PendingState> =
        crate::store::state_db::load("github-app-state", &state_path()).unwrap_or_default();
    let now = now_secs();
    list.retain(|s| s.expires_epoch > now);
    list.push(PendingState {
        state: state.to_string(),
        expires_epoch: now + STATE_TTL_SECS,
    });
    if list.len() > 20 {
        let drop_n = list.len() - 20;
        list.drain(0..drop_n);
    }
    crate::store::state_db::save("github-app-state", &state_path(), &list)
}

fn consume_pending_state(state: &str) -> bool {
    let mut list: Vec<PendingState> =
        crate::store::state_db::load("github-app-state", &state_path()).unwrap_or_default();
    let now = now_secs();
    let idx = list.iter().position(|s| {
        s.expires_epoch >= now && constant_time_eq(s.state.as_bytes(), state.as_bytes())
    });
    let Some(i) = idx else {
        return false;
    };
    list.remove(i);
    list.retain(|s| s.expires_epoch > now);
    let _ = crate::store::state_db::save("github-app-state", &state_path(), &list);
    true
}

fn base64url(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(T[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(T[(n & 63) as usize] as char);
        }
    }
    out
}

/// Build the GitHub App Manifest JSON for 1-click app creation.
pub fn build_app_manifest(origin: &str, app_name: &str) -> Value {
    let base = origin.trim().trim_end_matches('/');
    let mut m = json!({
        "name": app_name,
        "url": base,
        "redirect_url": format!("{base}/api/github/app/callback"),
        "setup_url": format!("{base}/api/github/app/setup"),
        "setup_on_update": true,
        "public": false,
        "default_permissions": {
            "contents": "read",
            "metadata": "read",
            "pull_requests": "write"
        },
        "default_events": ["push", "pull_request"]
    });
    // GitHub requires HTTPS (or reachable URL) for active webhooks.
    if base.starts_with("https://") {
        m["hook_attributes"] = json!({
            "url": format!("{base}/api/hooks/github-app"),
            "active": true
        });
    } else {
        m["hook_attributes"] = json!({
            "url": "https://example.invalid/carbon-webhook",
            "active": false
        });
    }
    m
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

/// Mint an RS256 GitHub App JWT using `openssl dgst -sha256 -sign` via `core::exec`.
async fn sign_app_jwt(app_id: u64, pem: &str) -> Result<String, String> {
    let now = now_secs();
    let header_b64 = base64url(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = json!({
        "iat": now.saturating_sub(60),
        "exp": now + 540,
        "iss": app_id,
    });
    let claims_b64 = base64url(claims.to_string().as_bytes());
    let signing_input = format!("{header_b64}.{claims_b64}");

    let tmp_key = std::env::temp_dir().join(format!("carbon-gh-key-{}.pem", random_hex(6)));
    let tmp_sig = std::env::temp_dir().join(format!("carbon-gh-sig-{}.bin", random_hex(6)));
    crate::platform::paths::atomic_write(&tmp_key, pem).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_key, std::fs::Permissions::from_mode(0o600));
    }
    let (ok, _, stderr) = run_bounded_opts(
        "openssl",
        &[
            "dgst".to_string(),
            "-sha256".to_string(),
            "-sign".to_string(),
            tmp_key.to_string_lossy().into_owned(),
            "-out".to_string(),
            tmp_sig.to_string_lossy().into_owned(),
        ],
        None,
        &[],
        Some(signing_input.as_bytes()),
        10,
        8 * 1024,
    )
    .await?;
    let sig_bytes = std::fs::read(&tmp_sig);
    let _ = std::fs::remove_file(&tmp_key);
    let _ = std::fs::remove_file(&tmp_sig);
    if !ok {
        return Err(format!("openssl RS256 signing failed: {}", stderr.trim()));
    }
    let sig = sig_bytes.map_err(|e| format!("failed to read signature: {e}"))?;
    Ok(format!("{signing_input}.{}", base64url(&sig)))
}

/// Exchange the saved GitHub App installation ID for a fresh installation token.
pub async fn refresh_installation_token() -> Result<github::GitHubStatus, String> {
    let app = load_app_config().ok_or_else(|| "GitHub App is not configured yet".to_string())?;
    let inst_id = app.installation_id.ok_or_else(|| {
        "GitHub App is created, but not installed on any account/repos yet".to_string()
    })?;
    let jwt = sign_app_jwt(app.app_id, &app.pem).await?;
    let url = format!(
        "{}/app/installations/{inst_id}/access_tokens",
        github::api_base()
    );
    let auth = format!("Bearer {jwt}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Accept", "application/vnd.github+json"),
        ("User-Agent", "carbon-panel"),
        ("X-GitHub-Api-Version", "2022-11-28"),
    ];
    let (code, val) = http_json_request("POST", &url, &headers, None, 15)
        .await
        .map_err(|e| redact_secret(&e, &jwt))?;
    if code >= 400 {
        return Err(redact_secret(
            &format!("GitHub installation token HTTP {code}: {val}"),
            &jwt,
        ));
    }
    let token = val
        .get("token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "GitHub response missing installation token".to_string())?
        .to_string();
    let cfg = GitHubConfig {
        access_token: token,
        username: app
            .account_login
            .clone()
            .unwrap_or_else(|| app.slug.clone()),
        avatar_url: String::new(),
        auth_kind: "github-app".to_string(),
        client_id: Some(app.client_id.clone()),
        connected_epoch: now_secs(),
    };
    github::save_github_config(&cfg)?;
    Ok(github::public_status(Some(&cfg)))
}

// ---------- REST Handlers ----------

pub async fn get_app_status() -> impl IntoResponse {
    match load_app_config() {
        Some(a) => Json(json!({
            "configured": true,
            "app_id": a.app_id,
            "slug": a.slug,
            "name": a.name,
            "html_url": a.html_url,
            "installation_id": a.installation_id,
            "account_login": a.account_login,
            "install_url": format!("{}/apps/{}/installations/new", github::oauth_base(), a.slug),
        })),
        None => Json(json!({ "configured": false })),
    }
}

pub async fn get_manifest(headers: HeaderMap) -> impl IntoResponse {
    let origin = origin_from_headers(&headers);
    let state = random_hex(16);
    if let Err(e) = save_pending_state(&state) {
        return CarbonError::internal(e).into_response();
    }
    let app_name = format!("carbon-panel-{}", random_hex(3));
    let manifest = build_app_manifest(&origin, &app_name);
    let action_url = format!("{}/settings/apps/new?state={state}", github::oauth_base());
    Json(json!({
        "action_url": action_url,
        "manifest_json": manifest.to_string(),
        "state": state,
        "app_name": app_name,
    }))
    .into_response()
}

pub async fn manifest_callback(
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> impl IntoResponse {
    let code = q.get("code").map(String::as_str).unwrap_or("");
    let state = q.get("state").map(String::as_str).unwrap_or("");
    if code.is_empty() || !consume_pending_state(state) {
        return Redirect::to("/deploys?github=state_error").into_response();
    }
    let url = format!("{}/app-manifests/{code}/conversions", github::api_base());
    let headers = [
        ("Accept", "application/vnd.github+json"),
        ("User-Agent", "carbon-panel"),
        ("X-GitHub-Api-Version", "2022-11-28"),
    ];
    let (http_code, val) = match http_json_request("POST", &url, &headers, None, 15).await {
        Ok(r) => r,
        Err(_) => return Redirect::to("/deploys?github=convert_error").into_response(),
    };
    if http_code >= 400 {
        return Redirect::to("/deploys?github=convert_error").into_response();
    }
    let Some(app_id) = val.get("id").and_then(|v| v.as_u64()) else {
        return Redirect::to("/deploys?github=convert_error").into_response();
    };
    let slug = val
        .get("slug")
        .and_then(|v| v.as_str())
        .unwrap_or("carbon-panel")
        .to_string();
    let cfg = GitHubAppConfig {
        app_id,
        slug: slug.clone(),
        name: val
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&slug)
            .to_string(),
        html_url: val
            .get("html_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        pem: val
            .get("pem")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        webhook_secret: val
            .get("webhook_secret")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        client_id: val
            .get("client_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        installation_id: None,
        account_login: None,
        created_epoch: now_secs(),
    };
    if save_app_config(&cfg).is_err() {
        return Redirect::to("/deploys?github=save_error").into_response();
    }
    activity::record(
        "github.app.created",
        &format!("created GitHub App '{slug}' (id={app_id}) via manifest"),
        "ok",
    );
    let install_url = format!("{}/apps/{slug}/installations/new", github::oauth_base());
    Redirect::to(&install_url).into_response()
}

pub async fn app_setup(AxumQuery(q): AxumQuery<HashMap<String, String>>) -> impl IntoResponse {
    let inst_id: Option<u64> = q.get("installation_id").and_then(|v| v.parse().ok());
    let (Some(id), Some(mut app)) = (inst_id, load_app_config()) else {
        return Redirect::to("/deploys?github=setup_error").into_response();
    };
    app.installation_id = Some(id);
    let _ = save_app_config(&app);
    match refresh_installation_token().await {
        Ok(st) => {
            activity::record(
                "github.app.installed",
                &format!(
                    "installed GitHub App '{}' (installation_id={id}, user={})",
                    app.slug,
                    st.username.as_deref().unwrap_or("unknown")
                ),
                "ok",
            );
            Redirect::to("/deploys?github=connected").into_response()
        }
        Err(_) => Redirect::to("/deploys?github=token_error").into_response(),
    }
}

pub async fn refresh_handler() -> impl IntoResponse {
    match refresh_installation_token().await {
        Ok(st) => Json(st).into_response(),
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_includes_redirect_and_permissions() {
        let m = build_app_manifest("https://panel.example.com/", "carbon-test");
        assert_eq!(m["name"], "carbon-test");
        assert_eq!(
            m["redirect_url"],
            "https://panel.example.com/api/github/app/callback"
        );
        assert_eq!(
            m["setup_url"],
            "https://panel.example.com/api/github/app/setup"
        );
        assert_eq!(m["public"], false);
        assert_eq!(m["hook_attributes"]["active"], true);
        assert_eq!(m["default_permissions"]["contents"], "read");

        let local = build_app_manifest("http://127.0.0.1:18080", "carbon-local");
        assert_eq!(local["hook_attributes"]["active"], false);
    }

    #[test]
    fn base64url_strips_padding_and_uses_url_safe_chars() {
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
    }
}
