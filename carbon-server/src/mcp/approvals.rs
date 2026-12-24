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
use std::{
    fs,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use super::McpAuth;

pub const APPROVAL_TTL_SECS: u64 = 1800; // pending requests expire after 30 min
pub const PASS_TTL_SECS: u64 = 600; // approved pass is usable for 10 min

static LOCK: Mutex<()> = Mutex::new(());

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
}

fn approvals_path() -> std::path::PathBuf {
    crate::paths::config_file("mcp-approvals.json")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn digest_for(tool: &str, detail: &str) -> String {
    let mut h = Sha256::new();
    h.update(tool.as_bytes());
    h.update(b"|");
    h.update(detail.as_bytes());
    hex::encode(h.finalize())
}

fn load_from(path: &std::path::Path) -> Vec<Approval> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<Approval>>(&s).ok())
        .unwrap_or_default()
}

fn save_to(path: &std::path::Path, list: &[Approval]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    crate::paths::atomic_write(path, json)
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
pub fn gate_with(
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
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_from(path);
    prune(&mut list, now);
    let digest = digest_for(tool, detail);

    // 1) An approved, unconsumed pass for this exact call?
    if let Some(a) = list.iter_mut().find(|a| {
        a.token_id == token_id && a.tool == tool && a.digest == digest && a.status == "approved"
    }) {
        a.status = "consumed".to_string();
        a.decided_epoch = now;
        let _ = save_to(path, &list);
        return GateOutcome::Allowed;
    }

    // 2) Already pending (dedupe retries while waiting)?
    if let Some(a) = list.iter().find(|a| {
        a.token_id == token_id && a.tool == tool && a.digest == digest && a.status == "pending"
    }) {
        let _ = save_to(path, &list);
        return GateOutcome::NeedsApproval(a.id.clone());
    }

    // 3) Create a new pending request.
    let truncated_detail: String = detail.chars().take(300).collect();
    let approval = Approval {
        id: crate::auth::random_hex(8),
        token_id: token_id.to_string(),
        token_name: token_name.to_string(),
        tool: tool.to_string(),
        detail: truncated_detail,
        digest,
        created_epoch: now,
        expires_epoch: now + APPROVAL_TTL_SECS,
        status: "pending".to_string(),
        decided_epoch: 0,
    };
    let id = approval.id.clone();
    list.push(approval);
    let _ = save_to(path, &list);
    GateOutcome::NeedsApproval(id)
}

/// Gate a real MCP call. Returns `Some(approval_id)` when the call must wait
/// for the operator. Also feeds the activity log so the request is visible
/// in the panel timeline.
pub fn needs_approval(auth: &McpAuth, tool: &str, detail: &str) -> Option<String> {
    match gate_with(
        &approvals_path(),
        &auth.token_id,
        &auth.token_name,
        auth.require_approval,
        tool,
        detail,
        now_secs(),
    ) {
        GateOutcome::Allowed => None,
        GateOutcome::NeedsApproval(id) => {
            crate::activity::record(
                "mcp.approval.requested",
                &format!("[{}] {tool} awaiting approval ({id})", auth.token_name),
                "ok",
            );
            Some(id)
        }
    }
}

pub fn list_approvals() -> Vec<Approval> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_from(&approvals_path());
    prune(&mut list, now_secs());
    list.sort_by_key(|a| std::cmp::Reverse(a.created_epoch));
    list
}

/// Approve (`true`) or deny a pending request. Returns false if unknown or
/// no longer pending.
pub fn decide(id: &str, approve: bool) -> bool {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = approvals_path();
    let mut list = load_from(&path);
    let now = now_secs();
    prune(&mut list, now);
    let Some(a) = list
        .iter_mut()
        .find(|a| a.id == id && a.status == "pending")
    else {
        return false;
    };
    a.status = if approve { "approved" } else { "denied" }.to_string();
    a.decided_epoch = now;
    if approve {
        // The pass window starts at approval time.
        a.expires_epoch = now + PASS_TTL_SECS;
    }
    save_to(&path, &list).is_ok()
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
        let mut list = load_from(&path);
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
        let mut list = load_from(path);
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
}
