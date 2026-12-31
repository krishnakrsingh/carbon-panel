//! Pure validation, DB specs, and dry-run planning helpers for `launch_app`.
//! Split from `launch.rs` to keep both modules concise and unit-testable.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::features::identity::auth::ExposureMode;

#[derive(Debug, Clone, Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct LaunchAppInput {
    /// HTTPS/git@ URL or GitHub shorthand `owner/repo` to deploy.
    pub repo_url: String,
    /// Optional git branch (default: `main`).
    #[serde(default)]
    pub branch: Option<String>,
    /// Short app slug (inferred from `repo_url` if omitted).
    #[serde(default)]
    pub name: Option<String>,
    /// Public domain to publish to (e.g. `myapp.com`).
    #[serde(default)]
    pub domain: Option<String>,
    /// Optional database engine: `postgres`, `mariadb`, `mysql`, `redis`, `mongodb`, or `none`.
    #[serde(default)]
    pub database: Option<String>,
    /// Issue & attach Let's Encrypt SSL in `direct` mode (default: `true` when `domain` is set).
    #[serde(default)]
    pub ssl: Option<bool>,
    /// Optional ACME challenge: `"http-01"` (default) or `"dns-01"`.
    #[serde(default)]
    pub ssl_challenge: Option<String>,
    /// Create a daily backup schedule (default: `true` when a database is requested).
    #[serde(default)]
    pub daily_backup: Option<bool>,
    /// Backup retention count (default: `7`, range 1..=50).
    #[serde(default)]
    pub backup_retention: Option<usize>,
    /// Optional app port override (auto-detected from repo if omitted).
    #[serde(default)]
    pub port: Option<u16>,
    /// Publishing mode override: `"direct"` or `"tunnel"`. Defaults to server profile.
    #[serde(default)]
    pub mode: Option<String>,
    /// Optional extra environment variables written to the pipeline's `0600` `.env`.
    #[serde(default)]
    pub env: Option<HashMap<String, String>>,
    /// Auto-upsert Cloudflare DNS record when Cloudflare is connected (default: `true`).
    #[serde(default)]
    pub auto_dns: Option<bool>,
    /// Enable Cloudflare orange-cloud proxy for auto-created A records (default: `true` with DNS-01).
    #[serde(default)]
    pub proxied: Option<bool>,
    /// Auto-register GitHub push/PR webhook when GitHub & public_url are configured (default: `true`).
    #[serde(default)]
    pub auto_webhook: Option<bool>,
    /// Preview the exact launch plan & risk summary without changing anything.
    #[serde(default)]
    pub dry_run: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DbSpec {
    pub engine: &'static str,
    pub image: &'static str,
    pub container_port: u16,
    pub default_host_port: u16,
    pub env_key: &'static str,
    /// Where the engine image keeps its data inside the container.
    pub data_dir: &'static str,
}

/// Choose the loopback host port for a DB container. Uses `preferred` when it
/// is free on 127.0.0.1, otherwise falls back to an OS-assigned free port so a
/// host service already on the default port (e.g. PostgreSQL 5432) does not
/// break app launches.
pub fn choose_host_port(preferred: u16) -> u16 {
    if std::net::TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return preferred;
    }
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
        .unwrap_or(preferred)
}

/// Derive a clean URL-safe app slug from an explicit name or git repository URL.
pub fn derive_app_name(explicit: Option<&str>, repo_url: &str) -> String {
    let raw = explicit
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let tail = repo_url
                .trim()
                .trim_end_matches('/')
                .rsplit(['/', ':'])
                .next()
                .unwrap_or("app");
            tail.strip_suffix(".git").unwrap_or(tail).to_string()
        });
    let slug: String = raw
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "app".to_string()
    } else {
        trimmed.chars().take(40).collect()
    }
}

