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

/// Internal catalog (all historical engines/admin UIs). Kept for lookup helpers
/// such as `recommended_admin_ui`; not exposed in the template picker.
pub use super::data::all_templates;

/// The only app-store templates exposed to operators and agents. The product
/// bet is the golden path, so breadth templates are frozen out of the picker.
pub fn golden_path_templates() -> Vec<StackTemplate> {
    vec![
        tpl(
            "node-postgres",
            "Node / Next.js + Postgres",
            "Golden Path",
            "#336791",
            "Golden-path stack 1: Node 20 app wired to Postgres 16 on a private Compose network.",
            "3000",
            "services:\n  app:\n    image: node:20-alpine\n    container_name: golden-node-app\n    restart: unless-stopped\n    environment:\n      DATABASE_URL: postgresql://postgres:${CARBON_POSTGRES_PASSWORD:?set CARBON_POSTGRES_PASSWORD in .env}@db:5432/app\n      PORT: \"3000\"\n    command:\n      - sh\n      - -c\n      - |\n        node -e \"const http=require('http');http.createServer((q,r)=>{r.writeHead(200,{'content-type':'text/plain'});r.end('Carbon Node+Postgres golden path\\n')}).listen(3000,'0.0.0.0')\"\n    ports:\n      - \"127.0.0.1:3000:3000\"\n    depends_on:\n      db:\n        condition: service_healthy\n  db:\n    image: postgres:16-alpine\n    restart: unless-stopped\n    environment:\n      POSTGRES_PASSWORD: ${CARBON_POSTGRES_PASSWORD:?set CARBON_POSTGRES_PASSWORD in .env}\n      POSTGRES_DB: app\n    volumes:\n      - pg_data:/var/lib/postgresql/data\n    healthcheck:\n      test: [\"CMD-SHELL\", \"pg_isready -U postgres\"]\n      interval: 5s\n      timeout: 5s\n      retries: 10\nvolumes:\n  pg_data:\n",
            vec![secret(
                "CARBON_POSTGRES_PASSWORD",
                "Postgres Password",
                "Stored write-only in the stack's 0600 .env file.",
            )],
        ),
        tpl(
            "static-nginx",
            "Static Site + Nginx",
            "Golden Path",
            "#009639",
            "Golden-path stack 2: static HTML/SPA served by Nginx (publish with Let's Encrypt via the edge module).",
            "8080",
            "services:\n  web:\n    image: nginx:1.27-alpine\n    container_name: golden-static\n    restart: unless-stopped\n    command:\n      - sh\n      - -c\n      - |\n        printf '%s\\n' '<!doctype html><html><head><title>Carbon static site</title></head><body><h1>Carbon static site golden path</h1></body></html>' > /usr/share/nginx/html/index.html\n        exec nginx -g 'daemon off;'\n    ports:\n      - \"127.0.0.1:8080:80\"\n",
            vec![],
        ),
        tpl(
            "dockerfile-app",
            "Dockerfile App",
            "Golden Path",
            "#4d4d4d",
            "Golden-path stack 3: generic app built from a Dockerfile in the stack directory (or deploy a repo with launch_app).",
            "3000",
            "services:\n  app:\n    build:\n      context: .\n      dockerfile: Dockerfile\n    container_name: golden-dockerfile-app\n    restart: unless-stopped\n    ports:\n      - \"127.0.0.1:3000:3000\"\n",
            vec![text_field(
                "PORT",
                "App Port",
                "3000",
                false,
                "Port the app listens on inside its container.",
            )],
        ),
    ]
}

pub async fn list_templates() -> Json<Vec<serde_json::Value>> {
    let mut out: Vec<serde_json::Value> = golden_path_templates()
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
        return crate::core::error::CarbonError::bad_request("Template name is required")
            .into_response();
    }
    let id = slugify(name);
    if id.is_empty() {
        return crate::core::error::CarbonError::bad_request(
            "Template name must contain letters or digits",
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
                return crate::core::error::CarbonError::bad_request(
                    "Only https:// URLs are allowed",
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
                    return crate::core::error::CarbonError::new(
                        StatusCode::BAD_GATEWAY,
                        "Failed to fetch Compose YAML from URL",
                    )
                    .into_response();
                }
            }
        }
    }

    if !yaml.contains("services:") {
        return crate::core::error::CarbonError::bad_request(
            "Compose YAML must include a 'services:' section",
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
        return crate::core::error::CarbonError::internal(e).into_response();
    }
    (StatusCode::CREATED, Json(serde_json::json!(item))).into_response()
}

pub async fn delete_custom_template(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_custom_templates();
    let before = list.len();
    list.retain(|c| c.id != id);
    if list.len() == before {
        return crate::core::error::CarbonError::not_found("Custom template not found")
            .into_response();
    }
    match save_custom_templates(&list) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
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
    fn exposed_templates_are_only_the_three_golden_path_stacks() {
        let curated = golden_path_templates();
        let ids: Vec<&str> = curated.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec!["node-postgres", "static-nginx", "dockerfile-app"]);
        for t in &curated {
            assert!(
                t.yaml.contains("services:"),
                "template {} missing services:",
                t.id
            );
            assert_eq!(t.category, "Golden Path");
        }
        // All three bind published ports to loopback only.
        for t in &curated {
            for line in t.yaml.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("- \"") && trimmed.contains(':') {
                    assert!(
                        trimmed.contains("127.0.0.1:"),
                        "template {} must bind loopback, saw: {trimmed}",
                        t.id
                    );
                }
            }
        }
        // Historical catalog still exists for internal lookups (DB admin UIs).
        assert!(all_templates().len() >= 40);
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
