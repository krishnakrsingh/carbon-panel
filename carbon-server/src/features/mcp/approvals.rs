//! Operator approval gates for dangerous MCP calls (AI-03).
//!
//! A token minted with `require_approval` cannot run gated tools (exec,
//! admin, destructive deploys) until the panel operator approves the exact
//! call. Flow:
//!   1. Agent calls a gated tool → gate records a *pending* approval and the
//!      tool returns `approval_required` with the approval id.
//!   2. Operator reviews it in Admin → AI Agents and approves/denies.
//!   3. Agent retries the *identical* call (same tool + same detail digest)
//!      → the one-time, 10-minute pass is consumed and the call proceeds.
//!
//! Approvals persist in `mcp-approvals.json` (`0600`, atomic writes) so a
//! panel restart mid-approval doesn't lose or silently grant anything.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, sync::Mutex};

use super::McpAuth;
use crate::core::time::now_secs;

pub const APPROVAL_TTL_SECS: u64 = 1800; // pending requests expire after 30 min
pub const PASS_TTL_SECS: u64 = 600; // approved pass is usable for 10 min
pub const TOOL_GRANT_15M_SECS: u64 = 900; // scoped 15-min grant for a single tool

/// Per-`McpState` runtime state for operator approval gates.
pub struct ApprovalStore {
    lock: Mutex<()>,
    notify: tokio::sync::Notify,
    event_tx: tokio::sync::broadcast::Sender<String>,
    tool_grants: Mutex<Vec<(String, String, u64)>>,
}

impl Default for ApprovalStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ApprovalStore {
    pub fn new() -> Self {
        Self {
            lock: Mutex::new(()),
            notify: tokio::sync::Notify::new(),
            event_tx: tokio::sync::broadcast::channel(64).0,
            tool_grants: Mutex::new(Vec::new()),
        }
    }

    pub fn subscribe_events(&self) -> tokio::sync::broadcast::Receiver<String> {
        self.event_tx.subscribe()
    }

