//! Managed WordPress provisioning (`WEB-U06`, phase 1): one-click
//! WordPress + MariaDB stack, WP-CLI installation, site publishing, and
//! optional ACME issuance — plus maintenance mode, core updates, and
//! teardown. Clone/staging and plugin/theme management remain in the
//! tracker as follow-ups.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize)]
pub struct WpRecord {
    pub domain: String,
    pub site_id: String,
    pub stack: String,
    pub container: String,
    pub port: u16,
    pub admin_user: String,
    pub created_epoch: u64,
    pub ssl: bool,
}

fn wp_path() -> PathBuf {
    crate::platform::paths::config_file("wordpress.json")
}

fn load_records() -> Vec<WpRecord> {
    crate::store::state_db::load("wordpress", &wp_path()).unwrap_or_default()
}

fn save_records(list: &[WpRecord]) -> Result<(), String> {
    crate::store::state_db::save("wordpress", &wp_path(), &list.to_vec())
}

use crate::core::time::now_secs;

#[derive(Deserialize)]
pub struct ProvisionBody {
    pub domain: String,
    #[serde(default)]
    pub title: Option<String>,
    pub admin_user: String,
    pub admin_password: String,
    pub admin_email: String,
    #[serde(default)]
    pub with_ssl: bool,
    #[serde(default)]
    pub staging: bool,
}

fn valid_wp_title(title: &str) -> bool {
    // Title lands inside a shell script in the WP container; reject the
    // characters that would break quoting.
    !title
        .chars()
        .any(|c| matches!(c, '"' | '\'' | '`' | '$' | '\\' | '\n' | '\r'))
}

async fn compose_down(stack: &str, purge_volumes: bool) -> Result<(), String> {
    let file = crate::platform::paths::compose_dir()
        .join(stack)
        .join("compose.yml");
    let mut args = vec![
        "compose".to_string(),
        "-f".to_string(),
        file.to_string_lossy().into_owned(),
        "down".to_string(),
    ];
    if purge_volumes {
        args.push("-v".to_string());
    }
    match crate::features::containers::run_bounded("docker", &args, 300).await {
        Ok((true, _, _)) => Ok(()),
        Ok((false, _, stderr)) => Err(stderr.trim().to_string()),
        Err(e) => Err(e),
    }
}

async fn find_wp_container(stack: &str) -> Option<String> {
    let args = vec![
        "ps".to_string(),
        "-q".to_string(),
        "--filter".to_string(),
        format!("label=com.docker.compose.project={stack}"),
        "--filter".to_string(),
        "label=com.docker.compose.service=wordpress".to_string(),
    ];
    match crate::features::containers::run_bounded("docker", &args, 30).await {
        Ok((true, out, _)) => {
            let id = out.trim().to_string();
            if id.is_empty() {
                None
            } else {
                Some(id)
            }
        }
        _ => None,
    }
}

