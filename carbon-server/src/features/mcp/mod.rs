//! Model Context Protocol (MCP) control plane.
//!
//! Carbon Panel exposes a single Streamable-HTTP MCP endpoint at `/mcp` so that
//! external agents (Claude Code, OpenCode, Antigravity, Cursor, …) can inspect
//! and operate the managed server. Access is gated by scoped bearer tokens
//! ([`tokens`]); every tool call is authorised against the token's scopes and
//! audited into the panel activity log.
//!
//! Layout:
//! - [`tokens`] — scoped, hashed-at-rest bearer token store.
//! - [`exec`]   — resource-limited shell runner backing the `run_command` tool.
//! - [`tools`]  — the MCP tool surface (read/deploy/files/exec/admin).
//! - [`rest`]   — cookie-authenticated REST endpoints for token management.
pub mod approvals;
pub mod exec;
mod exec_sandbox;
pub mod jobs;
pub mod launch;
mod launch_plan;
pub mod oauth;
pub mod pair;
pub mod policy;
pub mod rest;
pub mod runbook;
pub mod tokens;
#[macro_use]
mod tools_support;
pub mod tools;
mod tools_inputs;
mod tools_integrations;
mod tools_resources;
pub mod toolsets;
pub mod undo;

pub use tokens::{ApiToken, TokenStore, SCOPES};

use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    extract::{Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
};
use tools::CarbonMcp;

// MCP state is constructed once in `main()` and injected explicitly:
// the Streamable-HTTP service captures it in its factory, the auth
// middleware receives it via `from_fn_with_state`, and the REST/public
// routers carry it as an axum `Extension` (see `rest_router` /
// `public_router`). No process-global handle (reorganisation Phase 2).

/// Shared, cheaply-clonable state for the MCP control plane.
pub struct McpState {
    pub tokens: TokenStore,
    pub exec: exec::ExecLimits,
    /// Bounds the number of concurrent `run_command` invocations so an agent
    /// cannot exhaust the (small) board.
    pub gate: tokio::sync::Semaphore,
    /// Default working directory for `run_command`, and the workspace root
    /// agents are expected to deploy projects into.
    pub workspace: String,
    /// Per-token request rate limiter for the `/mcp` endpoint.
    pub rate_limit: RateLimiter,
    /// Panel auth state, shared with the web UI. Tools that delegate to
    /// handlers requiring `State<AuthState>` (profile, security audit,
    /// publish, tunnel bootstrap) receive it from here — explicitly
    /// constructed in `main()`, never via a process-global (Phase 2, E2.5a).
    pub auth: crate::features::identity::auth::AuthState,
    /// Operator approval gates, broadcast channel, and 15m grants.
    pub approvals: approvals::ApprovalStore,
    /// Async background shell jobs (`start_job` / `list_jobs` / `kill_job`).
    pub jobs: jobs::JobStore,
    /// OAuth 2.1 dynamic clients and short-lived PKCE authorization codes.
    pub oauth: oauth::OAuthStore,
    /// Single-use magic pairing codes.
    pub pair: pair::PairStore,
    /// Live MCP bearer-token session tracker.
    pub sessions: policy::SessionTracker,
    /// Shared deploy live-build registry (prevents MCP vs webhook/UI deploy races).
    pub live_builds: crate::features::deploys::pipelines::LiveBuildStore,
}

impl McpState {
    pub fn new(
        tokens: TokenStore,
        auth: crate::features::identity::auth::AuthState,
        live_builds: crate::features::deploys::pipelines::LiveBuildStore,
    ) -> Self {
        let exec_timeout = env_secs("CARBON_MCP_EXEC_TIMEOUT", 300);
        let exec_max_timeout = env_secs("CARBON_MCP_EXEC_MAX_TIMEOUT", 1800).max(exec_timeout);
        let exec_max_output = env_usize("CARBON_MCP_EXEC_MAX_OUTPUT", 1 << 20);
        let exec_concurrency = env_usize("CARBON_MCP_EXEC_CONCURRENCY", 4);
        let rate_per_minute = std::env::var("CARBON_MCP_RATE_LIMIT")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(120);
        Self {
            tokens,
            exec: exec::ExecLimits {
                timeout: Duration::from_secs(exec_timeout),
                max_timeout: Duration::from_secs(exec_max_timeout),
                max_output_bytes: exec_max_output,
            },
            gate: tokio::sync::Semaphore::new(exec_concurrency),
            workspace: std::env::var("CARBON_MCP_WORKSPACE")
                .ok()
                .filter(|w| Path::new(w).is_dir())
                .unwrap_or_else(default_workspace),
            rate_limit: RateLimiter::new(rate_per_minute),
            auth,
            approvals: approvals::ApprovalStore::new(),
            jobs: jobs::JobStore::new(),
            oauth: oauth::OAuthStore::new(),
            pair: pair::PairStore::new(),
            sessions: policy::SessionTracker::new(),
            live_builds,
        }
    }
}