    fn has_tool_grant(&self, token_id: &str, tool: &str, now: u64) -> bool {
        let mut g = self.tool_grants.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|(_, _, exp)| *exp > now);
        g.iter().any(|(tid, t, _)| tid == token_id && t == tool)
    }

    pub fn grant_tool_15m(&self, token_id: &str, tool: &str) {
        let mut g = self.tool_grants.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_secs();
        let exp = now + TOOL_GRANT_15M_SECS;
        g.retain(|(tid, t, e)| *e > now && !(tid == token_id && t == tool));
        g.push((token_id.to_string(), tool.to_string(), exp));
    }

    /// Gate a real MCP call. Returns `Some(approval_id)` when the call must wait
    /// for the operator. Also feeds the activity log so the request is visible
    /// in the panel timeline.
    pub fn needs_approval(&self, auth: &McpAuth, tool: &str, detail: &str) -> Option<String> {
        let now = now_secs();
        if self.has_tool_grant(&auth.token_id, tool, now) {
            return None;
        }
        match gate_with_lock(
            &self.lock,
            &approvals_path(),
            &auth.token_id,
            &auth.token_name,
            auth.require_approval,
            tool,
            detail,
            now,
        ) {
            GateOutcome::Allowed => None,
            GateOutcome::NeedsApproval(id) => {
                crate::features::observability::activity::record(
                    "mcp.approval.requested",
                    &format!("[{}] {tool} awaiting approval ({id})", auth.token_name),
                    "ok",
                );
                let _ = self.event_tx.send(format!("requested:{id}:{tool}"));
                Some(id)
            }
        }
    }

    /// Blocking wait-for-approval helper: waits up to `wait_secs` (configured
    /// in `mcp-settings.json`, default 60s) so an operator can click Approve
    /// in the browser/phone and the agent proceeds *in the same turn*.
    /// Returns `Ok(())` when approved/allowed, or `Err(user_facing_message)`.
    pub async fn wait_or_return(
        &self,
        auth: &McpAuth,
        tool: &str,
        detail: &str,
    ) -> Result<(), String> {
        let Some(id) = self.needs_approval(auth, tool, detail) else {
            return Ok(());
        };
        let wait_secs = super::policy::load_settings()
            .wait_for_approval_secs
            .min(120);
        if wait_secs == 0 {
            return Err(format!(
                "approval_required: this call needs operator approval before it runs. Approval ID: {id}. Approve it in Carbon Panel (AI Agents), then retry the identical call within 10 minutes."
            ));
        }
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(wait_secs);
        loop {
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "approval_required: timed out waiting {wait_secs}s for operator approval. Approval ID: {id}. Approve it in Carbon Panel (AI Agents), then retry the identical call within 10 minutes."
                ));
            }
            let notified = self.notify.notified();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), notified).await;
            if let Some(status) = self
                .list_approvals()
                .into_iter()
                .find(|a| a.id == id)
                .map(|a| a.status)
            {
                if status == "approved" {
                    return match self.needs_approval(auth, tool, detail) {
                        None => Ok(()),
                        Some(next_id) => Err(format!(
                            "approval_required: pass could not be consumed. Approval ID: {next_id}."
                        )),
                    };
                }
                if status == "denied" {
                    return Err(format!(
                        "approval_denied: operator denied '{tool}' (Approval ID: {id}). Do not retry without changing the plan."
                    ));
                }
                if status == "expired" {
                    return Err(format!(
                        "approval_expired: approval request {id} expired before execution."
                    ));
                }
            }
        }
    }

    pub fn list_approvals(&self) -> Vec<Approval> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = match load_from(&approvals_path()) {
            Ok(v) => v,
            Err(e) => {
                crate::core::log::error("mcp.approvals", &e);
                return Vec::new();
            }
        };
        prune(&mut list, now_secs());
        list.sort_by_key(|a| std::cmp::Reverse(a.created_epoch));
        list
    }

    pub fn decide_with_mode(&self, id: &str, approve: bool, allow_15m: bool) -> bool {
        let mut granted: Option<(String, String)> = None;
        let ok = {
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            let path = approvals_path();
            crate::platform::paths::with_file_lock(&path, || {
                let mut list = load_from(&path)?;
                let now = now_secs();
                prune(&mut list, now);
                let Some(a) = list
                    .iter_mut()
                    .find(|a| a.id == id && a.status == "pending")
                else {
                    return Ok(false);
                };
                a.status = if approve { "approved" } else { "denied" }.to_string();
                a.decided_epoch = now;
                if approve {
                    a.expires_epoch = now + PASS_TTL_SECS;
                    // Broad 15-minute argument-independent grants are only
                    // honoured for lower-impact tools; high-impact tools always
                    // require re-approval of the exact call.
                    if allow_15m && tool_grant_allowed(&a.tool) {
                        granted = Some((a.token_id.clone(), a.tool.clone()));
                    }
                }
                save_to(&path, &list)?;
                Ok(true)
            })
            .unwrap_or(false)
        };
        if ok {
            if let Some((tid, tool)) = granted {
                self.grant_tool_15m(&tid, &tool);
            }
            if let Some(a) = self.list_approvals().into_iter().find(|a| a.id == id) {
                crate::features::observability::activity::record(
                    if approve {
                        "mcp.approval.approved"
                    } else {
                        "mcp.approval.denied"
                    },
                    &format!("[{}] {} ({id})", a.token_name, a.tool),
                    if approve { "ok" } else { "err" },
                );
            }
            self.notify.notify_waiters();
            let _ = self.event_tx.send(format!(
                "{}:{id}",
                if approve { "approved" } else { "denied" }
            ));
        }
        ok
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    pub token_id: String,
    pub token_name: String,
    pub tool: String,
    pub detail: String,
    /// SHA-256 of `tool + "|" + detail` — the pass only applies to the
    /// identical retried call.
    pub digest: String,
    pub created_epoch: u64,
    pub expires_epoch: u64,
    /// pending | approved | denied | consumed | expired
    pub status: String,
    #[serde(default)]
    pub decided_epoch: u64,
    /// True when `detail` was shortened for display; the digest still binds
    /// the full untruncated detail and `detail_len` records its length.
    #[serde(default)]
    pub detail_truncated: bool,
    #[serde(default)]
    pub detail_len: usize,
}