async fn wait_http_ok(port: u16, timeout_secs: u64) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    while std::time::Instant::now() < deadline {
        let args = vec![
            "-s".to_string(),
            "-o".to_string(),
            "/dev/null".to_string(),
            "-w".to_string(),
            "%{http_code}".to_string(),
            format!("http://127.0.0.1:{port}/"),
        ];
        if let Ok((true, out, _)) =
            crate::features::containers::run_bounded("curl", &args, 10).await
        {
            let code = out.trim();
            if code == "200" || code == "301" || code == "302" {
                return true;
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    }
    false
}

async fn wp_cli(container: &str, script: &str, envs: &[String]) -> Result<String, String> {
    // Ensure the phar exists and passes upstream SHA-512 verification (or an
    // operator-pinned SHA-256 via CARBON_WP_CLI_SHA256) before executing it.
    let verify_cmd = if let Ok(pin) = std::env::var("CARBON_WP_CLI_SHA256") {
        let pin = pin.trim().to_ascii_lowercase();
        if pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit()) {
            format!(
                "test -f /tmp/wp-cli.phar || (curl -fsSL -o /tmp/wp-cli.phar.tmp https://raw.githubusercontent.com/wp-cli/builds/gh-pages/phar/wp-cli.phar && echo '{pin}  /tmp/wp-cli.phar.tmp' | sha256sum -c - && mv /tmp/wp-cli.phar.tmp /tmp/wp-cli.phar || (rm -f /tmp/wp-cli.phar.tmp; exit 1))"
            )
        } else {
            return Err("CARBON_WP_CLI_SHA256 must be a 64-character hex digest".to_string());
        }
    } else {
        "test -f /tmp/wp-cli.phar || (curl -fsSL -o /tmp/wp-cli.phar.tmp https://raw.githubusercontent.com/wp-cli/builds/gh-pages/phar/wp-cli.phar && curl -fsSL -o /tmp/wp-cli.phar.sha512 https://raw.githubusercontent.com/wp-cli/builds/gh-pages/phar/wp-cli.phar.sha512 && echo \"$(cat /tmp/wp-cli.phar.sha512)  /tmp/wp-cli.phar.tmp\" | sha512sum -c - && rm -f /tmp/wp-cli.phar.sha512 && mv /tmp/wp-cli.phar.tmp /tmp/wp-cli.phar || (rm -f /tmp/wp-cli.phar.tmp /tmp/wp-cli.phar.sha512; exit 1))".to_string()
    };
    let download = vec![
        "exec".to_string(),
        container.to_string(),
        "sh".to_string(),
        "-c".to_string(),
        verify_cmd,
    ];
    match crate::features::containers::run_bounded("docker", &download, 180).await {
        Ok((true, _, _)) => {}
        Ok((false, _, e)) => return Err(format!("wp-cli download/verify failed: {}", e.trim())),
        Err(e) => return Err(e),
    }
    let mut args = vec!["exec".to_string()];
    for kv in envs {
        args.push("-e".to_string());
        args.push(kv.clone());
    }
    args.push(container.to_string());
    args.push("sh".to_string());
    args.push("-c".to_string());
    args.push(format!(
        "php /tmp/wp-cli.phar --path=/var/www/html {script}"
    ));
    match crate::features::containers::run_bounded("docker", &args, 300).await {
        Ok((true, out, _)) => Ok(out),
        Ok((false, out, err)) => Err(format!("{out} {err}").trim().to_string()),
        Err(e) => Err(e),
    }
}

