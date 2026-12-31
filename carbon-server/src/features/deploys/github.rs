//! First-class GitHub integration (PAT + optional OAuth Device Flow).
//!
//! Stores the operator's GitHub credential write-only in `state.redb`
//! (`"github"`) with a `0600` JSON mirror (`github.json`). Status endpoints
//! never expose `access_token`. Outbound requests share
//! `crate::core::exec::http_json_request` (stdin-configured `curl`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

use crate::core::exec::{http_json_request, redact_secret};
use crate::core::time::now_secs;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitHubConfig {
    #[serde(with = "crate::core::secrets::sealed_string")]
    pub access_token: String,
    pub username: String,
    #[serde(default)]
    pub avatar_url: String,
    /// `"pat"` or `"device"`.
    #[serde(default = "default_auth_kind")]
    pub auth_kind: String,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub connected_epoch: u64,
}

fn default_auth_kind() -> String {
    "pat".to_string()
}

#[derive(Clone, Debug, Serialize)]
pub struct GitHubStatus {
    pub connected: bool,
    pub username: Option<String>,
    pub avatar_url: Option<String>,
    pub auth_kind: Option<String>,
    pub connected_epoch: Option<u64>,
    pub has_token: bool,
}

fn github_path() -> PathBuf {
    crate::platform::paths::config_file("github.json")
}

pub fn api_base() -> String {
    std::env::var("CARBON_GITHUB_API_BASE")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "https://api.github.com".to_string())
}

pub fn oauth_base() -> String {
    std::env::var("CARBON_GITHUB_OAUTH_BASE")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "https://github.com".to_string())
}

pub fn save_github_config(cfg: &GitHubConfig) -> Result<(), String> {
    crate::store::state_db::save("github", &github_path(), cfg)
}

pub fn clear_github_config() -> Result<(), String> {
    let empty = GitHubConfig {
        access_token: String::new(),
        username: String::new(),
        avatar_url: String::new(),
        auth_kind: String::new(),
        client_id: None,
        connected_epoch: 0,
    };
    save_github_config(&empty)
}

pub fn load_github_config() -> Option<GitHubConfig> {
    crate::store::state_db::load::<GitHubConfig>("github", &github_path())
        .filter(|c| !c.access_token.is_empty())
}

