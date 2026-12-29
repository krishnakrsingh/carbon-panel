//! Deep database administration (`DB-02`, `DB-03`, `DB-05`):
//! user/role/grant CRUD, password rotation, active process list & kill,
//! table/collection sizes, slow-query/log tail, RAM-aware tuning hints,
//! bounded query runner (read-only by default), and one-click Admin UI deploy.
//!
//! Credentials always stay inside the container or travel over stdin/env —
//! generated passwords are returned once on create/rotate and never logged.

use axum::{
    extract::{Path as AxumPath, Query},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::features::databases::engines::{
    container_info, exec_in_container, pg_user, valid_db_name, MYSQL_PW_SNIPPET,
};

const PASSWORD_ALPHABET: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";

pub fn generate_db_password(len: usize) -> String {
    let mut bytes = vec![0u8; len.max(16)];
    OsRng.fill_bytes(&mut bytes);
    bytes
        .into_iter()
        .map(|b| PASSWORD_ALPHABET[(b as usize) % PASSWORD_ALPHABET.len()] as char)
        .collect()
}

/// Strict SQL/Mongo/Redis username validator: prevents quote/command injection.
pub fn valid_db_user(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && n.len() <= 63
        && n.chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub fn valid_host_pattern(host: &str) -> bool {
    let h = host.trim();
    if h.is_empty() || h == "%" || h == "localhost" {
        return true;
    }
    h.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '%' | '/' | '-'))
        && h.len() <= 64
}

pub fn valid_privilege_preset(p: &str) -> Option<&'static str> {
    match p.trim().to_ascii_lowercase().as_str() {
        "read" | "ro" => Some("read"),
        "readwrite" | "rw" => Some("readwrite"),
        "admin" | "all" => Some("admin"),
        _ => None,
    }
}

pub fn is_reserved_user(engine: &str, name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    match engine {
        "PostgreSQL" => {
            matches!(n.as_str(), "postgres" | "pg_database_owner") || n.starts_with("pg_")
        }
        "MariaDB" | "MySQL" => matches!(
            n.as_str(),
            "root" | "mysql.sys" | "mysql.session" | "mysql.infoschema" | "mariadb.sys"
        ),
        "Redis" => n == "default",
        "MongoDB" => matches!(n.as_str(), "root" | "admin"),
        _ => true,
    }
}

/// Pure conservative check rejecting obvious mutating SQL statements when
/// `allow_write` is false. Not a full SQL parser — always backed by DB-level
/// read-only transactions on PostgreSQL.
/// True if `sql` contains more than one statement (a `;` anywhere other
/// than as the final terminator). Read-only mode rejects those outright:
/// `SELECT 1; DROP TABLE users` must never reach the server behind a
/// first-keyword check — especially on MySQL, where DDL implicitly commits
/// past a read-only transaction.
pub fn is_multi_statement(sql: &str) -> bool {
    let trimmed = sql.trim().trim_end_matches(';').trim_end();
    trimmed.contains(';')
}

pub fn is_read_only_sql(sql: &str) -> bool {
    let trimmed = sql.trim();
    if trimmed.is_empty() || is_multi_statement(trimmed) {
        return false;
    }
    let first = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    matches!(
        first.as_str(),
        "SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "WITH" | "TABLE"
    )
}

#[derive(Serialize)]
pub struct TuningRecommendation {
    pub key: &'static str,
    pub value: String,
    pub rationale: &'static str,
}