/// `POST /api/wordpress/provision` — full-stack WordPress install.
pub async fn provision_wordpress(Json(body): Json<ProvisionBody>) -> impl IntoResponse {
    let domain = body.domain.trim().to_ascii_lowercase();
    let title = body
        .title
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| domain.clone());
    let admin_user = body.admin_user.trim().to_string();
    let admin_email = body.admin_email.trim().to_string();
    let bad = |msg: &str| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": msg })),
        )
            .into_response()
    };
    if !crate::features::sites::vhosts::is_valid_domain(&domain) {
        return bad("a valid domain is required");
    }
    if admin_user.is_empty()
        || admin_user.len() > 60
        || !admin_user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return bad("admin_user must be 1-60 chars of letters, digits, - _ .");
    }
    if !admin_email.contains('@') || admin_email.chars().any(|c| c.is_whitespace()) {
        return bad("a valid admin_email is required");
    }
    if let Err(e) = crate::features::identity::auth::validate_password(&body.admin_password) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    if admin_password_is_username(&body.admin_password, &admin_user) {
        return bad("admin password must differ from the admin username");
    }
    if !valid_wp_title(&title) {
        return bad("title contains unsupported characters");
    }
    let mut records = load_records();
    if records.iter().any(|r| r.domain == domain) {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": format!("WordPress site for {domain} already exists") })),
        )
            .into_response();
    }

    let stack = format!("wp-{}", crate::features::sites::vhosts::slugify(&domain));
    // Allocate a loopback host port for the WordPress container.
    let used = match crate::features::containers::run_bounded(
        "docker",
        &[
            "ps".to_string(),
            "--format".to_string(),
            "{{.Ports}}".to_string(),
        ],
        30,
    )
    .await
    {
        Ok((_, out, _)) => crate::features::deploys::pipelines::parse_used_ports(&out),
        Err(_) => std::collections::HashSet::new(),
    };
    let Some(port) = crate::features::deploys::pipelines::allocate_preview_port(&used) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "no free host port in preview range" })),
        )
            .into_response();
    };
    let db_pass = crate::features::identity::auth::random_hex(20);
    let root_pass = crate::features::identity::auth::random_hex(20);
    let stack_dir = crate::platform::paths::compose_dir().join(&stack);
    if let Err(e) = std::fs::create_dir_all(&stack_dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let env_content =
        format!("CARBON_WP_DB_PASSWORD={db_pass}\nCARBON_WP_ROOT_PASSWORD={root_pass}\n");
    if let Err(e) = crate::platform::paths::atomic_write(
        &crate::features::containers::stack_env_path(&stack),
        env_content,
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let yaml = format!(
        "services:\n  db:\n    image: mariadb:11\n    restart: unless-stopped\n    environment:\n      MARIADB_DATABASE: wordpress\n      MARIADB_USER: wp\n      MARIADB_PASSWORD: ${{CARBON_WP_DB_PASSWORD}}\n      MARIADB_ROOT_PASSWORD: ${{CARBON_WP_ROOT_PASSWORD}}\n    volumes:\n      - wp_db:/var/lib/mysql\n  wordpress:\n    image: wordpress:6-apache\n    restart: unless-stopped\n    depends_on:\n      - db\n    ports:\n      - \"127.0.0.1:{port}:80\"\n    environment:\n      WORDPRESS_DB_HOST: db\n      WORDPRESS_DB_USER: wp\n      WORDPRESS_DB_PASSWORD: ${{CARBON_WP_DB_PASSWORD}}\n      WORDPRESS_DB_NAME: wordpress\n    volumes:\n      - wp_data:/var/www/html\nvolumes:\n  wp_db:\n  wp_data:\n"
    );
    let dep_resp = axum::response::IntoResponse::into_response(
        crate::features::containers::compose_deploy(Json(
            crate::features::containers::ComposeDeployRequest {
                name: stack.clone(),
                yaml,
            },
        ))
        .await,
    );
    if !dep_resp.status().is_success() {
        let bytes = axum::body::to_bytes(dep_resp.into_body(), 1024 * 1024)
            .await
            .unwrap_or_default();
        let msg = String::from_utf8_lossy(&bytes).trim().to_string();
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": format!("stack deploy failed: {msg}") })),
        )
            .into_response();
    }
    // Wait for the container, then for WordPress HTTP to answer.
    let mut container = None;
    for _ in 0..30 {
        if let Some(id) = find_wp_container(&stack).await {
            container = Some(id);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    let Some(container) = container else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": "wordpress container did not start" })),
        )
            .into_response();
    };
    if !wait_http_ok(port, 180).await {
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": "wordpress HTTP did not come up within 180s" })),
        )
            .into_response();
    }
    let scheme = if body.with_ssl { "https" } else { "http" };
    let wp_url = format!("{scheme}://{domain}");
    let envs = vec![
        format!("WP_URL={wp_url}"),
        format!("WP_TITLE={title}"),
        format!("WP_ADMIN_USER={admin_user}"),
        format!("WP_ADMIN_PASSWORD={}", body.admin_password),
        format!("WP_ADMIN_EMAIL={admin_email}"),
    ];
    let install_script = "core install --url=\"$WP_URL\" --title=\"$WP_TITLE\" \
        --admin_user=\"$WP_ADMIN_USER\" --admin_password=\"$WP_ADMIN_PASSWORD\" \
        --admin_email=\"$WP_ADMIN_EMAIL\" --skip-email --allow-root";
    if let Err(e) = wp_cli(&container, install_script, &envs).await {
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": format!("wp core install failed: {e}") })),
        )
            .into_response();
    }
    // Publish the domain in front of the stack.
    let site_name = crate::features::sites::vhosts::slugify(&domain);
    let site = match tokio::task::spawn_blocking({
        let site_name = site_name.clone();
        let domain = domain.clone();
        let upstream = format!("http://127.0.0.1:{port}");
        move || {
            crate::features::sites::vhosts::upsert_proxy_site(&site_name, vec![domain], &upstream)
        }
    })
    .await
    {
        Ok(Ok(site)) => site,
        Ok(Err(e)) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": format!("site publish failed: {e}") })),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "publish task failed" })),
            )
                .into_response();
        }
    };
    let mut ssl_applied: Option<bool> = None;
    let mut warning: Option<String> = None;
    if body.with_ssl {
        let issue_body = crate::features::edge::acme::IssueBody {
            domains: vec![domain.clone()],
            challenge: "http-01".to_string(),
            site_id: Some(site.id.clone()),
            staging: body.staging,
        };
        match tokio::task::spawn_blocking(move || {
            crate::features::edge::acme::issue_certificate(issue_body)
        })
        .await
        {
            Ok(Ok(v)) => {
                let applied_ok = v
                    .pointer("/applied/ok")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false);
                ssl_applied = Some(applied_ok);
                if !applied_ok {
                    warning =
                        Some("certificate issued but could not be applied to the site".to_string());
                } else {
                    // Point WP at the https origin now that TLS is live.
                    let https_envs = vec![format!("WP_URL=https://{domain}")];
                    let _ = wp_cli(
                        &container,
                        "option update siteurl \"$WP_URL\" --allow-root && \
                         option update home \"$WP_URL\" --allow-root",
                        &https_envs,
                    )
                    .await;
                }
            }
            Ok(Err(e)) => {
                ssl_applied = Some(false);
                warning = Some(format!("SSL issuance failed (site served over HTTP): {e}"));
            }
            Err(_) => {
                ssl_applied = Some(false);
                warning = Some("SSL issuance task failed (site served over HTTP)".to_string());
            }
        }
    }
    let record = WpRecord {
        domain: domain.clone(),
        site_id: site.id.clone(),
        stack: stack.clone(),
        container: container.clone(),
        port,
        admin_user: admin_user.clone(),
        created_epoch: now_secs(),
        ssl: ssl_applied.unwrap_or(false),
    };
    records.push(record.clone());
    if let Err(e) = save_records(&records) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("wordpress installed but registry save failed: {e}") })),
        )
            .into_response();
    }
    crate::features::observability::activity::record(
        "wordpress",
        &format!("provisioned WordPress for {domain} (stack {stack}, port {port})"),
        "ok",
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "provisioned",
            "domain": domain,
            "url": wp_url,
            "wp_admin_url": format!("{wp_url}/wp-admin/"),
            "admin_user": admin_user,
            "stack": stack,
            "port": port,
            "ssl_applied": ssl_applied,
            "warning": warning,
        })),
    )
        .into_response()
}

