//! App Store Catalog v2 (`APP-05`/`APP-06`, `DB-01`/`DB-03`):
//! typed manifest definitions with `env_schema` forms, 16 database engines
//! (all loopback-bound by default), 5 database admin UIs, and curated
//! self-hosted stacks for x86_64 and ARM64 hosts.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize)]
pub struct EnvField {
    pub key: &'static str,
    pub label: &'static str,
    /// `"secret"` | `"text"` | `"port"` | `"domain"` | `"bool"`
    pub kind: &'static str,
    pub default: &'static str,
    pub required: bool,
    pub help: &'static str,
}

#[derive(Clone, Serialize)]
pub struct StackTemplate {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub port: &'static str,
    pub color: &'static str,
    pub yaml: &'static str,
    pub env_schema: Vec<EnvField>,
    pub custom: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CustomTemplate {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub port: String,
    pub color: String,
    pub yaml: String,
    #[serde(default)]
    pub source_url: Option<String>,
}

fn custom_templates_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("custom_templates.json")
}

fn load_custom_templates() -> Vec<CustomTemplate> {
    crate::store::state_db::load("custom-templates", &custom_templates_path()).unwrap_or_default()
}

fn save_custom_templates(list: &[CustomTemplate]) -> Result<(), String> {
    crate::store::state_db::save("custom-templates", &custom_templates_path(), &list.to_vec())
}

fn slugify(s: &str) -> String {
    let out: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    out.split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

pub(super) fn secret(key: &'static str, label: &'static str, help: &'static str) -> EnvField {
    EnvField {
        key,
        label,
        kind: "secret",
        default: "",
        required: true,
        help,
    }
}

pub(super) fn text_field(
    key: &'static str,
    label: &'static str,
    default: &'static str,
    required: bool,
    help: &'static str,
) -> EnvField {
    EnvField {
        key,
        label,
        kind: "text",
        default,
        required,
        help,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tpl(
    id: &'static str,
    name: &'static str,
    category: &'static str,
    color: &'static str,
    description: &'static str,
    port: &'static str,
    yaml: &'static str,
    env_schema: Vec<EnvField>,
) -> StackTemplate {
    StackTemplate {
        id,
        name,
        category,
        description,
        port,
        color,
        yaml,
        env_schema,
        custom: false,
    }
}

pub use super::data::all_templates;

pub async fn list_templates() -> Json<Vec<serde_json::Value>> {
    let mut out: Vec<serde_json::Value> = all_templates()
        .into_iter()
        .filter_map(|t| serde_json::to_value(t).ok())
        .collect();
    for c in load_custom_templates() {
        out.push(serde_json::json!({
            "id": c.id,
            "name": c.name,
            "category": c.category,
            "description": c.description,
            "port": c.port,
            "color": c.color,
            "yaml": c.yaml,
            "env_schema": [],
            "custom": true,
            "source_url": c.source_url,
        }));
    }
    Json(out)
}

#[derive(Deserialize)]
pub struct CreateCustomTemplateRequest {
    pub name: String,
    pub category: Option<String>,
    pub description: Option<String>,
    pub port: Option<String>,
    pub color: Option<String>,
    pub yaml: Option<String>,
    pub source_url: Option<String>,
}

fn github_blob_to_raw(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("https://github.com/") {
        if let Some((repo, path)) = rest.split_once("/blob/") {
            return format!("https://raw.githubusercontent.com/{repo}/{path}");
        }
    }
    url.to_string()
}

pub async fn create_custom_template(
    Json(req): Json<CreateCustomTemplateRequest>,
) -> impl IntoResponse {
    let name = req.name.trim();
    if name.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Template name is required" })),
        )
            .into_response();
    }
    let id = slugify(name);
    if id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Template name must contain letters or digits" })),
        )
            .into_response();
    }

    let mut yaml = req.yaml.unwrap_or_default();
    let source_url = req
        .source_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if yaml.trim().is_empty() {
        if let Some(ref raw_url) = source_url {
            if !raw_url.starts_with("https://") {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "Only https:// URLs are allowed" })),
                )
                    .into_response();
            }
            let fetch_url = github_blob_to_raw(raw_url);
            match tokio::process::Command::new("curl")
                .args(["-fsSL", "--max-time", "12", &fetch_url])
                .output()
                .await
            {
                Ok(out) if out.status.success() => {
                    yaml = String::from_utf8_lossy(&out.stdout).to_string();
                }
                _ => {
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(
                            serde_json::json!({ "error": "Failed to fetch Compose YAML from URL" }),
                        ),
                    )
                        .into_response();
                }
            }
        }
    }

    if !yaml.contains("services:") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Compose YAML must include a 'services:' section" })),
        )
            .into_response();
    }

    let mut list = load_custom_templates();
    list.retain(|c| c.id != id);
    let item = CustomTemplate {
        id: id.clone(),
        name: name.to_string(),
        category: req
            .category
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Custom")
            .to_string(),
        description: req
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Custom Docker Compose template imported by user.")
            .to_string(),
        port: req
            .port
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("8080")
            .to_string(),
        color: req
            .color
            .as_deref()
            .map(str::trim)
            .filter(|s| s.starts_with('#') && s.len() <= 7)
            .unwrap_or("#171717")
            .to_string(),
        yaml,
        source_url,
    };
    list.push(item.clone());
    if let Err(e) = save_custom_templates(&list) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    (StatusCode::CREATED, Json(serde_json::json!(item))).into_response()
}

pub async fn delete_custom_template(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_custom_templates();
    let before = list.len();
    list.retain(|c| c.id != id);
    if list.len() == before {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Custom template not found" })),
        )
            .into_response();
    }
    match save_custom_templates(&list) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn templates_have_unique_ids_and_valid_yaml_header() {
        let all = all_templates();
        assert!(
            all.len() >= 40,
            "expected >=40 templates, got {}",
            all.len()
        );
        let mut seen = HashSet::new();
        for t in &all {
            assert!(seen.insert(t.id), "duplicate template id: {}", t.id);
            assert!(
                t.yaml.contains("services:"),
                "template {} missing services:",
                t.id
            );
            // Every Database / DB Admin template binds loopback by default.
            if matches!(t.category, "Databases" | "DB Admin") {
                for line in t.yaml.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("- \"") && trimmed.contains(':') {
                        assert!(
                            trimmed.contains("127.0.0.1:"),
                            "DB/Admin template {} must bind loopback, saw: {trimmed}",
                            t.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn database_catalog_covers_core_engines_and_admin_uis() {
        let ids: HashSet<&str> = all_templates().iter().map(|t| t.id).collect();
        for req in [
            "postgres",
            "postgres-17",
            "mariadb",
            "mysql",
            "redis",
            "valkey",
            "mongodb",
            "couchdb",
            "meilisearch",
            "clickhouse",
            "timescaledb",
            "pgvector",
            "qdrant",
            "influxdb",
            "neo4j",
            "adminer",
            "phpmyadmin",
            "pgadmin",
            "redisinsight",
            "mongo-express",
        ] {
            assert!(ids.contains(req), "missing required template: {req}");
        }
    }
}