/// Pure RAM-aware recommended DB tuning values.
pub fn compute_tuning(engine: &str, total_ram_mb: u64) -> Vec<TuningRecommendation> {
    let ram = total_ram_mb.max(256);
    match engine {
        "PostgreSQL" => vec![
            TuningRecommendation {
                key: "shared_buffers",
                value: format!("{}MB", (ram / 4).clamp(64, 16384)),
                rationale: "25% of host RAM for PostgreSQL shared page cache.",
            },
            TuningRecommendation {
                key: "effective_cache_size",
                value: format!("{}MB", ((ram * 3) / 4).clamp(128, 49152)),
                rationale: "Helps query planner estimate OS page cache availability.",
            },
            TuningRecommendation {
                key: "work_mem",
                value: format!("{}MB", (ram / 128).clamp(4, 64)),
                rationale: "Per-sort/hash operation memory (conservative for multi-conn).",
            },
            TuningRecommendation {
                key: "max_connections",
                value: if ram < 2048 {
                    "50"
                } else if ram < 8192 {
                    "100"
                } else {
                    "200"
                }
                .into(),
                rationale: "Avoids OOM spikes from idle connections.",
            },
        ],
        "MariaDB" | "MySQL" => vec![
            TuningRecommendation {
                key: "innodb_buffer_pool_size",
                value: format!("{}M", ((ram * 2) / 5).clamp(128, 32768)),
                rationale: "~40% of RAM keeps hot InnoDB indexes & data resident.",
            },
            TuningRecommendation {
                key: "max_connections",
                value: if ram < 2048 { "60" } else { "150" }.into(),
                rationale: "Balances concurrency with per-connection buffer overhead.",
            },
            TuningRecommendation {
                key: "slow_query_log",
                value: "ON (long_query_time = 1)".into(),
                rationale: "Captures slow queries for the Slow Log viewer.",
            },
        ],
        "Redis" => vec![
            TuningRecommendation {
                key: "maxmemory",
                value: format!("{}mb", (ram / 4).clamp(64, 8192)),
                rationale: "Caps Redis memory so it cannot trigger the OOM killer.",
            },
            TuningRecommendation {
                key: "maxmemory-policy",
                value: "allkeys-lru".into(),
                rationale: "Evicts least-recently-used keys when cap is reached.",
            },
        ],
        _ => vec![TuningRecommendation {
            key: "memory_limit",
            value: format!("{}MB", (ram / 2).clamp(256, 16384)),
            rationale: "Set a container memory cap to protect the host.",
        }],
    }
}