/// Map a requested database alias to its loopback-bound container spec.
pub fn resolve_db_spec(raw: Option<&str>) -> Result<Option<DbSpec>, String> {
    let Some(v) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    match v.to_ascii_lowercase().as_str() {
        "none" | "false" | "no" => Ok(None),
        "postgres" | "postgresql" | "pg" => Ok(Some(DbSpec {
            engine: "postgres",
            image: "postgres:16-alpine",
            container_port: 5432,
            default_host_port: 5432,
            env_key: "DATABASE_URL",
            data_dir: "/var/lib/postgresql/data",
        })),
        "mariadb" => Ok(Some(DbSpec {
            engine: "mariadb",
            image: "mariadb:11",
            container_port: 3306,
            default_host_port: 3306,
            env_key: "DATABASE_URL",
            data_dir: "/var/lib/mysql",
        })),
        "mysql" => Ok(Some(DbSpec {
            engine: "mysql",
            image: "mysql:8.4",
            container_port: 3306,
            default_host_port: 3307,
            env_key: "DATABASE_URL",
            data_dir: "/var/lib/mysql",
        })),
        "redis" | "valkey" => Ok(Some(DbSpec {
            engine: "redis",
            image: "redis:7-alpine",
            container_port: 6379,
            default_host_port: 6379,
            env_key: "REDIS_URL",
            data_dir: "/data",
        })),
        "mongo" | "mongodb" => Ok(Some(DbSpec {
            engine: "mongodb",
            image: "mongo:7",
            container_port: 27017,
            default_host_port: 27017,
            env_key: "MONGODB_URL",
            data_dir: "/data/db",
        })),
        other => Err(format!(
            "unsupported database '{other}' (supported: postgres, mariadb, mysql, redis, mongodb, none)"
        )),
    }
}

pub fn db_name_for_app(app_name: &str) -> String {
    let cleaned: String = app_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "app_db".to_string()
    } else {
        trimmed.chars().take(32).collect()
    }
}

/// Build the DB container environment and the connection URL injected into
/// the app's `.env`. `host` is the address the *app container* uses: the DB
/// container name on the shared Docker network (not `127.0.0.1`, which inside
/// an app container points at the app itself). The DB port stays published on
/// host loopback for operator tooling.
pub fn db_env_and_url(
    spec: &DbSpec,
    db_name: &str,
    password: &str,
    host: &str,
) -> (Vec<String>, String) {
    match spec.engine {
        "postgres" => (
            vec![
                format!("POSTGRES_PASSWORD={password}"),
                format!("POSTGRES_DB={db_name}"),
            ],
            format!(
                "postgresql://postgres:{password}@{host}:{}/{db_name}",
                spec.container_port
            ),
        ),
        "mariadb" => (
            vec![
                format!("MARIADB_ROOT_PASSWORD={password}"),
                format!("MARIADB_DATABASE={db_name}"),
            ],
            format!(
                "mysql://root:{password}@{host}:{}/{db_name}",
                spec.container_port
            ),
        ),
        "mysql" => (
            vec![
                format!("MYSQL_ROOT_PASSWORD={password}"),
                format!("MYSQL_DATABASE={db_name}"),
            ],
            format!(
                "mysql://root:{password}@{host}:{}/{db_name}",
                spec.container_port
            ),
        ),
        "redis" => (vec![], format!("redis://{host}:{}", spec.container_port)),
        "mongodb" => (
            vec![
                "MONGO_INITDB_ROOT_USERNAME=root".to_string(),
                format!("MONGO_INITDB_ROOT_PASSWORD={password}"),
            ],
            format!(
                "mongodb://root:{password}@{host}:{}/{db_name}?authSource=admin",
                spec.container_port
            ),
        ),
        _ => (vec![], String::new()),
    }
}

/// Human-readable one-line risk summary shown in the operator approval prompt.
pub fn approval_summary(input: &LaunchAppInput) -> String {
    let name = derive_app_name(input.name.as_deref(), &input.repo_url);
    let domain = input.domain.as_deref().unwrap_or("(no domain)");
    let db = input.database.as_deref().unwrap_or("none");
    let backup = if input.daily_backup.unwrap_or(db != "none") {
        "daily-backup"
    } else {
        "no-backup"
    };
    format!("launch {name} -> {domain} (db={db}, {backup})")
}

