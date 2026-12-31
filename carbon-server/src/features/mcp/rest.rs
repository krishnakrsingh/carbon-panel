//! Cookie-authenticated REST endpoints for MCP token management.
//!
//! These live behind the panel's normal session middleware (mounted from
//! `main.rs` inside the protected router), so only a logged-in operator can
//! mint or revoke agent credentials. The plaintext token is returned exactly
//! once, on creation.
use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;

use crate::features::observability::activity;

use super::SCOPES;

#[derive(Deserialize)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    /// Optional lifetime in days; omitted or `0` means no expiry.
    #[serde(default)]
    pub expires_days: Option<u64>,
    /// Require operator approval before gated tools execute.
    /// Defaults to `true` when omitted and scopes include `exec` or `admin`.
    #[serde(default)]
    pub require_approval: Option<bool>,
    /// Optional curated preset (`launchpad`, `observer`, `deployer`, `files`, `operator`, `full`).
    #[serde(default)]
    pub preset: Option<String>,
    /// Optional explicit domain toolsets (overrides `preset` when non-empty).
    #[serde(default)]
    pub toolsets: Vec<String>,
    /// Optional per-token workspace root; restricts `run_command` /
    /// `batch_exec` / `start_job` working directories to this directory.
    #[serde(default)]
    pub workspace_root: Option<String>,
}

fn all_tool_names() -> Vec<String> {
    super::tools::CarbonMcp::all_tool_names()
}

fn token_json(t: &super::ApiToken, all_tools: &[String]) -> serde_json::Value {
    let exposed_tool_count = all_tools
        .iter()
        .filter(|name| {
            let scope_ok = match super::tools_support::required_scope(name) {
                None => true,
                Some(s) => t.scopes.iter().any(|gs| gs == "admin" || gs == s),
            };
            scope_ok
                && super::toolsets::tool_allowed_by_profile(name, t.preset.as_deref(), &t.toolsets)
        })
        .count();
    json!({
        "id": t.id,
        "name": t.name,
        "display": t.display,
        "scopes": t.scopes,
        "preset": t.preset,
        "toolsets": t.toolsets,
        "exposed_tool_count": exposed_tool_count,
        "total_tool_count": all_tools.len(),
        "created_epoch": t.created_epoch,
        "last_used_epoch": t.last_used_epoch,
        "expires_epoch": t.expires_epoch,
        "revoked": t.revoked,
        "require_approval": t.require_approval,
        "workspace_root": t.workspace_root,
        "active": t.is_active(),
    })
}

/// `GET /api/mcp/info` — static metadata for the Settings UI.
pub async fn info(
    axum::Extension(st): axum::Extension<std::sync::Arc<super::McpState>>,
) -> impl IntoResponse {
    let all_tools = all_tool_names();
    let full_surface = super::toolsets::full_surface_enabled();
    let active_tool_count = if full_surface {
        all_tools.len()
    } else {
        all_tools
            .iter()
            .filter(|t| super::toolsets::is_minimal_surface_tool(t))
            .count()
    };
    let os_support = crate::platform::distro::detect_os_support();
    Json(json!({
        "endpoint": "/mcp",
        "transport": "streamable-http",
        "scopes": SCOPES,
        "presets": super::toolsets::preset_catalog(&all_tools),
        "toolsets": super::toolsets::toolset_catalog(&all_tools),
        "total_tool_count": all_tools.len(),
        "active_tool_count": active_tool_count,
        "full_surface_enabled": full_surface,
        "exec_sandbox_mode": format!("{:?}", super::exec_sandbox::SandboxMode::from_env()).to_ascii_lowercase(),
        "default_preset": super::toolsets::DEFAULT_PAIR_PRESET,
        "ubuntu_supported": os_support.ubuntu_supported,
        "support_tier": os_support.support_tier,
        "workspace": st.workspace,
        "exec_enabled": true,
        "exec_timeout_secs": st.exec.timeout.as_secs(),
        "exec_max_timeout_secs": st.exec.max_timeout.as_secs(),
        "exec_max_output_bytes": st.exec.max_output_bytes,
        "rate_limit_per_minute": st.rate_limit.per_minute,
    }))
}

/// `GET /api/mcp/tokens` — list tokens (never exposes the secret or its hash).
pub async fn list_tokens(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
) -> impl IntoResponse {
    let all_tools = all_tool_names();
    let list: Vec<_> = state
        .tokens
        .list()
        .iter()
        .map(|t| token_json(t, &all_tools))
        .collect();
    Json(list)
}

/// `POST /api/mcp/tokens` — mint a token. The response contains the plaintext
/// token, which is shown to the operator once and never persisted.
pub async fn create_token(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
    Json(body): Json<CreateTokenRequest>,
) -> impl IntoResponse {
    let expires = super::TokenStore::expiry_from_days(body.expires_days);
    let scopes = if body.scopes.is_empty() {
        vec!["read".to_string(), "deploy".to_string()]
    } else {
        body.scopes
    };
    let preset = body.preset.or_else(|| {
        if body.toolsets.is_empty() {
            Some(super::toolsets::DEFAULT_PAIR_PRESET.to_string())
        } else {
            None
        }
    });
    let require_approval =
        super::tokens::resolve_require_approval(&scopes, body.require_approval);
    match state.tokens.create_with_profile_in_workspace(
        &body.name,
        scopes,
        expires,
        require_approval,
        preset,
        body.toolsets,
        body.workspace_root,
    ) {
        Ok((record, token)) => {
            let all_tools = all_tool_names();
            activity::record(
                "mcp.token.create",
                &format!(
                    "created MCP token '{}' ({}, preset={})",
                    record.name,
                    record.display,
                    record.preset.as_deref().unwrap_or("full")
                ),
                "ok",
            );
            (
                StatusCode::CREATED,
                Json(json!({ "token": token, "record": token_json(&record, &all_tools) })),
            )
                .into_response()
        }
        Err(e) => crate::core::error::CarbonError::new(StatusCode::BAD_REQUEST, e).into_response(),
    }
}

