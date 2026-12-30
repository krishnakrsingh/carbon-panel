//! Cookie-authenticated REST handlers for the GitHub integration.

use axum::{
    extract::{Path as AxumPath, Query as AxumQuery, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;

use super::github;
use crate::core::error::CarbonError;
use crate::features::identity::auth::AuthState;
use crate::features::observability::activity;

pub async fn get_status() -> impl IntoResponse {
    Json(github::public_status(github::load_github_config().as_ref()))
}

#[derive(Deserialize)]
pub struct ConnectBody {
    pub access_token: String,
}

pub async fn connect(Json(body): Json<ConnectBody>) -> impl IntoResponse {
    match github::connect_pat(&body.access_token).await {
        Ok(status) => {
            activity::record(
                "github.connect",
                &format!(
                    "connected GitHub account @{}",
                    status.username.as_deref().unwrap_or("unknown")
                ),
                "ok",
            );
            Json(status).into_response()
        }
        Err(e) => CarbonError::bad_request(e).into_response(),
    }
}

pub async fn disconnect() -> impl IntoResponse {
    let _ = github::clear_github_config();
    activity::record("github.disconnect", "disconnected GitHub account", "ok");
    Json(json!({ "connected": false }))
}

#[derive(Deserialize)]
pub struct DeviceStartBody {
    pub client_id: String,
}

pub async fn device_start(Json(body): Json<DeviceStartBody>) -> impl IntoResponse {
    match github::device_start(&body.client_id).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => CarbonError::bad_request(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct DevicePollBody {
    pub client_id: String,
    pub device_code: String,
}

pub async fn device_poll(Json(body): Json<DevicePollBody>) -> impl IntoResponse {
    match github::device_poll(&body.client_id, &body.device_code).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => CarbonError::bad_request(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct ReposQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub per_page: Option<usize>,
}

pub async fn list_repos(AxumQuery(q): AxumQuery<ReposQuery>) -> impl IntoResponse {
    match github::list_repos(q.q.as_deref(), q.per_page.unwrap_or(50)).await {
        Ok(repos) => Json(json!({ "repos": repos })).into_response(),
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

pub async fn list_branches(
    AxumPath((owner, repo)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    match github::list_repo_branches(&owner, &repo).await {
        Ok(branches) => Json(json!({ "branches": branches })).into_response(),
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct PrQuery {
    #[serde(default)]
    pub state: Option<String>,
}

pub async fn list_pulls(
    AxumPath((owner, repo)): AxumPath<(String, String)>,
    AxumQuery(q): AxumQuery<PrQuery>,
) -> impl IntoResponse {
    match github::list_pull_requests(&owner, &repo, q.state.as_deref()).await {
        Ok(pulls) => Json(json!({ "pulls": pulls })).into_response(),
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

pub async fn list_webhooks(
    AxumPath((owner, repo)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    match github::list_webhooks(&owner, &repo).await {
        Ok(hooks) => Json(json!({ "webhooks": hooks })).into_response(),
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct CreateWebhookBody {
    pub callback_url: String,
    pub secret: String,
    #[serde(default)]
    pub events: Vec<String>,
}

pub async fn create_webhook(
    AxumPath((owner, repo)): AxumPath<(String, String)>,
    Json(body): Json<CreateWebhookBody>,
) -> impl IntoResponse {
    match github::create_webhook(&owner, &repo, &body.callback_url, &body.secret, body.events).await
    {
        Ok((id, created, hook)) => (
            if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            },
            Json(json!({ "id": id, "created": created, "webhook": hook })),
        )
            .into_response(),
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

pub async fn delete_webhook(
    AxumPath((owner, repo, hook_id)): AxumPath<(String, String, u64)>,
) -> impl IntoResponse {
    match github::delete_webhook(&owner, &repo, hook_id).await {
        Ok(()) => Json(json!({ "deleted": true, "id": hook_id })).into_response(),
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct CreateRepoBody {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "default_private")]
    pub private: bool,
}

fn default_private() -> bool {
    true
}

pub async fn create_repo(Json(body): Json<CreateRepoBody>) -> impl IntoResponse {
    match github::create_repo(&body.name, body.description.as_deref(), body.private).await {
        Ok(repo) => {
            activity::record(
                "github.repo.create",
                &format!("created GitHub repo '{}'", body.name.trim()),
                "ok",
            );
            (StatusCode::CREATED, Json(repo)).into_response()
        }
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

/// `POST /api/deploys/{id}/github-webhook` — 1-click attach Carbon HMAC webhook.
pub async fn attach_pipeline_webhook(
    State(auth): State<AuthState>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let public_url = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .public_url
        .clone()
        .unwrap_or_default();
    let base = public_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return CarbonError::bad_request(
            "set Panel Public URL in Domains/Settings before auto-attaching a GitHub webhook",
        )
        .into_response();
    }
    let Some(pipeline) = super::pipelines::load_pipelines()
        .into_iter()
        .find(|p| p.id == id)
    else {
        return CarbonError::not_found("deploy pipeline not found").into_response();
    };
    let Some((owner, repo)) = github::parse_github_owner_repo(&pipeline.repo_url) else {
        return CarbonError::bad_request("pipeline repo_url is not a GitHub repository")
            .into_response();
    };
    let callback_url = format!("{base}/api/hooks/deploy/{}", pipeline.id);
    match github::create_webhook(
        &owner,
        &repo,
        &callback_url,
        &pipeline.webhook_secret,
        vec!["push".to_string(), "pull_request".to_string()],
    )
    .await
    {
        Ok((hook_id, created, hook)) => {
            activity::record(
                "github.webhook.attach",
                &format!(
                    "attached webhook #{hook_id} on {owner}/{repo} for '{}'",
                    pipeline.name
                ),
                "ok",
            );
            Json(json!({ "ok": true, "hook_id": hook_id, "created": created, "webhook": hook }))
                .into_response()
        }
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}