/// Safe public status payload — NEVER includes `access_token`.
pub fn public_status(cfg: Option<&GitHubConfig>) -> GitHubStatus {
    match cfg {
        Some(c) if !c.access_token.is_empty() => GitHubStatus {
            connected: true,
            username: Some(c.username.clone()),
            avatar_url: Some(c.avatar_url.clone()),
            auth_kind: Some(c.auth_kind.clone()),
            connected_epoch: Some(c.connected_epoch),
            has_token: true,
        },
        _ => GitHubStatus {
            connected: false,
            username: None,
            avatar_url: None,
            auth_kind: None,
            connected_epoch: None,
            has_token: false,
        },
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Build process-local `GIT_CONFIG_*` env vars to authenticate HTTPS clones
/// and fetches from `github.com` without writing secrets to `.git/config`.
pub fn github_git_env_for(repo_url: &str, cfg: Option<&GitHubConfig>) -> Vec<(String, String)> {
    let low = repo_url.trim().to_ascii_lowercase();
    if !low.starts_with("https://github.com/") {
        return Vec::new();
    }
    let Some(c) = cfg.filter(|c| !c.access_token.is_empty()) else {
        return Vec::new();
    };
    let basic = base64_encode(format!("x-access-token:{}", c.access_token).as_bytes());
    vec![
        ("GIT_CONFIG_COUNT".to_string(), "1".to_string()),
        (
            "GIT_CONFIG_KEY_0".to_string(),
            "http.https://github.com/.extraheader".to_string(),
        ),
        (
            "GIT_CONFIG_VALUE_0".to_string(),
            format!("AUTHORIZATION: basic {basic}"),
        ),
    ]
}

pub fn github_git_env(repo_url: &str) -> Vec<(String, String)> {
    github_git_env_for(repo_url, load_github_config().as_ref())
}

/// Normalize `"owner/repo"` shorthand or full GitHub HTTPS/SSH URLs.
pub fn normalize_repo_url(input: &str) -> String {
    let s = input.trim();
    if s.starts_with("https://") || s.starts_with("git@") {
        return s.to_string();
    }
    if let Some((owner, repo)) = parse_github_owner_repo(s) {
        return format!("https://github.com/{owner}/{repo}.git");
    }
    s.to_string()
}

/// Parse `(owner, repo)` from `owner/repo`, `https://github.com/owner/repo(.git)`,
/// or `git@github.com:owner/repo(.git)`.
pub fn parse_github_owner_repo(input: &str) -> Option<(String, String)> {
    let raw = input.trim().trim_end_matches('/');
    let path = if let Some(rest) = raw
        .strip_prefix("https://github.com/")
        .or_else(|| raw.strip_prefix("http://github.com/"))
        .or_else(|| raw.strip_prefix("git@github.com:"))
    {
        rest
    } else if !raw.contains("://") && !raw.contains(':') {
        raw
    } else {
        return None;
    };
    let mut parts = path.split('/');
    let owner = parts.next()?.trim();
    let repo_raw = parts.next()?.trim();
    if parts.next().is_some() {
        return None;
    }
    let repo = repo_raw.strip_suffix(".git").unwrap_or(repo_raw);
    let ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && s != "."
            && s != ".."
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if ok(owner) && ok(repo) {
        Some((owner.to_string(), repo.to_string()))
    } else {
        None
    }
}

async fn gh_request(
    token: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let url = format!("{}{path}", api_base());
    let auth = format!("Bearer {token}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Accept", "application/vnd.github+json"),
        ("User-Agent", "carbon-panel"),
        ("X-GitHub-Api-Version", "2022-11-28"),
    ];
    let (code, val) = http_json_request(method, &url, &headers, body, 15)
        .await
        .map_err(|e| redact_secret(&e, token))?;
    if code >= 400 {
        let msg = val
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("GitHub API error");
        return Err(redact_secret(&format!("GitHub HTTP {code}: {msg}"), token));
    }
    Ok(val)
}

fn require_token() -> Result<GitHubConfig, String> {
    load_github_config()
        .filter(|c| !c.access_token.is_empty())
        .ok_or_else(|| "GitHub is not connected yet (connect in Deployments -> GitHub)".to_string())
}

pub async fn connect_pat(token: &str) -> Result<GitHubStatus, String> {
    let tok = token.trim();
    if tok.is_empty() {
        return Err("GitHub token is required".to_string());
    }
    let user = gh_request(tok, "GET", "/user", None).await?;
    let username = user
        .get("login")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "GitHub response missing login".to_string())?
        .to_string();
    let avatar_url = user
        .get("avatar_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let cfg = GitHubConfig {
        access_token: tok.to_string(),
        username,
        avatar_url,
        auth_kind: "pat".to_string(),
        client_id: None,
        connected_epoch: now_secs(),
    };
    save_github_config(&cfg)?;
    Ok(public_status(Some(&cfg)))
}

pub async fn device_start(client_id: &str) -> Result<Value, String> {
    let cid = client_id.trim();
    if cid.is_empty() {
        return Err("GitHub OAuth client_id is required".to_string());
    }
    let url = format!("{}/login/device/code", oauth_base());
    let body = json!({ "client_id": cid, "scope": "repo admin:repo_hook read:org" });
    let headers = [
        ("Accept", "application/json"),
        ("User-Agent", "carbon-panel"),
    ];
    let (code, val) = http_json_request("POST", &url, &headers, Some(&body), 15).await?;
    if code >= 400 || val.get("error").is_some() {
        return Err(format!("GitHub device start failed: {val}"));
    }
    Ok(val)
}