fn mysql_escape_single(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

fn pg_escape_single(s: &str) -> String {
    s.replace('\'', "''")
}

// ---------- User & Role CRUD (DB-02) ----------

pub async fn list_users(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    let user = pg_user(&info);
    let owned: Vec<String> = match info.engine.as_str() {
        "PostgreSQL" => vec![
            "psql".into(),
            "-U".into(),
            user,
            "-d".into(),
            "postgres".into(),
            "-tAc".into(),
            "SELECT rolname || '|' || rolcanlogin || '|' || rolsuper FROM pg_roles WHERE rolname NOT LIKE 'pg_%' ORDER BY 1;".into(),
        ],
        "MariaDB" | "MySQL" => vec![
            "sh".into(),
            "-c".into(),
            format!("{MYSQL_PW_SNIPPET} -N -e \"SELECT User, Host FROM mysql.user ORDER BY User, Host;\""),
        ],
        "Redis" => vec!["redis-cli".into(), "ACL".into(), "LIST".into()],
        "MongoDB" => vec![
            "mongosh".into(),
            "--quiet".into(),
            "--eval".into(),
            "JSON.stringify(db.getSiblingDB('admin').getUsers().users.map(u => ({user:u.user, db:u.db, roles:u.roles.map(r=>r.role)})))".into(),
        ],
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "user management not supported for this engine" })),
            )
                .into_response()
        }
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &refs, None, 30).await {
        Ok((true, stdout, _)) => {
            let text = String::from_utf8_lossy(&stdout);
            let users: Vec<serde_json::Value> = match info.engine.as_str() {
                "PostgreSQL" => text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| {
                        let p: Vec<&str> = l.split('|').collect();
                        serde_json::json!({
                            "name": p.first().copied().unwrap_or(""),
                            "can_login": p.get(1).copied() == Some("t"),
                            "superuser": p.get(2).copied() == Some("t"),
                            "host": "*",
                        })
                    })
                    .collect(),
                "MariaDB" | "MySQL" => text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| {
                        let p: Vec<&str> = l.split('\t').collect();
                        serde_json::json!({
                            "name": p.first().copied().unwrap_or(""),
                            "host": p.get(1).copied().unwrap_or("%"),
                            "can_login": true,
                        })
                    })
                    .collect(),
                "Redis" => text
                    .lines()
                    .filter(|l| l.starts_with("user "))
                    .map(|l| {
                        let name = l.split_whitespace().nth(1).unwrap_or("");
                        let active = l.contains(" on ");
                        serde_json::json!({ "name": name, "can_login": active, "host": "*", "acl": l })
                    })
                    .collect(),
                "MongoDB" => serde_json::from_str::<Vec<serde_json::Value>>(text.trim())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|u| {
                        serde_json::json!({
                            "name": u.get("user").and_then(|v| v.as_str()).unwrap_or(""),
                            "database": u.get("db").and_then(|v| v.as_str()).unwrap_or("admin"),
                            "roles": u.get("roles").cloned().unwrap_or(serde_json::json!([])),
                            "can_login": true,
                        })
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Json(serde_json::json!({ "engine": info.engine, "users": users })).into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct CreateUserBody {
    pub username: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub database: Option<String>,
    #[serde(default)]
    pub privilege: Option<String>, // read | readwrite | admin
    #[serde(default)]
    pub host: Option<String>,
}

pub async fn create_user(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<CreateUserBody>,
) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    let username = body.username.trim().to_string();
    if !valid_db_user(&username) || is_reserved_user(&info.engine, &username) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid or reserved username" })),
        )
            .into_response();
    }
    let host = body.host.as_deref().unwrap_or("%").trim().to_string();
    if !valid_host_pattern(&host) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid host pattern" })),
        )
            .into_response();
    }
    let Some(priv_preset) =
        valid_privilege_preset(body.privilege.as_deref().unwrap_or("readwrite"))
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "privilege must be read, readwrite, or admin" })),
        )
            .into_response();
    };
    let db_name = body.database.as_deref().unwrap_or("").trim().to_string();
    if !db_name.is_empty() && !valid_db_name(&db_name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid database name" })),
        )
            .into_response();
    }
    let generated = body
        .password
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| generate_db_password(24));
    if generated.len() < 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "password must be at least 8 characters" })),
        )
            .into_response();
    }

    let user = pg_user(&info);
    // SQL passed over stdin so password NEVER appears in process argv.
    let (owned, stdin_payload): (Vec<String>, Option<Vec<u8>>) = match info.engine.as_str() {
        "PostgreSQL" => {
            let mut sql = format!(
                "CREATE ROLE \"{username}\" WITH LOGIN PASSWORD '{}';\n",
                pg_escape_single(&generated)
            );
            if !db_name.is_empty() {
                sql.push_str(&format!(
                    "GRANT CONNECT ON DATABASE \"{db_name}\" TO \"{username}\";\n"
                ));
                // Table-level grants in the target database (executed
                // against that db below): CONNECT alone let a fresh
                // "read" user not actually read anything.
                match priv_preset {
                    "read" => {
                        sql.push_str(&format!(
                            "GRANT SELECT ON ALL TABLES IN SCHEMA public TO \"{username}\";\n"
                        ));
                    }
                    "readwrite" => {
                        sql.push_str(&format!(
                                "GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO \"{username}\";\n\
                                 GRANT ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public TO \"{username}\";\n"
                            ));
                    }
                    _ => {}
                }
                if priv_preset == "admin" {
                    sql.push_str(&format!(
                        "GRANT ALL PRIVILEGES ON DATABASE \"{db_name}\" TO \"{username}\";\n"
                    ));
                }
            } else if priv_preset == "admin" {
                sql.push_str(&format!("ALTER ROLE \"{username}\" WITH SUPERUSER;\n"));
            }
            // psql without -d defaults to a database named after the
            // user, which usually doesn't exist — connect explicitly.
            let connect_db: &str = if db_name.is_empty() {
                "postgres"
            } else {
                &db_name
            };
            (
                vec![
                    "psql".into(),
                    "-U".into(),
                    user,
                    "-d".into(),
                    connect_db.to_string(),
                    "-v".into(),
                    "ON_ERROR_STOP=1".into(),
                ],
                Some(sql.into_bytes()),
            )
        }
        "MariaDB" | "MySQL" => {
            let target_db = if db_name.is_empty() { "*" } else { &db_name };
            let grants = match priv_preset {
                "read" => "SELECT, SHOW VIEW",
                "readwrite" => "SELECT, INSERT, UPDATE, DELETE, CREATE, ALTER, INDEX, DROP",
                _ => "ALL PRIVILEGES",
            };
            let db_expr = if target_db == "*" {
                "*.*".to_string()
            } else {
                format!("`{target_db}`.*")
            };
            let sql = format!(
                "CREATE USER IF NOT EXISTS '{username}'@'{host}' IDENTIFIED BY '{}';\n\
                 GRANT {grants} ON {db_expr} TO '{username}'@'{host}';\n\
                 FLUSH PRIVILEGES;\n",
                mysql_escape_single(&generated)
            );
            (
                vec!["sh".into(), "-c".into(), MYSQL_PW_SNIPPET.to_string()],
                Some(sql.into_bytes()),
            )
        }
        "Redis" => {
            let perms = match priv_preset {
                "read" => "+@read -@write ~*",
                "readwrite" => "+@read +@write -@admin ~*",
                _ => "+@all ~*",
            };
            let cmd = format!("ACL SETUSER {username} on >{generated} {perms}\nACL SAVE\n");
            (vec!["redis-cli".into()], Some(cmd.into_bytes()))
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "user creation not supported for this engine" })),
            )
                .into_response()
        }
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &refs, stdin_payload.as_deref(), 30).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "database.user",
                &format!(
                    "created DB user {username} ({priv_preset}) on {}",
                    info.engine
                ),
                "ok",
            );
            Json(serde_json::json!({
                "status": "created",
                "username": username,
                "privilege": priv_preset,
                "password": generated,
                "note": "Password shown once — store it securely."
            }))
            .into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct RotatePasswordBody {
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
}