/// Maximum characters of approval detail shown/retained for operator review.
pub const MAX_DETAIL_DISPLAY: usize = 2000;

/// High-impact tools that may never use the argument-independent 15-minute
/// approval grant (`approve15m`): each call must be approved individually.
const NO_LONG_GRANT: &[&str] = &[
    "run_command",
    "start_job",
    "batch_exec",
    "compose_up",
    "create_container",
    "create_deploy_pipeline",
    "launch_app",
    "export_migration_bundle",
    "tunnel_bootstrap",
    "save_tunnel_config",
    "system_power",
    "signal_process",
    "apply_firewall_rule",
    "ban_ip",
    "unban_ip",
    "write_file",
    "patch_file",
    "delete_path",
    "bulk_delete",
    "chmod_path",
    "extract_archive",
    "compress_paths",
    "drop_database",
    "drop_db_user",
    "restore_db_backup",
    "create_backup",
    "create_backup_policy",
    "create_cron_job",
    "run_cron_job",
    "delete_cron_job",
    "set_stack_env",
    "publish_tunnel_route",
    "delete_tunnel_route",
    "delete_stack",
    "prune_images",
    "delete_image",
    "delete_volume",
    "delete_network",
    "apply_ssh_hardening",
];

pub fn tool_grant_allowed(tool: &str) -> bool {
    !NO_LONG_GRANT.contains(&tool)
}

fn approvals_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("mcp-approvals.json")
}

pub fn digest_for(tool: &str, detail: &str) -> String {
    let mut h = Sha256::new();
    h.update(tool.as_bytes());
    h.update(b"|");
    h.update(detail.as_bytes());
    hex::encode(h.finalize())
}

fn load_from(path: &std::path::Path) -> Result<Vec<Approval>, String> {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<Vec<Approval>>(&raw)
            .map_err(|e| format!("corrupt approvals store at {}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!(
            "unreadable approvals store at {}: {e}",
            path.display()
        )),
    }
}

fn save_to(path: &std::path::Path, list: &[Approval]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    crate::platform::paths::atomic_write(path, json)
}

fn prune(list: &mut Vec<Approval>, now: u64) {
    for a in list.iter_mut() {
        if (a.status == "pending" || a.status == "approved") && a.expires_epoch < now {
            a.status = "expired".to_string();
        }
    }
    // Keep the file bounded: newest 200 records.
    if list.len() > 200 {
        list.sort_by_key(|a| a.created_epoch);
        list.drain(0..list.len() - 200);
    }
}

/// Outcome of [`gate_with`].
#[derive(Debug, PartialEq)]
pub enum GateOutcome {
    Allowed,
    /// An approval must be granted first; retrying the identical call after
    /// approval consumes the pass.
    NeedsApproval(String),
}

/// The gate itself, path-parameterised for hermetic tests.
#[cfg(test)]
pub fn gate_with(
    path: &std::path::Path,
    token_id: &str,
    token_name: &str,
    require_approval: bool,
    tool: &str,
    detail: &str,
    now: u64,
) -> GateOutcome {
    let lock = Mutex::new(());
    gate_with_lock(
        &lock,
        path,
        token_id,
        token_name,
        require_approval,
        tool,
        detail,
        now,
    )
}

