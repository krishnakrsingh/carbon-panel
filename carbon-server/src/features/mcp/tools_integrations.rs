//! MCP tool input schemas and helpers for GitHub & Cloudflare integrations.
//! Extracted from `tools.rs` to keep the main tool router compact.

use rmcp::model::{CallToolResult, ContentBlock};
use serde::Deserialize;
use serde_json::json;

use crate::features::deploys::github;
use crate::features::edge::cf_zone;

macro_rules! input {
    ($(#[$m:meta])* $name:ident { $($body:tt)* }) => {
        #[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
        #[schemars(crate = "rmcp::schemars")]
        $(#[$m])*
        pub struct $name { $($body)* }
    };
}

input!(
    /// Search query and limit for listing GitHub repositories.
    GhListReposInput {
        #[serde(default)]
        pub query: Option<String>,
        #[serde(default)]
        pub per_page: Option<usize>,
    }
);

input!(
    /// GitHub repository reference (`owner/repo` or full GitHub URL).
    GhRepoInput {
        pub repo: String,
        #[serde(default)]
        pub state: Option<String>,
    }
);

input!(
    /// Register an HMAC push/PR webhook on a GitHub repository.
    GhCreateWebhookInput {
        pub repo: String,
        pub callback_url: String,
        pub secret: String,
        #[serde(default)]
        pub events: Vec<String>,
    }
);

input!(
    /// Delete a webhook by numeric ID on a GitHub repository.
    GhDeleteWebhookInput {
        pub repo: String,
        pub hook_id: u64,
    }
);

input!(
    /// Create a new repository on the connected GitHub account.
    GhCreateRepoInput {
        pub name: String,
        #[serde(default)]
        pub description: Option<String>,
        #[serde(default)]
        pub private: Option<bool>,
    }
);

input!(
    /// Idempotently create or update a Cloudflare DNS record.
    CfUpsertDnsInput {
        /// `A`, `AAAA`, `CNAME`, `TXT`, or `MX`.
        pub rtype: String,
        pub name: String,
        pub content: String,
        #[serde(default)]
        pub proxied: Option<bool>,
        #[serde(default)]
        pub ttl: Option<u32>,
    }
);

input!(
    /// Set Cloudflare zone SSL/TLS mode (`off`, `flexible`, `full`, or `strict`).
    CfSslModeInput {
        pub mode: String,
    }
);

input!(
    /// Purge Cloudflare cache (everything when `files` is omitted/empty).
    CfPurgeCacheInput {
        #[serde(default)]
        pub files: Option<Vec<String>>,
    }
);

fn err_result(msg: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(msg.into())])
}

pub fn github_status_result() -> CallToolResult {
    CallToolResult::structured(
        serde_json::to_value(github::public_status(github::load_github_config().as_ref()))
            .unwrap_or(serde_json::Value::Null),
    )
}

pub async fn github_list_repos_result(input: GhListReposInput) -> CallToolResult {
    match github::list_repos(input.query.as_deref(), input.per_page.unwrap_or(50)).await {
        Ok(repos) => CallToolResult::structured(json!({ "repos": repos })),
        Err(e) => err_result(e),
    }
}

pub async fn github_list_branches_result(input: GhRepoInput) -> CallToolResult {
    let Some((owner, repo)) = github::parse_github_owner_repo(&input.repo) else {
        return err_result("repo must be 'owner/repo' or a GitHub URL");
    };
    match github::list_repo_branches(&owner, &repo).await {
        Ok(branches) => CallToolResult::structured(
            json!({ "owner": owner, "repo": repo, "branches": branches }),
        ),
        Err(e) => err_result(e),
    }
}

pub async fn github_list_prs_result(input: GhRepoInput) -> CallToolResult {
    let Some((owner, repo)) = github::parse_github_owner_repo(&input.repo) else {
        return err_result("repo must be 'owner/repo' or a GitHub URL");
    };
    match github::list_pull_requests(&owner, &repo, input.state.as_deref()).await {
        Ok(pulls) => {
            CallToolResult::structured(json!({ "owner": owner, "repo": repo, "pulls": pulls }))
        }
        Err(e) => err_result(e),
    }
}