/// Simple sliding-window rate limiter keyed by an arbitrary string (here, the
/// bearer token id). A zero `per_minute` disables limiting.
#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
    pub per_minute: usize,
}

impl RateLimiter {
    pub fn new(per_minute: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            per_minute,
        }
    }

    /// Returns `true` when the request under `key` is within the budget.
    pub fn allow(&self, key: &str) -> bool {
        if self.per_minute == 0 {
            return true;
        }
        let now = Instant::now();
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let q = map.entry(key.to_string()).or_default();
        let cutoff = now - Duration::from_secs(60);
        q.retain(|t| *t > cutoff);
        if q.len() >= self.per_minute {
            return false;
        }
        q.push_back(now);
        true
    }
}

fn env_usize(key: &str, default: usize) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

fn env_secs(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

fn default_workspace() -> String {
    for candidate in [
        crate::platform::paths::default_home_string(),
        "/root".into(),
        "/srv".into(),
        "/opt".into(),
    ] {
        if Path::new(&candidate).is_dir() {
            return candidate.to_string();
        }
    }
    "/".to_string()
}

/// Authenticated principal derived from a verified bearer token.
#[derive(Clone, Debug)]
pub struct McpAuth {
    pub token_id: String,
    pub token_name: String,
    pub scopes: Vec<String>,
    pub require_approval: bool,
    pub preset: Option<String>,
    pub toolsets: Vec<String>,
    /// Optional narrow-only per-connection override (`?preset=` / `?toolsets=`
    /// or `X-Carbon-Preset` / `X-Carbon-Toolsets`). Cannot widen past token grants.
    pub override_preset: Option<String>,
    pub override_toolsets: Vec<String>,
    /// Optional per-token workspace root enforced on shell exec / jobs.
    pub workspace_root: Option<String>,
}

impl McpAuth {
    /// True when the scope is granted directly, or transitively via `admin`.
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == "admin" || s == scope)
    }
}

impl McpAuth {
    /// Extract the principal attached to an MCP request by [`require_mcp_auth`].
    pub fn from_context(ctx: &rmcp::service::RequestContext<rmcp::RoleServer>) -> Option<McpAuth> {
        ctx.extensions
            .get::<axum::http::request::Parts>()
            .and_then(|parts| parts.extensions.get::<McpAuth>())
            .cloned()
    }
}