pub async fn rotate_user_password(
    AxumPath((id, username)): AxumPath<(String, String)>,
    Json(body): Json<RotatePasswordBody>,
) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    if !valid_db_user(&username) || is_reserved_user(&info.engine, &username) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid or reserved username" })),
        )
            .into_response();
    }
    let host = body.host.as_deref().unwrap_or("%").trim().to_string();
    if !valid_host_pattern(&host) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid host pattern" })),
        )
            .into_response();
    }
    let new_pw = body
        .password
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| generate_db_password(24));
    let user = pg_user(&info);
    let (owned, stdin_payload): (Vec<String>, Option<Vec<u8>>) = match info.engine.as_str() {
        "PostgreSQL" => {
            let sql = format!(
                "ALTER ROLE \"{username}\" WITH PASSWORD '{}';\n",
                pg_escape_single(&new_pw)
            );
            (
                vec![
                    "psql".into(),
                    "-U".into(),
                    user,
                    "-d".into(),
                    "postgres".into(),
                    "-v".into(),
                    "ON_ERROR_STOP=1".into(),
                ],
                Some(sql.into_bytes()),
            )
        }
        "MariaDB" | "MySQL" => {
            let sql = format!(
                "ALTER USER '{username}'@'{host}' IDENTIFIED BY '{}';\nFLUSH PRIVILEGES;\n",
                mysql_escape_single(&new_pw)
            );
            (
                vec!["sh".into(), "-c".into(), MYSQL_PW_SNIPPET.to_string()],
                Some(sql.into_bytes()),
            )
        }
        "Redis" => (
            vec!["redis-cli".into()],
            Some(format!("ACL SETUSER {username} resetpass >{new_pw}\nACL SAVE\n").into_bytes()),
        ),
        _ => return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "password rotation not supported for this engine" })),
        )
            .into_response(),
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &refs, stdin_payload.as_deref(), 30).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "database.user",
                &format!("rotated password for DB user {username} on {}", info.engine),
                "ok",
            );
            Json(serde_json::json!({
                "status": "rotated",
                "username": username,
                "password": new_pw,
                "note": "New password shown once."
            }))
            .into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn drop_user(
    AxumPath((id, username)): AxumPath<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    if !valid_db_user(&username) || is_reserved_user(&info.engine, &username) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid or reserved username; refusing to drop" })),
        )
            .into_response();
    }
    let host = q.get("host").map(|s| s.trim()).unwrap_or("%");
    if !valid_host_pattern(host) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid host pattern" })),
        )
            .into_response();
    }
    let user = pg_user(&info);
    let owned: Vec<String> = match info.engine.as_str() {
        "PostgreSQL" => vec![
            "psql".into(),
            "-U".into(),
            user,
            "-d".into(),
            "postgres".into(),
            "-v".into(),
            "ON_ERROR_STOP=1".into(),
            "-c".into(),
            format!("DROP ROLE IF EXISTS \"{username}\";"),
        ],
        "MariaDB" | "MySQL" => vec![
            "sh".into(),
            "-c".into(),
            format!("{MYSQL_PW_SNIPPET} -e \"DROP USER IF EXISTS '{username}'@'{host}'; FLUSH PRIVILEGES;\""),
        ],
        "Redis" => vec!["redis-cli".into(), "ACL".into(), "DELUSER".into(), username.clone()],
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "drop user not supported for this engine" })),
            )
                .into_response()
        }
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &refs, None, 30).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "database.user",
                &format!("dropped DB user {username} on {}", info.engine),
                "ok",
            );
            Json(serde_json::json!({ "status": "dropped", "username": username })).into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

