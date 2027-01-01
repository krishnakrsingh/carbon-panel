//! Scoped bearer API tokens for the MCP control plane.
//!
//! Tokens are minted once and shown to the operator a single time. Only a
//! SHA-256 digest of the secret half is persisted (the token is a 256-bit
//! random value, so a fast digest is sufficient — there is no low-entropy
//! password to brute-force). The store lives at a `0600` file and is the
//! source of truth for which agents may reach `/mcp`.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    sync::{Arc, Mutex},
    time::{Instant, UNIX_EPOCH},
};

use crate::features::identity::auth::{constant_time_eq, random_hex};

/// Path to the persisted MCP bearer tokens (`<config-dir>/mcp-tokens.json`).
fn tokens_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("mcp-tokens.json")
}

/// Prefix on every minted token so they are identifiable in logs and secrets
/// scanners. Format: `cbn_<id>_<secret>`.
pub const TOKEN_PREFIX: &str = "cbn_";

/// All scopes a token may carry. `admin` implies every other scope.
pub const SCOPES: [&str; 5] = ["read", "deploy", "files", "exec", "admin"];

use crate::core::time::now_secs;

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

/// Validate requested scopes, lowercasing and de-duplicating them while
/// preserving order. Shared by [`TokenStore::create`] and its unit tests so the
/// rules can be exercised without touching the on-disk store.
fn clean_scopes(scopes: Vec<String>) -> Result<Vec<String>, String> {
    let mut clean: Vec<String> = Vec::new();
    for scope in scopes {
        let scope = scope.trim().to_ascii_lowercase();
        if !SCOPES.contains(&scope.as_str()) {
            return Err(format!(
                "unknown scope '{scope}' (valid: {})",
                SCOPES.join(", ")
            ));
        }
        if !clean.contains(&scope) {
            clean.push(scope);
        }
    }
    if clean.is_empty() {
        return Err("at least one scope is required".into());
    }
    Ok(clean)
}

/// Validate an optional per-token workspace root. Must be an existing
/// absolute directory without traversal segments; returned normalized.
pub(super) fn clean_workspace_root(raw: Option<String>) -> Result<Option<String>, String> {
    let Some(raw) = raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let path = std::path::Path::new(&raw);
    if !path.is_absolute() {
        return Err("workspace_root must be an absolute path".into());
    }
    if raw.contains('\0')
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("workspace_root must not contain '..'".into());
    }
    if !path.is_dir() {
        return Err(format!("workspace_root directory does not exist: {raw}"));
    }
    let normalized = raw.trim_end_matches('/').to_string();
    Ok(Some(if normalized.is_empty() {
        "/".to_string()
    } else {
        normalized
    }))
}

/// A persisted token record. The plaintext secret is never stored.
#[derive(Clone, Serialize, Deserialize)]
pub struct ApiToken {
    pub id: String,
    pub name: String,
    /// Non-secret display form, e.g. `cbn_1a2b3c4d5e6f_a1b2c3d4`.
    pub display: String,
    /// SHA-256 hex digest of the secret half.
    pub hash: String,
    pub scopes: Vec<String>,
    pub created_epoch: u64,
    #[serde(default)]
    pub last_used_epoch: u64,
    #[serde(default)]
    pub expires_epoch: Option<u64>,
    #[serde(default)]
    pub revoked: bool,
    /// When true, gated MCP tools need a one-time operator approval
    /// (see `super::approvals`) before they execute.
    #[serde(default)]
    pub require_approval: bool,
    /// Optional curated tool preset (`launchpad`, `observer`, `deployer`,
    /// `files`, `operator`, `full`). `None` + empty `toolsets` preserves
    /// legacy behavior (all tools matching `scopes`).
    #[serde(default)]
    pub preset: Option<String>,
    /// Optional explicit domain toolsets (overrides `preset` when non-empty).
    #[serde(default)]
    pub toolsets: Vec<String>,
    /// Optional per-token filesystem sandbox root. When set, `run_command`,
    /// `batch_exec`, and `start_job` only accept working directories inside
    /// this canonicalized directory.
    #[serde(default)]
    pub workspace_root: Option<String>,
}