fn admin_password_is_username(password: &str, username: &str) -> bool {
    password.eq_ignore_ascii_case(username)
}

/// `GET /api/wordpress` — managed WordPress sites with live site presence.
pub async fn list_wordpress() -> impl IntoResponse {
    let records = load_records();
    let sites = crate::features::sites::vhosts::load_sites();
    let enriched: Vec<serde_json::Value> = records
        .iter()
        .map(|r| {
            let site_present = sites.iter().any(|s| s.id == r.site_id);
            serde_json::json!({
                "domain": r.domain,
                "site_id": r.site_id,
                "stack": r.stack,
                "container": r.container,
                "port": r.port,
                "admin_user": r.admin_user,
                "created_epoch": r.created_epoch,
                "ssl": r.ssl,
                "site_present": site_present,
                "url": format!("{}://{}", if r.ssl { "https" } else { "http" }, r.domain),
                "wp_admin_url": format!("{}://{}/wp-admin/", if r.ssl { "https" } else { "http" }, r.domain),
            })
        })
        .collect();
    Json(serde_json::json!({ "sites": enriched }))
}

#[derive(Deserialize)]
pub struct MaintenanceBody {
    pub enabled: bool,
}

/// `POST /api/wordpress/{domain}/maintenance` — toggle WP maintenance mode
/// by writing/removing `.maintenance` in the WordPress docroot.
pub async fn set_maintenance(
    AxumPath(domain): AxumPath<String>,
    Json(body): Json<MaintenanceBody>,
) -> impl IntoResponse {
    let records = load_records();
    let Some(record) = records.iter().find(|r| r.domain == domain) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "no WordPress site for this domain" })),
        )
            .into_response();
    };
    let script = if body.enabled {
        "printf '%s' '<?php $protocol = \"HTTP/1.1\"; $uptime = 600; http_response_code(503); header(\"Retry-After: 600\"); ?>' > /var/www/html/.maintenance"
    } else {
        "rm -f /var/www/html/.maintenance"
    };
    let args = vec![
        "exec".to_string(),
        record.container.clone(),
        "sh".to_string(),
        "-c".to_string(),
        script.to_string(),
    ];
    match crate::features::containers::run_bounded("docker", &args, 60).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "wordpress",
                &format!(
                    "{} maintenance mode for {domain}",
                    if body.enabled { "enabled" } else { "disabled" }
                ),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "ok", "domain": domain, "maintenance": body.enabled })),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": stderr.trim().to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// `POST /api/wordpress/{domain}/update-core` — `wp core update` in-place.