/// Build a safe, deterministic dry-run plan without mutating the host.
pub fn build_launch_plan(
    input: &LaunchAppInput,
    default_mode: &ExposureMode,
) -> Result<Value, String> {
    let repo = crate::features::deploys::github::normalize_repo_url(&input.repo_url);
    if !repo.starts_with("https://") && !repo.starts_with("git@") {
        return Err("repo_url must be https://, git@, or GitHub shorthand owner/repo".to_string());
    }
    crate::features::deploys::pipelines::validate_repo_url(&repo)?;
    let gh_connected = crate::features::deploys::github::load_github_config().is_some();
    let cf_cfg = crate::features::edge::tunnel::load_cf_config();
    let name = derive_app_name(input.name.as_deref(), &repo);
    let domain = input
        .domain
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    let mode = match input.mode.as_deref().map(|s| s.trim().to_ascii_lowercase()) {
        Some(ref m) if m == "direct" => "direct",
        Some(ref m) if m == "tunnel" => "tunnel",
        Some(m) => {
            return Err(format!(
                "invalid mode '{m}' (expected 'direct' or 'tunnel')"
            ))
        }
        None => match default_mode {
            ExposureMode::Direct => "direct",
            ExposureMode::Tunnel => "tunnel",
        },
    };
    if mode == "direct" {
        if let Some(ref d) = domain {
            if !crate::features::sites::vhosts::is_valid_domain(d) {
                return Err(format!("invalid domain '{d}'"));
            }
        }
    }
    let db_spec = resolve_db_spec(input.database.as_deref())?;
    let want_ssl = input.ssl.unwrap_or(domain.is_some());
    let want_backup = input.daily_backup.unwrap_or(db_spec.is_some());
    let retention = input.backup_retention.unwrap_or(7).clamp(1, 50);
    let branch = input
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");
    crate::features::deploys::pipelines::validate_git_branch(branch)?;
    let db_name = db_spec.as_ref().map(|_| db_name_for_app(&name));
    let domain_in_cf = domain
        .as_deref()
        .zip(cf_cfg.as_ref())
        .is_some_and(|(d, c)| crate::features::edge::cf_zone::domain_in_zone(d, &c.zone_name));
    let auto_dns = input.auto_dns.unwrap_or(domain_in_cf);
    let proxied = input.proxied.unwrap_or(domain_in_cf);
    let effective_challenge =
        input
            .ssl_challenge
            .as_deref()
            .unwrap_or(if domain_in_cf { "dns-01" } else { "http-01" });
    let is_gh_repo = crate::features::deploys::github::parse_github_owner_repo(&repo).is_some();
    let auto_webhook = input.auto_webhook.unwrap_or(gh_connected && is_gh_repo);

    let db_container = db_spec.as_ref().map(|_| format!("carbon-db-{name}"));
    let db_volume = db_spec
        .as_ref()
        .map(|s| format!("carbon_{name}_{}_data", s.engine));

    let mut steps = vec![format!(
        "Inspect {repo} (branch '{branch}') with detect_repo_stack{}",
        if gh_connected && is_gh_repo {
            " (using connected GitHub auth)"
        } else {
            ""
        }
    )];
    if let (Some(spec), Some(ct_name), Some(volume)) =
        (db_spec.as_ref(), db_container.as_ref(), db_volume.as_ref())
    {
        steps.push(format!(
            "Ensure shared Docker network {}; start loopback-bound {} container '{ct_name}' ({}) with volume '{volume}:{}', attach it to {}, and inject {} pointing at '{ct_name}:{}' into the pipeline's 0600 .env",
            crate::platform::docker_client::APP_NETWORK,
            spec.engine,
            spec.image,
            spec.data_dir,
            crate::platform::docker_client::APP_NETWORK,
            spec.env_key,
            spec.container_port
        ));
    }
    steps.push(format!(
        "Create & trigger deploy pipeline '{name}'{} (target detected from repo, else Dockerfile; app container joins {})",
        input
            .port
            .map(|p| format!(" on port {p}"))
            .unwrap_or_else(|| " (auto-detected port)".to_string()),
        crate::platform::docker_client::APP_NETWORK
    ));
    if auto_webhook && is_gh_repo {
        steps
            .push("Auto-register GitHub HMAC push/PR webhook for zero-touch redeploys".to_string());
    }
    if let Some(ref d) = domain {
        if auto_dns && mode == "direct" && domain_in_cf {
            steps.push(format!(
                "Upsert Cloudflare DNS A record for {d} -> VPS IP (proxied={proxied})"
            ));
        }
        steps.push(format!("Publish '{name}' to {d} via {mode} mode"));
        if want_ssl && mode == "direct" {
            steps.push(format!(
                "Request & attach Let's Encrypt TLS cert for {d} ({effective_challenge})"
            ));
        }
    }
    let backup_target = if want_backup {
        let target = match (db_spec.as_ref(), db_name.as_ref(), db_container.as_ref()) {
            (Some(_), Some(dn), Some(ct)) => {
                format!("db:<container_id>:{dn} (from container '{ct}')")
            }
            _ => "compose".to_string(),
        };
        let target_desc = match (db_spec.as_ref(), db_name.as_ref()) {
            (Some(spec), Some(dn)) => format!(
                "daily {} dump of '{dn}' (target {target}, container {})",
                spec.engine,
                db_container.as_deref().unwrap_or("")
            ),
            _ => "daily compose stack backup".to_string(),
        };
        steps.push(format!(
            "Create backup policy '{name}-daily' for {target_desc} with retention={retention}"
        ));
        Some(target)
    } else {
        None
    };

    let mut undo_parts: Vec<String> = vec!["remove app container carbon-<pipeline_id>".to_string()];
    if let (Some(ct_name), Some(volume)) = (db_container.as_ref(), db_volume.as_ref()) {
        undo_parts.push(format!("remove DB container {ct_name} and volume {volume}"));
    }
    if domain.is_some() {
        undo_parts.push("remove published nginx site / tunnel route".to_string());
    }
    if want_backup {
        undo_parts.push("delete backup policy".to_string());
    }
    if auto_webhook && is_gh_repo {
        undo_parts.push("delete created GitHub webhook".to_string());
    }
    if auto_dns && mode == "direct" && domain_in_cf {
        undo_parts.push("delete created Cloudflare DNS record".to_string());
    }
    undo_parts.push("delete deploy pipeline record".to_string());
    steps.push(format!(
        "Record a single composite undo snapshot for 1-click rollback: {}",
        undo_parts.join(", ")
    ));

    Ok(json!({
        "dry_run": true,
        "status": "dry_run",
        "app_name": name,
        "repo_url": repo,
        "branch": branch,
        "domain": domain,
        "url": domain.as_ref().map(|d| {
            if mode == "tunnel" || (want_ssl && mode == "direct") {
                format!("https://{d}")
            } else {
                format!("http://{d}")
            }
        }),
        "mode": mode,
        "network": db_spec.as_ref().map(|_| crate::platform::docker_client::APP_NETWORK),
        "database": db_spec.as_ref().map(|s| json!({
            "engine": s.engine,
            "image": s.image,
            "container": db_container,
            "volume": db_volume,
            "data_dir": s.data_dir,
            "db_name": db_name,
            "env_key": s.env_key,
            "host": db_container,
            "container_port": s.container_port,
            "bound": format!("127.0.0.1:{}", s.default_host_port),
        })),
        "ssl": want_ssl && domain.is_some(),
        "ssl_challenge": effective_challenge,
        "auto_dns": auto_dns && mode == "direct" && domain_in_cf,
        "proxied": proxied,
        "auto_webhook": auto_webhook && is_gh_repo,
        "integrations_ready": {
            "github": gh_connected,
            "cloudflare": cf_cfg.is_some(),
            "domain_in_cf_zone": domain_in_cf,
        },
        "daily_backup": want_backup,
        "backup_policy_name": if want_backup { Some(format!("{name}-daily")) } else { None },
        "backup_target": backup_target,
        "backup_retention": retention,
        "undo_preview": {
            "steps": undo_parts,
        },
        "steps": steps,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derive_app_name_handles_urls_and_explicit_names() {
        assert_eq!(
            derive_app_name(None, "https://github.com/acme/My_Cool.App.git"),
            "my-cool-app"
        );
        assert_eq!(
            derive_app_name(Some("My SaaS!"), "https://github.com/acme/x.git"),
            "my-saas"
        );
        assert_eq!(
            derive_app_name(None, "git@github.com:acme/api-server.git"),
            "api-server"
        );
    }

    #[test]
    fn resolve_db_spec_supports_common_engines_and_rejects_unknown() {
        assert!(resolve_db_spec(None).unwrap().is_none());
        assert!(resolve_db_spec(Some("none")).unwrap().is_none());
        assert_eq!(
            resolve_db_spec(Some("postgres")).unwrap().unwrap().engine,
            "postgres"
        );
        assert_eq!(
            resolve_db_spec(Some("pg")).unwrap().unwrap().env_key,
            "DATABASE_URL"
        );
        assert_eq!(
            resolve_db_spec(Some("redis")).unwrap().unwrap().env_key,
            "REDIS_URL"
        );
        assert!(resolve_db_spec(Some("oracle")).is_err());
    }

    #[test]
    fn db_url_targets_container_name_and_engine_data_dir() {
        let pg = resolve_db_spec(Some("postgres")).unwrap().unwrap();
        assert_eq!(pg.data_dir, "/var/lib/postgresql/data");
        let (env, url) = db_env_and_url(&pg, "app_db", "secret", "carbon-db-app");
        assert!(env.iter().any(|e| e == "POSTGRES_PASSWORD=secret"));
        assert_eq!(
            url,
            "postgresql://postgres:secret@carbon-db-app:5432/app_db"
        );
        let my = resolve_db_spec(Some("mysql")).unwrap().unwrap();
        assert_eq!(my.data_dir, "/var/lib/mysql");
        let (_, my_url) = db_env_and_url(&my, "app_db", "secret", "carbon-db-app");
        assert!(my_url.contains("@carbon-db-app:3306/"));
    }

    #[test]
    fn dry_run_builds_complete_plan_without_mutating() {
        let input = LaunchAppInput {
            repo_url: "https://github.com/acme/saas-app.git".into(),
            branch: Some("main".into()),
            name: None,
            domain: Some("myapp.com".into()),
            database: Some("postgres".into()),
            ssl: Some(true),
            ssl_challenge: None,
            daily_backup: Some(true),
            backup_retention: Some(14),
            port: None,
            mode: Some("direct".into()),
            env: None,
            auto_dns: None,
            proxied: None,
            auto_webhook: None,
            dry_run: Some(true),
        };
        let plan = build_launch_plan(&input, &ExposureMode::Direct).expect("dry run plan");
        assert_eq!(plan["dry_run"], true);
        assert_eq!(plan["app_name"], "saas-app");
        assert_eq!(plan["domain"], "myapp.com");
        assert_eq!(plan["database"]["engine"], "postgres");
        assert_eq!(plan["ssl"], true);
        assert_eq!(plan["backup_retention"], 14);
        assert!(plan["steps"].as_array().unwrap().len() >= 5);
        // Dry-run mirrors what execute_launch actually provisions.
        assert_eq!(plan["status"], "dry_run");
        assert_eq!(plan["url"], "https://myapp.com");
        assert_eq!(plan["network"], "carbon-apps");
        assert_eq!(plan["database"]["container"], "carbon-db-saas-app");
        assert_eq!(plan["database"]["host"], "carbon-db-saas-app");
        assert_eq!(plan["database"]["volume"], "carbon_saas-app_postgres_data");
        assert_eq!(plan["database"]["data_dir"], "/var/lib/postgresql/data");
        assert_eq!(plan["database"]["container_port"], 5432);
        assert_eq!(plan["database"]["bound"], "127.0.0.1:5432");
        assert_eq!(
            plan["backup_target"],
            "db:<container_id>:saas_app (from container 'carbon-db-saas-app')"
        );
        assert_eq!(plan["backup_policy_name"], "saas-app-daily");
        let steps = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(steps.contains("carbon-apps"));
        assert!(steps.contains("carbon-db-saas-app"));
        assert!(steps.contains("carbon_saas-app_postgres_data"));
        assert!(steps.contains("carbon-db-saas-app:5432"));
        assert!(steps.contains(
            "remove DB container carbon-db-saas-app and volume carbon_saas-app_postgres_data"
        ));
        assert!(plan["undo_preview"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "delete deploy pipeline record"));
    }

    #[test]
    fn choose_host_port_falls_back_when_preferred_is_busy() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = listener.local_addr().unwrap().port();
        let picked = choose_host_port(busy);
        assert_ne!(picked, busy);
        assert!(picked > 0);
        drop(listener);
        // A freshly released port should be usable as preferred again.
        let free = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert_eq!(choose_host_port(free), free);
    }

    #[test]
    fn shorthand_owner_repo_normalizes_cleanly() {
        let input = LaunchAppInput {
            repo_url: "acme/private-saas".into(),
            branch: None,
            name: None,
            domain: Some("saas.example.com".into()),
            database: Some("postgres".into()),
            ssl: Some(true),
            ssl_challenge: None,
            daily_backup: Some(true),
            backup_retention: None,
            port: None,
            mode: Some("direct".into()),
            env: None,
            auto_dns: Some(true),
            proxied: Some(true),
            auto_webhook: Some(true),
            dry_run: Some(true),
        };
        let plan = build_launch_plan(&input, &ExposureMode::Direct).expect("shorthand plan");
        assert_eq!(plan["repo_url"], "https://github.com/acme/private-saas.git");
        assert_eq!(plan["app_name"], "private-saas");
    }

    #[test]
    fn dry_run_rejects_bad_repo_or_domain() {
        let bad_repo = LaunchAppInput {
            repo_url: "ftp://evil.example/repo".into(),
            branch: None,
            name: None,
            domain: None,
            database: None,
            ssl: None,
            ssl_challenge: None,
            daily_backup: None,
            backup_retention: None,
            port: None,
            mode: None,
            env: None,
            auto_dns: None,
            proxied: None,
            auto_webhook: None,
            dry_run: Some(true),
        };
        assert!(build_launch_plan(&bad_repo, &ExposureMode::Direct).is_err());
    }
}