impl ApiToken {
    pub fn is_expired(&self) -> bool {
        matches!(self.expires_epoch, Some(exp) if exp < now_secs())
    }

    pub fn is_active(&self) -> bool {
        !self.revoked && !self.is_expired()
    }
}

/// Thread-safe, file-backed token store shared between the HTTP middleware,
/// the REST handlers and the CLI.
#[derive(Clone)]
pub struct TokenStore {
    inner: Arc<Mutex<Vec<ApiToken>>>,
    last_flush: Arc<Mutex<Instant>>,
    /// `(mtime_nanos, len)` of the backing file as last read/written, used to
    /// notice edits made by the CLI in another process.
    stamp: Arc<Mutex<Option<(u64, u64)>>>,
}

/// Cheap identity of the token file used for change detection.
fn file_stamp() -> Option<(u64, u64)> {
    let md = fs::metadata(tokens_path()).ok()?;
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    Some((mtime, md.len()))
}

/// True when the requested scopes include privileged operations that should
/// default to operator approval gates (`exec` or `admin`).
pub fn scopes_require_default_approval(scopes: &[String]) -> bool {
    scopes.iter().any(|s| {
        let s = s.trim().to_ascii_lowercase();
        matches!(s.as_str(), "exec" | "admin" | "deploy" | "files")
    })
}

/// Resolve the effective `require_approval` flag: honour an explicit choice
/// when given, otherwise default to `true` for every mutating scope
/// (`deploy`/`files`/`exec`/`admin`). Read-only tokens stay frictionless.
pub fn resolve_require_approval(scopes: &[String], explicit: Option<bool>) -> bool {
    explicit.unwrap_or_else(|| scopes_require_default_approval(scopes))
}