// ---------- Stats, Processes, Slow Log, Tuning, Query (DB-05) ----------

pub async fn get_stats(
    AxumPath(id): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    let user = pg_user(&info);
    let db = q
        .get("database")
        .map(|s| s.trim())
        .filter(|s| valid_db_name(s))
        .unwrap_or("postgres");
    let owned: Vec<String> = match info.engine.as_str() {
        "PostgreSQL" => vec![
            "psql".into(),
            "-U".into(),
            user,
            "-d".into(),
            db.into(),
            "-tAc".into(),
            "SELECT json_build_object(\
                'version', version(),\
                'size_bytes', pg_database_size(current_database()),\
                'tables', (SELECT COALESCE(json_agg(t), '[]'::json) FROM (\
                    SELECT relname AS name, pg_total_relation_size(relid) AS size_bytes, n_live_tup AS rows \
                    FROM pg_stat_user_tables ORDER BY size_bytes DESC LIMIT 50) t)\
            );".into(),
        ],
        "MariaDB" | "MySQL" => {
            let db_filter = if db == "postgres" { "" } else { db };
            let where_clause = if db_filter.is_empty() {
                "table_schema NOT IN ('information_schema','mysql','performance_schema','sys')".to_string()
            } else {
                format!("table_schema = '{db_filter}'")
            };
            vec![
                "sh".into(),
                "-c".into(),
                format!(
                    "{MYSQL_PW_SNIPPET} -N -e \"SELECT table_schema, table_name, COALESCE(data_length+index_length,0), COALESCE(table_rows,0) FROM information_schema.TABLES WHERE {where_clause} ORDER BY (data_length+index_length) DESC LIMIT 50;\""
                ),
            ]
        }
        "Redis" => vec!["redis-cli".into(), "INFO".into(), "all".into()],
        _ => {
            return Json(serde_json::json!({
                "engine": info.engine,
                "tables": [],
                "note": "Detailed table stats not yet implemented for this engine."
            }))
            .into_response()
        }
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &refs, None, 30).await {
        Ok((true, stdout, _)) => {
            let text = String::from_utf8_lossy(&stdout);
            match info.engine.as_str() {
                "PostgreSQL" => {
                    let parsed: serde_json::Value =
                        serde_json::from_str(text.trim()).unwrap_or(serde_json::json!({}));
                    Json(serde_json::json!({ "engine": "PostgreSQL", "stats": parsed }))
                        .into_response()
                }
                "MariaDB" | "MySQL" => {
                    let tables: Vec<serde_json::Value> = text
                        .lines()
                        .filter(|l| !l.trim().is_empty())
                        .map(|l| {
                            let p: Vec<&str> = l.split('\t').collect();
                            serde_json::json!({
                                "schema": p.first().copied().unwrap_or(""),
                                "name": p.get(1).copied().unwrap_or(""),
                                "size_bytes": p.get(2).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0),
                                "rows": p.get(3).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0),
                            })
                        })
                        .collect();
                    let total: u64 = tables
                        .iter()
                        .filter_map(|t| t.get("size_bytes").and_then(|v| v.as_u64()))
                        .sum();
                    Json(serde_json::json!({
                        "engine": info.engine,
                        "stats": { "size_bytes": total, "tables": tables }
                    }))
                    .into_response()
                }
                "Redis" => {
                    let mut map = serde_json::Map::new();
                    for line in text.lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if matches!(
                                k,
                                "redis_version"
                                    | "uptime_in_seconds"
                                    | "connected_clients"
                                    | "used_memory"
                                    | "used_memory_human"
                                    | "maxmemory_human"
                                    | "keyspace_hits"
                                    | "keyspace_misses"
                                    | "total_commands_processed"
                            ) {
                                map.insert(k.to_string(), serde_json::json!(v.trim()));
                            }
                        }
                    }
                    Json(serde_json::json!({ "engine": "Redis", "stats": map, "tables": [] }))
                        .into_response()
                }
                _ => {
                    Json(serde_json::json!({ "engine": info.engine, "stats": {} })).into_response()
                }
            }
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn list_processes(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    let user = pg_user(&info);
    let owned: Vec<String> = match info.engine.as_str() {
        "PostgreSQL" => vec![
            "psql".into(),
            "-U".into(),
            user,
            "-d".into(),
            "postgres".into(),
            "-tAc".into(),
            "SELECT pid || '|' || COALESCE(usename,'') || '|' || COALESCE(datname,'') || '|' || COALESCE(state,'') || '|' || left(replace(COALESCE(query,''), E'\\n', ' '), 180) FROM pg_stat_activity WHERE pid <> pg_backend_pid() ORDER BY pid;".into(),
        ],
        "MariaDB" | "MySQL" => vec![
            "sh".into(),
            "-c".into(),
            format!("{MYSQL_PW_SNIPPET} -N -e \"SHOW FULL PROCESSLIST;\""),
        ],
        "Redis" => vec!["redis-cli".into(), "CLIENT".into(), "LIST".into()],
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "process list not supported for this engine" })),
            )
                .into_response()
        }
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &refs, None, 20).await {
        Ok((true, stdout, _)) => {
            let text = String::from_utf8_lossy(&stdout);
            let rows: Vec<serde_json::Value> = match info.engine.as_str() {
                "PostgreSQL" => text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| {
                        let p: Vec<&str> = l.splitn(5, '|').collect();
                        serde_json::json!({
                            "pid": p.first().copied().unwrap_or(""),
                            "user": p.get(1).copied().unwrap_or(""),
                            "database": p.get(2).copied().unwrap_or(""),
                            "state": p.get(3).copied().unwrap_or(""),
                            "query": p.get(4).copied().unwrap_or(""),
                        })
                    })
                    .collect(),
                "MariaDB" | "MySQL" => text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| {
                        let p: Vec<&str> = l.split('\t').collect();
                        serde_json::json!({
                            "pid": p.first().copied().unwrap_or(""),
                            "user": p.get(1).copied().unwrap_or(""),
                            "database": p.get(3).copied().unwrap_or(""),
                            "state": p.get(4).copied().unwrap_or(""),
                            "query": p.get(7).copied().unwrap_or(""),
                        })
                    })
                    .collect(),
                "Redis" => text
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| {
                        let pid = l
                            .split_whitespace()
                            .find_map(|tok| tok.strip_prefix("id="))
                            .unwrap_or("");
                        serde_json::json!({ "pid": pid, "user": "redis", "database": "", "state": "connected", "query": l })
                    })
                    .collect(),
                _ => Vec::new(),
            };
            Json(serde_json::json!({ "engine": info.engine, "processes": rows })).into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn kill_process(AxumPath((id, pid)): AxumPath<(String, u64)>) -> impl IntoResponse {
    if pid == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid process id" })),
        )
            .into_response();
    }
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    let user = pg_user(&info);
    let owned: Vec<String> = match info.engine.as_str() {
        "PostgreSQL" => vec![
            "psql".into(),
            "-U".into(),
            user,
            "-d".into(),
            "postgres".into(),
            "-c".into(),
            format!("SELECT pg_terminate_backend({pid});"),
        ],
        "MariaDB" | "MySQL" => vec![
            "sh".into(),
            "-c".into(),
            format!("{MYSQL_PW_SNIPPET} -e \"KILL {pid};\""),
        ],
        "Redis" => vec![
            "redis-cli".into(),
            "CLIENT".into(),
            "KILL".into(),
            "ID".into(),
            pid.to_string(),
        ],
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "process kill not supported" })),
            )
                .into_response()
        }
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &refs, None, 15).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "database.process",
                &format!("terminated query/connection {pid} on {}", info.engine),
                "ok",
            );
            Json(serde_json::json!({ "status": "terminated", "pid": pid })).into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn get_tuning(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    let snap = crate::features::observability::telemetry::collect_snapshot((0, 0)).0;
    let total_mb = snap.memory.total_kb / 1024;
    let recs = compute_tuning(&info.engine, total_mb);
    Json(serde_json::json!({
        "engine": info.engine,
        "host_ram_mb": total_mb,
        "recommendations": recs,
    }))
    .into_response()
}