pub async fn device_poll(client_id: &str, device_code: &str) -> Result<Value, String> {
    let url = format!("{}/login/oauth/access_token", oauth_base());
    let body = json!({
        "client_id": client_id.trim(),
        "device_code": device_code.trim(),
        "grant_type": "urn:ietf:params:oauth:grant-type:device_code"
    });
    let headers = [
        ("Accept", "application/json"),
        ("User-Agent", "carbon-panel"),
    ];
    let (code, val) = http_json_request("POST", &url, &headers, Some(&body), 15).await?;
    if code >= 400 {
        return Err(format!("GitHub device poll HTTP {code}"));
    }
    if let Some(tok) = val.get("access_token").and_then(|v| v.as_str()) {
        let user = gh_request(tok, "GET", "/user", None).await?;
        let cfg = GitHubConfig {
            access_token: tok.to_string(),
            username: user
                .get("login")
                .and_then(|v| v.as_str())
                .unwrap_or("github-user")
                .to_string(),
            avatar_url: user
                .get("avatar_url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            auth_kind: "device".to_string(),
            client_id: Some(client_id.trim().to_string()),
            connected_epoch: now_secs(),
        };
        save_github_config(&cfg)?;
        return Ok(json!({ "connected": true, "status": public_status(Some(&cfg)) }));
    }
    Ok(json!({
        "connected": false,
        "status": val.get("error"),
        "description": val.get("error_description"),
    }))
}

pub async fn list_repos(query: Option<&str>, per_page: usize) -> Result<Vec<Value>, String> {
    let cfg = require_token()?;
    let limit = per_page.clamp(1, 100);
    let path = format!("/user/repos?sort=updated&affiliation=owner,collaborator,organization_member&per_page={limit}");
    let val = gh_request(&cfg.access_token, "GET", &path, None).await?;
    let q = query
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let repos = val
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| {
            if q.is_empty() {
                return true;
            }
            let full = r
                .get("full_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let desc = r
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            full.contains(&q) || desc.contains(&q)
        })
        .map(|r| {
            json!({
                "full_name": r.get("full_name"),
                "name": r.get("name"),
                "clone_url": r.get("clone_url"),
                "default_branch": r.get("default_branch"),
                "private": r.get("private"),
                "description": r.get("description"),
                "language": r.get("language"),
                "updated_at": r.get("updated_at"),
                "html_url": r.get("html_url"),
            })
        })
        .collect();
    Ok(repos)
}

pub async fn list_repo_branches(owner: &str, repo: &str) -> Result<Vec<String>, String> {
    let cfg = require_token()?;
    let val = gh_request(
        &cfg.access_token,
        "GET",
        &format!("/repos/{owner}/{repo}/branches?per_page=100"),
        None,
    )
    .await?;
    Ok(val
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|b| b.get("name").and_then(|v| v.as_str()).map(str::to_string))
        .collect())
}

pub async fn list_pull_requests(
    owner: &str,
    repo: &str,
    state: Option<&str>,
) -> Result<Vec<Value>, String> {
    let cfg = require_token()?;
    let st = match state.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("closed") => "closed",
        Some("all") => "all",
        _ => "open",
    };
    let val = gh_request(
        &cfg.access_token,
        "GET",
        &format!("/repos/{owner}/{repo}/pulls?state={st}&per_page=50"),
        None,
    )
    .await?;
    Ok(val
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|pr| {
            json!({
                "number": pr.get("number"),
                "title": pr.get("title"),
                "state": pr.get("state"),
                "head_ref": pr.pointer("/head/ref"),
                "user": pr.pointer("/user/login"),
                "html_url": pr.get("html_url"),
            })
        })
        .collect())
}

pub async fn list_webhooks(owner: &str, repo: &str) -> Result<Vec<Value>, String> {
    let cfg = require_token()?;
    let val = gh_request(
        &cfg.access_token,
        "GET",
        &format!("/repos/{owner}/{repo}/hooks"),
        None,
    )
    .await?;
    Ok(val
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|h| {
            json!({
                "id": h.get("id"),
                "active": h.get("active"),
                "events": h.get("events"),
                "url": h.pointer("/config/url"),
            })
        })
        .collect())
}