/// Bearer-token middleware protecting the `/mcp` endpoint. Runs before the
/// Streamable-HTTP transport, so unauthenticated requests never reach a session.
pub async fn require_mcp_auth(
    State(state): State<Arc<McpState>>,
    mut req: Request,
    next: Next,
) -> Response {
    if policy::is_globally_paused() {
        return reject(
            StatusCode::SERVICE_UNAVAILABLE,
            "all AI agents are currently paused by the operator",
        );
    }
    let raw = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .map(str::trim)
        .filter(|v| !v.is_empty());

    let Some(raw) = raw else {
        return reject(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    let ua = req
        .headers()
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    match state.tokens.verify(raw) {
        Some(token) => {
            if !state.rate_limit.allow(&token.id) {
                let mut resp = reject(
                    StatusCode::TOO_MANY_REQUESTS,
                    &format!(
                        "rate limit exceeded: {} requests/minute for this token",
                        state.rate_limit.per_minute
                    ),
                );
                resp.headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
                return resp;
            }
            state.sessions.record_request(&token.id, &token.name, &ua);
            let (override_preset, override_toolsets) = extract_profile_override(&req);
            req.extensions_mut().insert(McpAuth {
                token_id: token.id,
                token_name: token.name,
                scopes: token.scopes,
                require_approval: token.require_approval,
                preset: token.preset,
                toolsets: token.toolsets,
                override_preset,
                override_toolsets,
                workspace_root: token.workspace_root,
            });
            next.run(req).await
        }
        None => reject(
            StatusCode::UNAUTHORIZED,
            "invalid, expired or revoked token",
        ),
    }
}

fn extract_profile_override(req: &Request) -> (Option<String>, Vec<String>) {
    let mut ov_preset: Option<String> = None;
    let mut ov_toolsets: Vec<String> = Vec::new();
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                let v = v.trim();
                if v.is_empty() {
                    continue;
                }
                match k {
                    "preset" => {
                        if let Ok(Some(p)) = toolsets::normalize_preset(Some(v)) {
                            ov_preset = Some(p);
                        }
                    }
                    "toolsets" => {
                        let raw: Vec<String> = v
                            .replace("%2C", ",")
                            .replace("%2c", ",")
                            .split(',')
                            .map(|s| s.to_string())
                            .collect();
                        if let Ok(clean) = toolsets::clean_toolsets(raw) {
                            ov_toolsets = clean;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if ov_preset.is_none() {
        if let Some(v) = req
            .headers()
            .get("x-carbon-preset")
            .and_then(|h| h.to_str().ok())
        {
            if let Ok(Some(p)) = toolsets::normalize_preset(Some(v)) {
                ov_preset = Some(p);
            }
        }
    }
    if ov_toolsets.is_empty() {
        if let Some(v) = req
            .headers()
            .get("x-carbon-toolsets")
            .and_then(|h| h.to_str().ok())
        {
            let raw: Vec<String> = v.split(',').map(|s| s.to_string()).collect();
            if let Ok(clean) = toolsets::clean_toolsets(raw) {
                ov_toolsets = clean;
            }
        }
    }
    (ov_preset, ov_toolsets)
}

fn reject(status: StatusCode, message: &str) -> Response {
    let mut resp = crate::core::error::CarbonError::new(status, message).into_response();
    resp.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Bearer realm=\"carbon-mcp\""),
    );
    resp
}

/// Build the Streamable-HTTP MCP service (one server handler per session).
pub fn service(state: Arc<McpState>) -> StreamableHttpService<CarbonMcp, LocalSessionManager> {
    let factory_state = state.clone();
    let factory = move || Ok(CarbonMcp::new(factory_state.clone()));

    let mut config = StreamableHttpServerConfig::default()
        .with_sse_keep_alive(Some(Duration::from_secs(15)))
        .with_max_request_body_bytes(env_usize("CARBON_MCP_MAX_BODY", 16 * 1024 * 1024));

    // Host-header validation defends against DNS-rebinding when a browser can
    // reach the panel. Operators fronting the panel with a domain set
    // CARBON_MCP_ALLOWED_HOSTS; otherwise (agents connecting directly over the
    // network) validation is disabled and the bearer token is the sole gate.
    let hosts: Vec<String> = std::env::var("CARBON_MCP_ALLOWED_HOSTS")
        .ok()
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    config = if hosts.is_empty() {
        config.disable_allowed_hosts()
    } else {
        config.with_allowed_hosts(hosts)
    };

    StreamableHttpService::new(factory, Arc::new(LocalSessionManager::default()), config)
}

/// Router fragment mounting `/mcp` behind the bearer-token middleware.
///
/// The returned router carries no state of its own (`AuthState` here is only
/// the host router's missing-state marker), so it is merged into the main app
/// before `.with_state(...)`.
pub fn router(state: Arc<McpState>) -> axum::Router<crate::features::identity::auth::AuthState> {
    axum::Router::new()
        .nest_service("/mcp", service(state.clone()))
        .layer(axum::middleware::from_fn_with_state(
            state,
            require_mcp_auth,
        ))
}

/// REST routes for managing MCP tokens. Mounted inside the cookie-protected
/// router so only a logged-in operator can mint or revoke agent credentials.
pub fn rest_router(
    state: Arc<McpState>,
) -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/mcp/info", get(rest::info))
        .route(
            "/api/mcp/tokens",
            get(rest::list_tokens).post(rest::create_token),
        )
        .route("/api/mcp/tokens/{id}", delete(rest::revoke_token))
        .route("/api/mcp/approvals", get(rest::list_approvals))
        .route("/api/mcp/approvals/stream", get(rest::approvals_stream))
        .route(
            "/api/mcp/approvals/{id}/{decision}",
            post(rest::decide_approval),
        )
        .route("/api/mcp/pair", post(pair::create_pair))
        .route("/api/mcp/test", post(pair::test_endpoint))
        .route(
            "/api/mcp/pause",
            get(rest::get_settings).post(rest::set_paused),
        )
        .route("/api/mcp/sessions", get(rest::list_sessions))
        .route("/api/mcp/undo", get(rest::list_undo))
        .route("/api/mcp/undo/{id}/restore", post(rest::restore_undo))
        .route(
            "/api/mcp/runbook",
            get(rest::get_runbook).post(rest::save_runbook),
        )
        .route(
            "/mcp/oauth/authorize/approve",
            post(oauth::authorize_approve),
        )
        .layer(axum::Extension(state))
}

/// Public MCP discovery, OAuth 2.1, and 1-command pairing endpoints.
pub fn public_router(
    state: Arc<McpState>,
) -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(oauth::protected_resource_metadata),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::authorization_server_metadata),
        )
        .route("/mcp/oauth/register", post(oauth::register_client))
        .route("/mcp/oauth/authorize", get(oauth::authorize_get))
        .route("/mcp/oauth/token", post(oauth::token_exchange))
        .route("/mcp/pair/exchange", post(pair::exchange_pair))
        .route("/mcp/setup.sh", get(pair::setup_script))
        .layer(axum::Extension(state))
}