pub async fn get_slow_log(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    match crate::features::containers::docker_http_raw(
        "GET",
        &format!("/containers/{id}/logs?stdout=1&stderr=1&tail=200"),
    )
    .await
    {
        Ok((code, raw)) if code < 400 => {
            let cleaned = crate::features::containers::strip_docker_stream_headers(raw.as_bytes());
            let slow_lines: Vec<&str> = cleaned
                .lines()
                .filter(|l| {
                    let low = l.to_ascii_lowercase();
                    low.contains("duration:")
                        || low.contains("slow")
                        || low.contains("query_time")
                        || low.contains("error")
                        || low.contains("warning")
                        || low.contains("fatal")
                })
                .collect();
            Json(serde_json::json!({
                "engine": info.engine,
                "filtered_lines": slow_lines,
                "raw_tail": cleaned.lines().rev().take(80).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>(),
            }))
            .into_response()
        }
        Ok((_, raw)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": raw })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct QueryBody {
    pub sql: String,
    #[serde(default)]
    pub database: Option<String>,
    #[serde(default)]
    pub allow_write: bool,
}

pub async fn run_query(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<QueryBody>,
) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    let sql = body.sql.trim();
    if sql.is_empty() || sql.len() > 16_384 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "query must be 1..16384 bytes" })),
        )
            .into_response();
    }
    if !body.allow_write && !is_read_only_sql(sql) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "read-only mode blocks mutating statements; check 'Allow write' to run explicitly" })),
        )
            .into_response();
    }
    let db = body
        .database
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("postgres");
    if db != "postgres" && !valid_db_name(db) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid database name" })),
        )
            .into_response();
    }
    let user = pg_user(&info);
    let (owned, stdin_payload): (Vec<String>, Vec<u8>) = match info.engine.as_str() {
        "PostgreSQL" => {
            let wrapped = if body.allow_write {
                format!("{sql};\n")
            } else {
                format!("BEGIN READ ONLY;\n{sql};\nROLLBACK;\n")
            };
            (
                vec![
                    "psql".into(),
                    "-U".into(),
                    user,
                    "-d".into(),
                    db.into(),
                    "-P".into(),
                    "pager=off".into(),
                    "-v".into(),
                    "ON_ERROR_STOP=1".into(),
                ],
                wrapped.into_bytes(),
            )
        }
        "MariaDB" | "MySQL" => {
            let db_arg = if db == "postgres" { "" } else { db };
            let cmd = if db_arg.is_empty() {
                MYSQL_PW_SNIPPET.to_string()
            } else {
                format!("{MYSQL_PW_SNIPPET} -D \"$1\"")
            };
            // Read-only mode: run inside a read-only transaction and roll
            // back. Multi-statement input was already rejected above.
            let payload = if body.allow_write {
                format!("{sql};\n")
            } else {
                format!("START TRANSACTION READ ONLY;\n{sql};\nROLLBACK;\n")
            };
            let args = if db_arg.is_empty() {
                vec!["sh".into(), "-c".into(), cmd]
            } else {
                vec!["sh".into(), "-c".into(), cmd, "sh".into(), db_arg.to_string()]
            };
            (args, payload.into_bytes())
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "SQL query runner supports PostgreSQL, MariaDB, and MySQL" })),
            )
                .into_response()
        }
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &refs, Some(&stdin_payload), 15).await {
        Ok((true, stdout, _)) => {
            let mut out = String::from_utf8_lossy(&stdout).to_string();
            if out.len() > 256 * 1024 {
                crate::core::exec::truncate_utf8(&mut out, 256 * 1024);
                out.push_str("\n… [truncated at 256 KiB]");
            }
            Json(serde_json::json!({ "ok": true, "output": out })).into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": stderr.trim() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// Returns the best matching Admin UI template ID for a database engine.
pub fn recommended_admin_ui(engine: &str) -> &'static str {
    match engine {
        "PostgreSQL" => "pgadmin",
        "MariaDB" | "MySQL" => "phpmyadmin",
        "Redis" => "redisinsight",
        "MongoDB" => "mongo-express",
        _ => "adminer",
    }
}

pub async fn get_admin_ui_recommendation(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return (c, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    let rec = recommended_admin_ui(&info.engine);
    let tpl = crate::features::catalog::templates::all_templates()
        .into_iter()
        .find(|t| t.id == rec);
    Json(serde_json::json!({
        "engine": info.engine,
        "recommended_template_id": rec,
        "template": tpl,
        "fallback_template_id": "adminer",
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_and_privilege_validation() {
        assert!(valid_db_user("app_user"));
        assert!(valid_db_user("svc.reader-1"));
        assert!(!valid_db_user(""));
        assert!(!valid_db_user("1bad"));
        assert!(!valid_db_user("a'; DROP TABLE x; --"));
        assert!(is_reserved_user("PostgreSQL", "postgres"));
        assert!(is_reserved_user("MariaDB", "root"));
        assert!(is_reserved_user("Redis", "default"));
        assert!(!is_reserved_user("PostgreSQL", "app_user"));
        assert_eq!(valid_privilege_preset("ro"), Some("read"));
        assert_eq!(valid_privilege_preset("readwrite"), Some("readwrite"));
        assert_eq!(valid_privilege_preset("admin"), Some("admin"));
        assert_eq!(valid_privilege_preset("superdrop"), None);
    }

    #[test]
    fn read_only_sql_guard() {
        assert!(is_read_only_sql("SELECT * FROM users LIMIT 10"));
        assert!(is_read_only_sql("  show tables "));
        assert!(is_read_only_sql("EXPLAIN SELECT 1"));
        assert!(!is_read_only_sql("DROP TABLE users"));
        assert!(!is_read_only_sql("DELETE FROM users"));
        assert!(!is_read_only_sql("UPDATE users SET a=1"));
        assert!(!is_read_only_sql(""));
        // Multi-statement smuggling behind a read-only first keyword
        assert!(!is_read_only_sql("SELECT 1; DROP TABLE users"));
        assert!(is_read_only_sql("SELECT 1;"));
        assert!(is_multi_statement("SELECT 1; SELECT 2"));
        assert!(!is_multi_statement("SELECT 1"));
    }

    #[test]
    fn tuning_scales_with_ram() {
        let small = compute_tuning("PostgreSQL", 1024);
        let big = compute_tuning("PostgreSQL", 16384);
        assert_eq!(small[0].value, "256MB");
        assert_eq!(big[0].value, "4096MB");
        assert_eq!(recommended_admin_ui("PostgreSQL"), "pgadmin");
        assert_eq!(recommended_admin_ui("Redis"), "redisinsight");
    }

    #[test]
    fn password_generator_length_and_charset() {
        let p = generate_db_password(24);
        assert_eq!(p.len(), 24);
        assert!(p.chars().all(|c| c.is_ascii_alphanumeric()));
    }
}