/// Idempotently register a push/pull_request HMAC webhook.
/// Returns `(hook_id, created_bool, hook_json)`.
pub async fn create_webhook(
    owner: &str,
    repo: &str,
    callback_url: &str,
    secret: &str,
    events: Vec<String>,
) -> Result<(u64, bool, Value), String> {
    let cfg = require_token()?;
    let existing = list_webhooks(owner, repo).await.unwrap_or_default();
    if let Some(found) = existing
        .iter()
        .find(|h| h.get("url").and_then(|v| v.as_str()) == Some(callback_url))
    {
        let id = found.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        return Ok((id, false, found.clone()));
    }
    let body = json!({
        "name": "web",
        "active": true,
        "events": if events.is_empty() { vec!["push".to_string(), "pull_request".to_string()] } else { events },
        "config": {
            "url": callback_url,
            "content_type": "json",
            "secret": secret,
            "insecure_ssl": "0",
        }
    });
    let created = gh_request(
        &cfg.access_token,
        "POST",
        &format!("/repos/{owner}/{repo}/hooks"),
        Some(&body),
    )
    .await?;
    let id = created.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
    Ok((
        id,
        true,
        json!({
            "id": id,
            "active": created.get("active"),
            "events": created.get("events"),
            "url": callback_url,
        }),
    ))
}

pub async fn delete_webhook(owner: &str, repo: &str, hook_id: u64) -> Result<(), String> {
    let cfg = require_token()?;
    gh_request(
        &cfg.access_token,
        "DELETE",
        &format!("/repos/{owner}/{repo}/hooks/{hook_id}"),
        None,
    )
    .await?;
    Ok(())
}

pub async fn create_repo(
    name: &str,
    description: Option<&str>,
    private: bool,
) -> Result<Value, String> {
    let cfg = require_token()?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("repository name is required".to_string());
    }
    let body = json!({
        "name": trimmed,
        "description": description.unwrap_or(""),
        "private": private,
        "auto_init": false,
    });
    let created = gh_request(&cfg.access_token, "POST", "/user/repos", Some(&body)).await?;
    Ok(json!({
        "full_name": created.get("full_name"),
        "clone_url": created.get("clone_url"),
        "html_url": created.get("html_url"),
        "private": created.get("private"),
        "default_branch": created.get("default_branch"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_owner_repo_and_normalize() {
        assert_eq!(
            parse_github_owner_repo("acme/my-app"),
            Some(("acme".into(), "my-app".into()))
        );
        assert_eq!(
            parse_github_owner_repo("https://github.com/acme/my-app.git"),
            Some(("acme".into(), "my-app".into()))
        );
        assert_eq!(
            parse_github_owner_repo("git@github.com:acme/my-app.git"),
            Some(("acme".into(), "my-app".into()))
        );
        assert_eq!(parse_github_owner_repo("https://gitlab.com/a/b"), None);
        assert_eq!(parse_github_owner_repo("../bad/repo"), None);
        assert_eq!(
            normalize_repo_url("acme/my-app"),
            "https://github.com/acme/my-app.git"
        );
    }

    #[test]
    fn git_env_header_only_applies_to_github_https() {
        let cfg = GitHubConfig {
            access_token: "ghp_supersecret".into(),
            username: "octocat".into(),
            avatar_url: String::new(),
            auth_kind: "pat".into(),
            client_id: None,
            connected_epoch: 1,
        };
        let env = github_git_env_for("https://github.com/acme/app.git", Some(&cfg));
        assert_eq!(env.len(), 3);
        assert_eq!(env[0].0, "GIT_CONFIG_COUNT");
        assert!(!env[2].1.contains("ghp_supersecret"));
        assert!(github_git_env_for("https://gitlab.com/acme/app.git", Some(&cfg)).is_empty());
        assert!(github_git_env_for("git@github.com:acme/app.git", Some(&cfg)).is_empty());
    }

    #[test]
    fn public_status_never_exposes_token() {
        let cfg = GitHubConfig {
            access_token: "ghp_secret_value".into(),
            username: "dev".into(),
            avatar_url: "https://avatars.example/dev".into(),
            auth_kind: "pat".into(),
            client_id: None,
            connected_epoch: 42,
        };
        let json = serde_json::to_string(&public_status(Some(&cfg))).unwrap();
        assert!(!json.contains("ghp_secret_value"));
        assert!(json.contains("\"connected\":true"));
        assert!(json.contains("\"username\":\"dev\""));
    }
}