fn read_tokens() -> Result<Vec<ApiToken>, String> {
    let path = tokens_path();
    match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str::<Vec<ApiToken>>(&raw)
            .map_err(|e| format!("corrupt token store at {}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("unreadable token store at {}: {e}", path.display())),
    }
}

impl TokenStore {
    pub fn load() -> Self {
        let list = match read_tokens() {
            Ok(v) => v,
            Err(e) => {
                crate::core::log::error("mcp.tokens", &format!("{e} — failing closed with empty active list; refusing to overwrite until fixed"));
                Vec::new()
            }
        };
        Self {
            inner: Arc::new(Mutex::new(list)),
            last_flush: Arc::new(Mutex::new(Instant::now())),
            stamp: Arc::new(Mutex::new(file_stamp())),
        }
    }

    /// Re-read the on-disk store when another process (`carbon mcp-token …`)
    /// has modified it. Without this, a token minted or revoked via the CLI
    /// would only take effect after the long-running server restarts.
    fn refresh(&self) {
        let current = file_stamp();
        if *self.stamp.lock().unwrap_or_else(|e| e.into_inner()) == current {
            return;
        }
        match read_tokens() {
            Ok(list) => {
                *self.inner.lock().unwrap_or_else(|e| e.into_inner()) = list;
                *self.stamp.lock().unwrap_or_else(|e| e.into_inner()) = current;
            }
            Err(e) => {
                crate::core::log::error(
                    "mcp.tokens",
                    &format!("{e} — keeping last known in-memory state"),
                );
            }
        }
    }

    fn persist(&self, list: &[ApiToken]) -> Result<(), String> {
        let path = tokens_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
        crate::platform::paths::atomic_write(&path, json).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        *self.stamp.lock().unwrap_or_else(|e| e.into_inner()) = file_stamp();
        Ok(())
    }

    pub fn list(&self) -> Vec<ApiToken> {
        self.refresh();
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Mint a new token with no preset/toolset restriction (used by unit tests;
    /// production paths call [`Self::create_with_profile`]).
    #[cfg(test)]
    pub fn create(
        &self,
        name: &str,
        scopes: Vec<String>,
        expires_epoch: Option<u64>,
        require_approval: bool,
    ) -> Result<(ApiToken, String), String> {
        self.create_with_profile(name, scopes, expires_epoch, require_approval, None, vec![])
    }

    /// Mint a new token restricted to a specific MCP `preset` and/or `toolsets`.
    pub fn create_with_profile(
        &self,
        name: &str,
        scopes: Vec<String>,
        expires_epoch: Option<u64>,
        require_approval: bool,
        preset: Option<String>,
        toolsets: Vec<String>,
    ) -> Result<(ApiToken, String), String> {
        self.create_with_profile_in_workspace(
            name,
            scopes,
            expires_epoch,
            require_approval,
            preset,
            toolsets,
            None,
        )
    }

    /// Mint a token with an optional per-token workspace root sandbox.
    #[allow(clippy::too_many_arguments)]
    pub fn create_with_profile_in_workspace(
        &self,
        name: &str,
        scopes: Vec<String>,
        expires_epoch: Option<u64>,
        require_approval: bool,
        preset: Option<String>,
        toolsets: Vec<String>,
        workspace_root: Option<String>,
    ) -> Result<(ApiToken, String), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("token name is required".into());
        }
        let clean = clean_scopes(scopes)?;
        let clean_preset = super::toolsets::normalize_preset(preset.as_deref())?;
        let clean_ts = super::toolsets::clean_toolsets(toolsets)?;
        let clean_root = clean_workspace_root(workspace_root)?;

        let id = random_hex(6);
        let secret = random_hex(32);
        let token = format!("{TOKEN_PREFIX}{id}_{secret}");
        let record = ApiToken {
            display: format!("{TOKEN_PREFIX}{}_{}", id, &secret[..8]),
            id,
            name: name.to_string(),
            hash: sha256_hex(&secret),
            scopes: clean,
            created_epoch: now_secs(),
            last_used_epoch: 0,
            expires_epoch,
            revoked: false,
            require_approval,
            preset: clean_preset,
            toolsets: clean_ts,
            workspace_root: clean_root,
        };

        crate::platform::paths::with_file_lock(&tokens_path(), || {
            let mut list = read_tokens()?;
            if list.iter().filter(|t| !t.revoked).count() >= 100 {
                return Err(
                    "active MCP token limit reached (100); revoke an existing token first"
                        .to_string(),
                );
            }
            list.push(record.clone());
            self.persist(&list)?;
            *self.inner.lock().unwrap_or_else(|e| e.into_inner()) = list;
            Ok(())
        })?;
        Ok((record, token))
    }

    /// Mark a token revoked. Returns `false` when the id is unknown.
    pub fn revoke(&self, id: &str) -> Result<bool, String> {
        crate::platform::paths::with_file_lock(&tokens_path(), || {
            let mut list = read_tokens()?;
            let mut found = false;
            if let Some(token) = list.iter_mut().find(|t| t.id == id) {
                token.revoked = true;
                found = true;
            }
            if found {
                self.persist(&list)?;
                *self.inner.lock().unwrap_or_else(|e| e.into_inner()) = list;
            }
            Ok(found)
        })
    }

    /// Validate a raw bearer token. Returns the matching active record and
    /// refreshes its `last_used_epoch` (throttled disk flush).
    pub fn verify(&self, raw: &str) -> Option<ApiToken> {
        self.refresh();
        let rest = raw.trim().strip_prefix(TOKEN_PREFIX)?;
        let (id, secret) = rest.split_once('_')?;
        if id.is_empty() || secret.is_empty() {
            return None;
        }
        let digest = sha256_hex(secret);

        let mut list = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let idx = list
            .iter()
            .position(|t| t.id == id && constant_time_eq(digest.as_bytes(), t.hash.as_bytes()))?;
        if !list[idx].is_active() {
            return None;
        }
        list[idx].last_used_epoch = now_secs();
        let record = list[idx].clone();
        drop(list);

        let mut flush = self.last_flush.lock().unwrap_or_else(|e| e.into_inner());
        if flush.elapsed().as_secs() >= 30 {
            *flush = Instant::now();
            let id = record.id.clone();
            let last_used = record.last_used_epoch;
            let _ = crate::platform::paths::with_file_lock(&tokens_path(), || {
                let mut disk = read_tokens()?;
                if let Some(t) = disk.iter_mut().find(|t| t.id == id) {
                    if last_used > t.last_used_epoch {
                        t.last_used_epoch = last_used;
                        self.persist(&disk)?;
                        *self.inner.lock().unwrap_or_else(|e| e.into_inner()) = disk;
                    }
                }
                Ok(())
            });
        }
        Some(record)
    }

    /// Compute an expiry timestamp `days` from now, or `None` for no expiry.
    pub fn expiry_from_days(days: Option<u64>) -> Option<u64> {
        days.filter(|d| *d > 0).map(|d| now_secs() + d * 86_400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Serialises tests that hit the on-disk token store so parallel test
    // threads don't race on the same backing file.
    static FS_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn verify_accepts_minted_token_and_rejects_tampering() {
        let _guard = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = TokenStore {
            inner: Arc::new(Mutex::new(Vec::new())),
            last_flush: Arc::new(Mutex::new(Instant::now())),
            // Match the on-disk stamp so `refresh()` treats the in-memory list
            // as authoritative for this hermetic test.
            stamp: Arc::new(Mutex::new(file_stamp())),
        };
        // Point the store at a scratch path is unnecessary: create() persists,
        // so use a temporary token and clean up proof-of-concept only in-memory.
        let (record, token) = {
            let id = random_hex(6);
            let secret = random_hex(32);
            let token = format!("{TOKEN_PREFIX}{id}_{secret}");
            let record = ApiToken {
                id,
                name: "test".into(),
                display: String::new(),
                hash: sha256_hex(&secret),
                scopes: vec!["read".into()],
                created_epoch: now_secs(),
                last_used_epoch: 0,
                expires_epoch: None,
                revoked: false,
                require_approval: false,
                preset: None,
                toolsets: Vec::new(),
                workspace_root: None,
            };
            store
                .inner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(record.clone());
            (record, token)
        };
        assert!(store.verify(&token).is_some());
        assert!(store.verify(&format!("{token}x")).is_none());
        assert!(store.verify("not-a-token").is_none());
        assert_eq!(record.scopes, vec!["read".to_string()]);
    }

    fn in_memory_store() -> TokenStore {
        TokenStore {
            inner: Arc::new(Mutex::new(Vec::new())),
            last_flush: Arc::new(Mutex::new(Instant::now())),
            stamp: Arc::new(Mutex::new(file_stamp())),
        }
    }

    fn mint_into(store: &TokenStore, name: &str, scopes: &[&str]) -> (ApiToken, String) {
        let id = random_hex(6);
        let secret = random_hex(32);
        let token = format!("{TOKEN_PREFIX}{id}_{secret}");
        let record = ApiToken {
            id,
            name: name.into(),
            display: String::new(),
            hash: sha256_hex(&secret),
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
            created_epoch: now_secs(),
            last_used_epoch: 0,
            expires_epoch: None,
            revoked: false,
            require_approval: false,
            preset: None,
            toolsets: Vec::new(),
            workspace_root: None,
        };
        store
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(record.clone());
        (record, token)
    }

    #[test]
    fn revoked_token_is_rejected() {
        let _guard = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = in_memory_store();
        let (mut record, token) = mint_into(&store, "revoked", &["read"]);
        record.revoked = true;
        store.inner.lock().unwrap_or_else(|e| e.into_inner())[0] = record;
        assert!(store.verify(&token).is_none());
    }

    #[test]
    fn default_approval_for_privileged_scopes() {
        let read = vec!["read".to_string()];
        let files = vec!["files".to_string()];
        let deploy = vec!["deploy".to_string()];
        let exec = vec!["read".to_string(), "exec".to_string()];
        let admin = vec!["admin".to_string()];
        assert!(!resolve_require_approval(&read, None));
        assert!(resolve_require_approval(&read, Some(true)));
        assert!(resolve_require_approval(&files, None));
        assert!(resolve_require_approval(&deploy, None));
        assert!(resolve_require_approval(&exec, None));
        assert!(!resolve_require_approval(&exec, Some(false)));
        assert!(resolve_require_approval(&admin, None));
        assert!(!resolve_require_approval(&admin, Some(false)));
    }

    #[test]
    fn expired_token_is_rejected() {
        let _guard = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = in_memory_store();
        let (mut record, token) = mint_into(&store, "expired", &["read"]);
        record.expires_epoch = Some(now_secs() - 10);
        store.inner.lock().unwrap_or_else(|e| e.into_inner())[0] = record;
        assert!(store.verify(&token).is_none());
    }

    #[test]
    fn unexpired_token_is_accepted() {
        let _guard = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = in_memory_store();
        let (mut record, token) = mint_into(&store, "future", &["read"]);
        record.expires_epoch = Some(now_secs() + 3600);
        store.inner.lock().unwrap_or_else(|e| e.into_inner())[0] = record;
        assert!(store.verify(&token).is_some());
    }

    #[test]
    fn create_rejects_empty_name() {
        let _guard = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = in_memory_store();
        assert!(store
            .create("   ", vec!["read".into()], None, false)
            .is_err());
    }

    #[test]
    fn create_rejects_unknown_scope() {
        let _guard = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = in_memory_store();
        assert!(store
            .create("x", vec!["read".into(), "sudo".into()], None, false)
            .is_err());
    }

    #[test]
    fn create_rejects_empty_scopes() {
        let _guard = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let store = in_memory_store();
        assert!(store.create("x", vec![], None, false).is_err());
    }

    #[test]
    fn scopes_are_validated_and_deduplicated() {
        let clean = clean_scopes(vec!["read".into(), " READ ".into(), "deploy".into()])
            .expect("valid scopes");
        assert_eq!(clean, vec!["read".to_string(), "deploy".to_string()]);
        assert!(clean_scopes(vec!["sudo".into()]).is_err());
    }

    #[test]
    fn workspace_root_validation() {
        assert_eq!(clean_workspace_root(None).unwrap(), None);
        assert_eq!(clean_workspace_root(Some("   ".into())).unwrap(), None);
        assert!(clean_workspace_root(Some("relative/dir".into())).is_err());
        assert!(clean_workspace_root(Some("/tmp/../etc".into())).is_err());
        assert!(clean_workspace_root(Some("/definitely/not/here/12345".into())).is_err());
        let tmp = std::env::temp_dir();
        let cleaned = clean_workspace_root(Some(tmp.to_string_lossy().into_owned()))
            .unwrap()
            .unwrap();
        assert!(!cleaned.is_empty());
    }

    #[test]
    fn expiry_from_days_is_correct() {
        assert!(TokenStore::expiry_from_days(None).is_none());
        assert!(TokenStore::expiry_from_days(Some(0)).is_none());
        let exp = TokenStore::expiry_from_days(Some(1)).expect("should be set");
        assert!(exp > now_secs() + 80_000 && exp < now_secs() + 90_000);
    }

    #[test]
    fn is_active_reflects_revocation_and_expiry() {
        let active = ApiToken {
            id: "a".into(),
            name: "a".into(),
            display: String::new(),
            hash: String::new(),
            scopes: vec![],
            created_epoch: 0,
            last_used_epoch: 0,
            expires_epoch: None,
            revoked: false,
            require_approval: false,
            preset: None,
            toolsets: Vec::new(),
            workspace_root: None,
        };
        assert!(active.is_active());

        let mut revoked = active.clone();
        revoked.revoked = true;
        assert!(!revoked.is_active());

        let mut expired = active.clone();
        expired.expires_epoch = Some(now_secs() - 1);
        assert!(!expired.is_active());
    }

    #[test]
    fn legacy_token_json_deserializes_with_default_profile() {
        let raw = r#"{
            "id": "abc123",
            "name": "old-agent",
            "display": "cbn_abc123_0000",
            "hash": "deadbeef",
            "scopes": ["read", "deploy"],
            "created_epoch": 1700000000
        }"#;
        let parsed: ApiToken = serde_json::from_str(raw).expect("legacy json should parse");
        assert_eq!(parsed.preset, None);
        assert!(parsed.toolsets.is_empty());
    }
}