#[allow(clippy::too_many_arguments)]
fn gate_with_lock(
    lock: &Mutex<()>,
    path: &std::path::Path,
    token_id: &str,
    token_name: &str,
    require_approval: bool,
    tool: &str,
    detail: &str,
    now: u64,
) -> GateOutcome {
    if !require_approval {
        return GateOutcome::Allowed;
    }
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let locked = crate::platform::paths::with_file_lock(path, || {
        let mut list = load_from(path)?;
        prune(&mut list, now);
        let digest = digest_for(tool, detail);

        // 1) An approved, unconsumed pass for this exact call?
        if let Some(a) = list.iter_mut().find(|a| {
            a.token_id == token_id && a.tool == tool && a.digest == digest && a.status == "approved"
        }) {
            a.status = "consumed".to_string();
            a.decided_epoch = now;
            let _ = save_to(path, &list);
            return Ok(GateOutcome::Allowed);
        }

        // 2) Already pending (dedupe retries while waiting)?
        if let Some(a) = list.iter().find(|a| {
            a.token_id == token_id && a.tool == tool && a.digest == digest && a.status == "pending"
        }) {
            let _ = save_to(path, &list);
            return Ok(GateOutcome::NeedsApproval(a.id.clone()));
        }

        // 3) Create a new pending request. The digest binds the full detail;
        // only the display copy is bounded, and truncation is flagged.
        let detail_len = detail.chars().count();
        let detail_truncated = detail_len > MAX_DETAIL_DISPLAY;
        let truncated_detail: String = if detail_truncated {
            let mut head: String = detail.chars().take(MAX_DETAIL_DISPLAY).collect();
            head.push_str("… [truncated for display; full detail is bound by the digest]");
            head
        } else {
            detail.to_string()
        };
        let approval = Approval {
            id: crate::features::identity::auth::random_hex(8),
            token_id: token_id.to_string(),
            token_name: token_name.to_string(),
            tool: tool.to_string(),
            detail: truncated_detail,
            digest,
            created_epoch: now,
            expires_epoch: now + APPROVAL_TTL_SECS,
            status: "pending".to_string(),
            decided_epoch: 0,
            detail_truncated,
            detail_len,
        };
        let id = approval.id.clone();
        list.push(approval);
        let _ = save_to(path, &list);
        Ok(GateOutcome::NeedsApproval(id))
    });
    match locked {
        Ok(outcome) => outcome,
        Err(e) => {
            crate::core::log::error("mcp.approvals", &format!("{e} — failing closed"));
            GateOutcome::NeedsApproval("store-error".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "carbon-approvals-{tag}-{}.json",
            std::process::id()
        ))
    }

    #[test]
    fn gate_flow_pending_approve_consume() {
        let path = tmp_path("flow");
        let _ = fs::remove_file(&path);
        // Not required -> always allowed, nothing stored.
        assert_eq!(
            gate_with(&path, "t1", "agent", false, "run_command", "ls", 1000),
            GateOutcome::Allowed
        );
        // Required -> pending with an id; retry dedupes to the same id.
        let GateOutcome::NeedsApproval(id) =
            gate_with(&path, "t1", "agent", true, "run_command", "ls", 1000)
        else {
            panic!("expected NeedsApproval");
        };
        assert_eq!(
            gate_with(&path, "t1", "agent", true, "run_command", "ls", 1010),
            GateOutcome::NeedsApproval(id.clone())
        );
        // Different args are a different call -> different approval.
        let GateOutcome::NeedsApproval(other) =
            gate_with(&path, "t1", "agent", true, "run_command", "rm -rf /", 1010)
        else {
            panic!("expected NeedsApproval");
        };
        assert_ne!(id, other);
        // Denied request never passes.
        let mut list = load_from(&path).unwrap();
        if let Some(a) = list.iter_mut().find(|a| a.id == other) {
            a.status = "denied".into();
        }
        save_to(&path, &list).unwrap();
        assert!(matches!(
            gate_with(&path, "t1", "agent", true, "run_command", "rm -rf /", 1020),
            GateOutcome::NeedsApproval(_)
        ));
        // Approve the first, retry identical call -> allowed exactly once.
        decide_path(&path, &id, true, 1030);
        assert_eq!(
            gate_with(&path, "t1", "agent", true, "run_command", "ls", 1040),
            GateOutcome::Allowed
        );
        // Pass consumed -> identical call needs a fresh approval.
        assert!(matches!(
            gate_with(&path, "t1", "agent", true, "run_command", "ls", 1050),
            GateOutcome::NeedsApproval(_)
        ));
        // Expired approved pass does not allow.
        decide_path(&path, &id, true, 2000); // already consumed: no-op
        let _ = fs::remove_file(&path);
    }

    fn decide_path(path: &std::path::Path, id: &str, approve: bool, now: u64) {
        let mut list = load_from(path).unwrap();
        if let Some(a) = list
            .iter_mut()
            .find(|a| a.id == id && a.status == "pending")
        {
            a.status = if approve { "approved" } else { "denied" }.into();
            a.decided_epoch = now;
            if approve {
                a.expires_epoch = now + PASS_TTL_SECS;
            }
        }
        save_to(path, &list).unwrap();
    }

    #[test]
    fn expired_pending_is_pruned() {
        let path = tmp_path("expiry");
        let _ = fs::remove_file(&path);
        let GateOutcome::NeedsApproval(id) =
            gate_with(&path, "t9", "agent", true, "system_power", "reboot", 1000)
        else {
            panic!("expected NeedsApproval");
        };
        // After TTL, same call creates a *new* approval rather than reusing.
        let later = gate_with(
            &path,
            "t9",
            "agent",
            true,
            "system_power",
            "reboot",
            1000 + APPROVAL_TTL_SECS + 10,
        );
        assert!(matches!(later, GateOutcome::NeedsApproval(ref nid) if *nid != id));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn long_details_flag_truncation_but_digest_binds_full_text() {
        let path = tmp_path("trunc");
        let _ = fs::remove_file(&path);
        let long_a = format!("run {}", "a".repeat(MAX_DETAIL_DISPLAY + 50));
        let long_b = format!("run {}", "a".repeat(MAX_DETAIL_DISPLAY + 60));
        let GateOutcome::NeedsApproval(id) =
            gate_with(&path, "t1", "agent", true, "run_command", &long_a, 1000)
        else {
            panic!("expected NeedsApproval");
        };
        let list = load_from(&path).unwrap();
        let a = list.iter().find(|x| x.id == id).unwrap();
        assert!(a.detail_truncated);
        assert_eq!(a.detail_len, long_a.chars().count());
        // Different tail changes the digest and needs a separate approval.
        let GateOutcome::NeedsApproval(other) =
            gate_with(&path, "t1", "agent", true, "run_command", &long_b, 1001)
        else {
            panic!("expected NeedsApproval");
        };
        assert_ne!(id, other);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn high_impact_tools_never_get_argument_independent_grants() {
        assert!(!tool_grant_allowed("run_command"));
        assert!(!tool_grant_allowed("launch_app"));
        assert!(!tool_grant_allowed("batch_exec"));
        assert!(tool_grant_allowed("pull_image"));
    }

    #[test]
    fn corrupt_approvals_store_fails_closed() {
        let path = tmp_path("corrupt");
        fs::write(&path, b"{not-valid-json").unwrap();
        assert!(load_from(&path).is_err());
        assert_eq!(
            gate_with(&path, "t1", "agent", true, "run_command", "ls", 1000),
            GateOutcome::NeedsApproval("store-error".to_string())
        );
        // Must not overwrite the corrupt file.
        assert_eq!(fs::read(&path).unwrap(), b"{not-valid-json");
        let _ = fs::remove_file(&path);
    }
}