pub async fn update_core(AxumPath(domain): AxumPath<String>) -> impl IntoResponse {
    let records = load_records();
    let Some(record) = records.iter().find(|r| r.domain == domain) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "no WordPress site for this domain" })),
        )
            .into_response();
    };
    match wp_cli(&record.container, "core update --allow-root", &[]).await {
        Ok(out) => {
            crate::features::observability::activity::record(
                "wordpress",
                &format!("updated WordPress core for {domain}"),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "ok", "domain": domain, "output": out.trim() })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// `DELETE /api/wordpress/{domain}?purge=true` — remove site + stack.
/// Volumes (DB + wp-content) are kept unless `purge=true`.
pub async fn teardown_wordpress(
    AxumPath(domain): AxumPath<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let mut records = load_records();
    let Some(pos) = records.iter().position(|r| r.domain == domain) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "no WordPress site for this domain" })),
        )
            .into_response();
    };
    let record = records.remove(pos);
    crate::features::sites::vhosts::delete_site_by_domain(&record.domain);
    let purge = matches!(q.get("purge").map(|s| s.as_str()), Some("true" | "1"));
    let down = compose_down(&record.stack, purge).await;
    if let Err(e) = save_records(&records) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::features::observability::activity::record(
        "wordpress",
        &format!("tore down WordPress for {domain} (purge={purge})"),
        "ok",
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "deleted",
            "domain": domain,
            "volumes_purged": purge,
            "compose_down": down.is_ok(),
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wp_title_rejects_shell_breakers() {
        assert!(valid_wp_title("My Blog"));
        assert!(valid_wp_title("Café & Tea — 2026"));
        assert!(!valid_wp_title("bad\"title"));
        assert!(!valid_wp_title("bad'title"));
        assert!(!valid_wp_title("$(rm -rf /)"));
        assert!(!valid_wp_title("a\\b"));
        assert!(!valid_wp_title("line\nbreak"));
    }

    #[test]
    fn admin_password_must_differ_from_username() {
        assert!(admin_password_is_username("Admin", "admin"));
        assert!(!admin_password_is_username("s3cret-long-pass", "admin"));
    }
}
