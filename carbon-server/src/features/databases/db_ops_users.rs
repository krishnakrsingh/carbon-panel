//! Database user/role/grant CRUD and password rotation handlers.
//! Extracted from `databases/db_ops.rs`.

use axum::{
    extract::{Path as AxumPath, Query},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use std::collections::HashMap;

use super::db_ops::{
    generate_db_password, is_reserved_user, valid_db_user, valid_host_pattern,
    valid_privilege_preset,
};
use crate::features::databases::engines::{
    container_info, exec_in_container, pg_user, valid_db_name, MYSQL_PW_SNIPPET,
};

fn mysql_escape_single(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

#[cfg(test)]
mod tests {
    use super::valid_redis_credential;

    #[test]
    fn redis_credentials_reject_acl_injection() {
        assert!(valid_redis_credential("StrongPass123"));
        assert!(valid_redis_credential("p@ss-word_1.2+3=4"));
        assert!(!valid_redis_credential("pw on +@all"));
        assert!(!valid_redis_credential(
            "pw\nACL SETUSER evil on >x +@all ~*"
        ));
        assert!(!valid_redis_credential(""));
        assert!(!valid_redis_credential(&"a".repeat(129)));
    }
}

fn pg_escape_single(s: &str) -> String {
    s.replace('\'', "''")
}

/// Redis ACL lines are newline/space delimited and fed over stdin; a password
/// or username containing whitespace/control characters could inject extra
/// ACL commands (`ACL SETUSER attacker on >x +@all ~*`).
fn valid_redis_credential(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '#' | '%' | '+' | '=')
        })
}

// ---------- User & Role CRUD (DB-02) ----------

pub async fn list_users(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return crate::core::error::CarbonError::new(c, e).into_response(),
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
            return crate::core::error::CarbonError::bad_request("user management not supported for this engine").into_response()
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
        Ok((false, _, stderr)) => {
            crate::core::error::CarbonError::internal(stderr.trim()).into_response()
        }
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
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
        Err((c, e)) => return crate::core::error::CarbonError::new(c, e).into_response(),
    };
    let username = body.username.trim().to_string();
    if !valid_db_user(&username) || is_reserved_user(&info.engine, &username) {
        return crate::core::error::CarbonError::bad_request("invalid or reserved username")
            .into_response();
    }
    let host = body.host.as_deref().unwrap_or("%").trim().to_string();
    if !valid_host_pattern(&host) {
        return crate::core::error::CarbonError::bad_request("invalid host pattern")
            .into_response();
    }
    let Some(priv_preset) =
        valid_privilege_preset(body.privilege.as_deref().unwrap_or("readwrite"))
    else {
        return crate::core::error::CarbonError::bad_request(
            "privilege must be read, readwrite, or admin",
        )
        .into_response();
    };
    let db_name = body.database.as_deref().unwrap_or("").trim().to_string();
    if !db_name.is_empty() && !valid_db_name(&db_name) {
        return crate::core::error::CarbonError::bad_request("invalid database name")
            .into_response();
    }
    let generated = body
        .password
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| generate_db_password(24));
    if generated.len() < 8 {
        return crate::core::error::CarbonError::bad_request(
            "password must be at least 8 characters",
        )
        .into_response();
    }
    if info.engine == "Redis" && !valid_redis_credential(&generated) {
        return crate::core::error::CarbonError::bad_request(
            "Redis passwords may only contain letters, digits, and - _ . @ # % + = (max 128 chars)",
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
            return crate::core::error::CarbonError::bad_request(
                "user creation not supported for this engine",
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
        Ok((false, _, stderr)) => {
            crate::core::error::CarbonError::internal(stderr.trim()).into_response()
        }
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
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
        Err((c, e)) => return crate::core::error::CarbonError::new(c, e).into_response(),
    };
    if !valid_db_user(&username) || is_reserved_user(&info.engine, &username) {
        return crate::core::error::CarbonError::bad_request("invalid or reserved username")
            .into_response();
    }
    let host = body.host.as_deref().unwrap_or("%").trim().to_string();
    if !valid_host_pattern(&host) {
        return crate::core::error::CarbonError::bad_request("invalid host pattern")
            .into_response();
    }
    let new_pw = body
        .password
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| generate_db_password(24));
    if new_pw.len() < 8 {
        return crate::core::error::CarbonError::bad_request(
            "password must be at least 8 characters",
        )
        .into_response();
    }
    if info.engine == "Redis" && !valid_redis_credential(&new_pw) {
        return crate::core::error::CarbonError::bad_request(
            "Redis passwords may only contain letters, digits, and - _ . @ # % + = (max 128 chars)",
        )
        .into_response();
    }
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
        _ => {
            return crate::core::error::CarbonError::bad_request(
                "password rotation not supported for this engine",
            )
            .into_response()
        }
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
        Ok((false, _, stderr)) => {
            crate::core::error::CarbonError::internal(stderr.trim()).into_response()
        }
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

pub async fn drop_user(
    AxumPath((id, username)): AxumPath<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((c, e)) => return crate::core::error::CarbonError::new(c, e).into_response(),
    };
    if !valid_db_user(&username) || is_reserved_user(&info.engine, &username) {
        return crate::core::error::CarbonError::bad_request(
            "invalid or reserved username; refusing to drop",
        )
        .into_response();
    }
    let host = q.get("host").map(|s| s.trim()).unwrap_or("%");
    if !valid_host_pattern(host) {
        return crate::core::error::CarbonError::bad_request("invalid host pattern")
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
            return crate::core::error::CarbonError::bad_request("drop user not supported for this engine").into_response()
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
        Ok((false, _, stderr)) => {
            crate::core::error::CarbonError::internal(stderr.trim()).into_response()
        }
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

// ---------- Stats, Processes, Slow Log, Tuning, Query (DB-05) ----------