/// `DELETE /api/mcp/tokens/{id}` — revoke a token by id.
pub async fn revoke_token(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    match state.tokens.revoke(&id) {
        Ok(true) => {
            activity::record("mcp.token.revoke", &format!("revoked MCP token {id}"), "ok");
            Json(json!({ "revoked": true, "id": id })).into_response()
        }
        Ok(false) => crate::core::error::CarbonError::new(StatusCode::NOT_FOUND, "token not found")
            .into_response(),
        Err(e) => crate::core::error::CarbonError::new(StatusCode::INTERNAL_SERVER_ERROR, e)
            .into_response(),
    }
}

/// `GET /api/mcp/approvals` — pending + recent approval requests.
pub async fn list_approvals(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
) -> impl IntoResponse {
    Json(state.approvals.list_approvals())
}

/// `POST /api/mcp/approvals/{id}/{decision}` — decision is `approve`, `approve15m`, or `deny`.
pub async fn decide_approval(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
    AxumPath((id, decision)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    let (approve, allow_15m) = match decision.as_str() {
        "approve" => (true, false),
        "approve15m" => (true, true),
        "deny" => (false, false),
        _ => {
            return crate::core::error::CarbonError::new(
                StatusCode::BAD_REQUEST,
                "decision must be approve, approve15m, or deny",
            )
            .into_response()
        }
    };
    if state.approvals.decide_with_mode(&id, approve, allow_15m) {
        activity::record(
            "mcp.approval.decision",
            &format!(
                "{} approval {id}{}",
                if approve { "approved" } else { "denied" },
                if allow_15m { " (15m tool grant)" } else { "" }
            ),
            "ok",
        );
        Json(json!({ "status": "ok", "id": id, "approved": approve, "allow_15m": allow_15m }))
            .into_response()
    } else {
        crate::core::error::CarbonError::new(
            StatusCode::NOT_FOUND,
            "approval not found or no longer pending",
        )
        .into_response()
    }
}

pub async fn approvals_stream(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
) -> axum::response::sse::Sse<
    impl futures_util::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
> {
    let rx = state.approvals.subscribe_events();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        match rx.recv().await {
            Ok(msg) => Some((Ok(axum::response::sse::Event::default().data(msg)), rx)),
            Err(_) => Some((
                Ok(axum::response::sse::Event::default().data("heartbeat")),
                rx,
            )),
        }
    });
    axum::response::sse::Sse::new(stream).keep_alive(axum::response::sse::KeepAlive::default())
}

pub async fn get_settings() -> impl IntoResponse {
    Json(super::policy::load_settings())
}

#[derive(Deserialize)]
pub struct PauseBody {
    pub paused_all: bool,
    #[serde(default)]
    pub wait_for_approval_secs: Option<u64>,
}

pub async fn set_paused(Json(body): Json<PauseBody>) -> impl IntoResponse {
    let mut s = super::policy::load_settings();
    s.paused_all = body.paused_all;
    if let Some(w) = body.wait_for_approval_secs {
        s.wait_for_approval_secs = w.min(120);
    }
    match super::policy::save_settings(&s) {
        Ok(()) => {
            activity::record(
                "mcp.killswitch",
                if s.paused_all {
                    "paused all MCP agents"
                } else {
                    "resumed MCP agents"
                },
                "ok",
            );
            Json(s).into_response()
        }
        Err(e) => crate::core::error::CarbonError::new(StatusCode::INTERNAL_SERVER_ERROR, e)
            .into_response(),
    }
}

pub async fn list_sessions(
    axum::Extension(state): axum::Extension<std::sync::Arc<super::McpState>>,
) -> impl IntoResponse {
    Json(state.sessions.list_sessions())
}

pub async fn list_undo() -> impl IntoResponse {
    let items: Vec<serde_json::Value> = super::undo::list_undo()
        .into_iter()
        .rev()
        .map(|u| {
            json!({
                "id": u.id,
                "kind": u.kind,
                "fidelity": u.fidelity,
                "tool": u.tool,
                "target_path": u.target_path,
                "summary": u.summary,
                "created_epoch": u.created_epoch,
                "prev_bytes_len": u.prev_bytes_len,
                "steps_count": u.steps.len(),
                // Full step descriptors so the UI can preview exactly what a
                // rollback will do (variants carry only paths/ids/names/modes).
                "steps": u.steps,
            })
        })
        .collect();
    Json(items)
}

pub async fn restore_undo(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    match super::undo::restore_snapshot_async(&id).await {
        Ok((path, actions)) => {
            Json(json!({ "status": "restored", "path": path, "actions": actions })).into_response()
        }
        Err(e) => crate::core::error::CarbonError::new(StatusCode::BAD_REQUEST, e).into_response(),
    }
}

pub async fn get_runbook() -> impl IntoResponse {
    Json(json!({ "content": super::runbook::read_runbook() }))
}

#[derive(Deserialize)]
pub struct RunbookBody {
    pub content: String,
}

pub async fn save_runbook(Json(body): Json<RunbookBody>) -> impl IntoResponse {
    match super::runbook::write_runbook(&body.content) {
        Ok(()) => {
            activity::record("mcp.runbook", "updated agent runbook", "ok");
            Json(json!({ "status": "saved" })).into_response()
        }
        Err(e) => crate::core::error::CarbonError::new(StatusCode::BAD_REQUEST, e).into_response(),
    }
}
