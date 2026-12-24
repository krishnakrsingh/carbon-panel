//! Cookie-authenticated REST endpoints for MCP token management.
//!
//! These live behind the panel's normal session middleware (mounted from
//! `main.rs` inside the protected router), so only a logged-in operator can
//! mint or revoke agent credentials. The plaintext token is returned exactly
//! once, on creation.
use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;

use crate::activity;

use super::{state, SCOPES};

#[derive(Deserialize)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    /// Optional lifetime in days; omitted or `0` means no expiry.
    #[serde(default)]
    pub expires_days: Option<u64>,
    /// Require operator approval before gated tools execute.
    #[serde(default)]
    pub require_approval: bool,
}

fn token_json(t: &super::ApiToken) -> serde_json::Value {
    json!({
        "id": t.id,
        "name": t.name,
        "display": t.display,
        "scopes": t.scopes,
        "created_epoch": t.created_epoch,
        "last_used_epoch": t.last_used_epoch,
        "expires_epoch": t.expires_epoch,
        "revoked": t.revoked,
        "require_approval": t.require_approval,
        "active": t.is_active(),
    })
}

/// `GET /api/mcp/info` — static metadata for the Settings UI.
pub async fn info() -> impl IntoResponse {
    let st = state();
    Json(json!({
        "endpoint": "/mcp",
        "transport": "streamable-http",
        "scopes": SCOPES,
        "workspace": st.workspace,
        "exec_enabled": true,
        "exec_timeout_secs": st.exec.timeout.as_secs(),
        "exec_max_timeout_secs": st.exec.max_timeout.as_secs(),
        "exec_max_output_bytes": st.exec.max_output_bytes,
        "rate_limit_per_minute": st.rate_limit.per_minute,
    }))
}

/// `GET /api/mcp/tokens` — list tokens (never exposes the secret or its hash).
pub async fn list_tokens() -> impl IntoResponse {
    let list: Vec<_> = state().tokens.list().iter().map(token_json).collect();
    Json(list)
}

/// `POST /api/mcp/tokens` — mint a token. The response contains the plaintext
/// token, which is shown to the operator once and never persisted.
pub async fn create_token(Json(body): Json<CreateTokenRequest>) -> impl IntoResponse {
    let expires = super::TokenStore::expiry_from_days(body.expires_days);
    match state()
        .tokens
        .create(&body.name, body.scopes, expires, body.require_approval)
    {
        Ok((record, token)) => {
            activity::record(
                "mcp.token.create",
                &format!("created MCP token '{}' ({})", record.name, record.display),
                "ok",
            );
            (
                StatusCode::CREATED,
                Json(json!({ "token": token, "record": token_json(&record) })),
            )
                .into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

/// `DELETE /api/mcp/tokens/{id}` — revoke a token by id.
pub async fn revoke_token(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    match state().tokens.revoke(&id) {
        Ok(true) => {
            activity::record("mcp.token.revoke", &format!("revoked MCP token {id}"), "ok");
            Json(json!({ "revoked": true, "id": id })).into_response()
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "token not found" })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

/// `GET /api/mcp/approvals` — pending + recent approval requests.
pub async fn list_approvals() -> impl IntoResponse {
    Json(super::approvals::list_approvals())
}

/// `POST /api/mcp/approvals/{id}/{decision}` — decision is `approve` or `deny`.
pub async fn decide_approval(
    AxumPath((id, decision)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    let approve = match decision.as_str() {
        "approve" => true,
        "deny" => false,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "decision must be approve or deny" })),
            )
                .into_response()
        }
    };
    if super::approvals::decide(&id, approve) {
        activity::record(
            "mcp.approval.decision",
            &format!(
                "{} approval {id}",
                if approve { "approved" } else { "denied" }
            ),
            "ok",
        );
        Json(json!({ "status": "ok", "id": id, "approved": approve })).into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "approval not found or no longer pending" })),
        )
            .into_response()
    }
}