pub async fn github_list_webhooks_result(input: GhRepoInput) -> CallToolResult {
    let Some((owner, repo)) = github::parse_github_owner_repo(&input.repo) else {
        return err_result("repo must be 'owner/repo' or a GitHub URL");
    };
    match github::list_webhooks(&owner, &repo).await {
        Ok(hooks) => {
            CallToolResult::structured(json!({ "owner": owner, "repo": repo, "webhooks": hooks }))
        }
        Err(e) => err_result(e),
    }
}

pub async fn github_create_webhook_result(input: GhCreateWebhookInput) -> CallToolResult {
    let Some((owner, repo)) = github::parse_github_owner_repo(&input.repo) else {
        return err_result("repo must be 'owner/repo' or a GitHub URL");
    };
    match github::create_webhook(
        &owner,
        &repo,
        &input.callback_url,
        &input.secret,
        input.events,
    )
    .await
    {
        Ok((id, created, hook)) => {
            CallToolResult::structured(json!({ "id": id, "created": created, "webhook": hook }))
        }
        Err(e) => err_result(e),
    }
}

pub async fn github_delete_webhook_result(input: GhDeleteWebhookInput) -> CallToolResult {
    let Some((owner, repo)) = github::parse_github_owner_repo(&input.repo) else {
        return err_result("repo must be 'owner/repo' or a GitHub URL");
    };
    match github::delete_webhook(&owner, &repo, input.hook_id).await {
        Ok(()) => CallToolResult::structured(json!({ "deleted": true, "hook_id": input.hook_id })),
        Err(e) => err_result(e),
    }
}

pub async fn github_create_repo_result(input: GhCreateRepoInput) -> CallToolResult {
    match github::create_repo(
        &input.name,
        input.description.as_deref(),
        input.private.unwrap_or(true),
    )
    .await
    {
        Ok(repo) => CallToolResult::structured(repo),
        Err(e) => err_result(e),
    }
}

pub async fn cf_zone_status_result() -> CallToolResult {
    match cf_zone::get_zone_summary().await {
        Ok(v) => CallToolResult::structured(v),
        Err(e) => err_result(e),
    }
}

pub async fn cf_list_dns_result() -> CallToolResult {
    match cf_zone::list_dns_records_data().await {
        Ok(records) => CallToolResult::structured(json!({ "records": records })),
        Err(e) => err_result(e),
    }
}

pub async fn cf_upsert_dns_result(input: CfUpsertDnsInput) -> CallToolResult {
    match cf_zone::upsert_dns_record(
        &input.rtype,
        &input.name,
        &input.content,
        input.proxied.unwrap_or(true),
        input.ttl.unwrap_or(1),
    )
    .await
    {
        Ok((id, created, record)) => CallToolResult::structured(
            json!({ "ok": true, "id": id, "created": created, "record": record }),
        ),
        Err(e) => err_result(e),
    }
}

pub async fn cf_delete_dns_result(id: &str) -> CallToolResult {
    match cf_zone::delete_dns_record_data(id).await {
        Ok(()) => CallToolResult::structured(json!({ "deleted": true, "id": id })),
        Err(e) => err_result(e),
    }
}

pub async fn cf_set_ssl_mode_result(input: CfSslModeInput) -> CallToolResult {
    match cf_zone::set_ssl_mode(&input.mode).await {
        Ok(v) => CallToolResult::structured(v),
        Err(e) => err_result(e),
    }
}

pub async fn cf_purge_cache_result(input: CfPurgeCacheInput) -> CallToolResult {
    match cf_zone::purge_cache(input.files).await {
        Ok(v) => CallToolResult::structured(v),
        Err(e) => err_result(e),
    }
}
