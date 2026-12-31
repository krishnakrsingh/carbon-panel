//! Database dump and restore handlers (PostgreSQL, MySQL, MariaDB).
//! Extracted from `databases/engines.rs`.

use axum::{
    body::Body,
    extract::Path as AxumPath,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use futures_util::StreamExt;

use super::engines::{
    container_info, exec_in_container, pg_user, sql_engine, valid_db_name, DatabaseNameBody,
    MYSQLDUMP_PW_SNIPPET, MYSQL_PW_SNIPPET,
};

/// Dump a SQL database straight to a `.sql.gz` file on disk (used by
/// scheduled `db:<container_id>:<db_name>` policies in `backups.rs`).
pub async fn dump_database_to_file(
    id: &str,
    name: &str,
    out_path: &std::path::Path,
) -> Result<u64, String> {
    if !valid_db_name(name) {
        return Err("invalid database name".to_string());
    }
    let info = container_info(id).await.map_err(|(_, e)| e)?;
    if !sql_engine(&info.engine) {
        return Err("engine does not support logical SQL backup".to_string());
    }
    let user = pg_user(&info);
    // Dump to a temp file first and fail on dump error before gzipping:
    // `pg_dump | gzip` returns gzip's exit status, so a failed dump used to
    // produce an empty (but "successful") .sql.gz that silently overwrote
    // good scheduled backups.
    const GZIP_TMP: &str =
        "tmp=$(mktemp); {dump} >\"$tmp\" || { rm -f \"$tmp\"; exit 1; }; gzip -c \"$tmp\"; rc=$?; rm -f \"$tmp\"; exit $rc";
    let owned: Vec<String> = if info.engine == "PostgreSQL" {
        vec![
            "sh".into(),
            "-c".into(),
            GZIP_TMP.replace("{dump}", "pg_dump -U \"$1\" -d \"$2\""),
            "sh".into(),
            user,
            name.to_string(),
        ]
    } else {
        vec![
            "sh".into(),
            "-c".into(),
            GZIP_TMP.replace("{dump}", &format!("{MYSQLDUMP_PW_SNIPPET} \"$1\"")),
            "sh".into(),
            name.to_string(),
        ]
    };
    let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
    match exec_in_container(id, &refs, None, 600).await {
        Ok((true, stdout, _)) => {
            if stdout.is_empty() {
                return Err("database dump produced no output".to_string());
            }
            if let Some(parent) = out_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(out_path, &stdout).map_err(|e| e.to_string())?;
            Ok(stdout.len() as u64)
        }
        Ok((false, _, stderr)) => Err(stderr.trim().to_string()),
        Err(e) => Err(e),
    }
}

pub async fn dump_database(
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
    Json(body): Json<DatabaseNameBody>,
) -> impl IntoResponse {
    let compress_gz = q
        .get("compress")
        .map(|s| s.eq_ignore_ascii_case("gz") || s.eq_ignore_ascii_case("gzip"))
        .unwrap_or(false);
    let name = body.name.trim().to_string();
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((code, e)) => return crate::core::error::CarbonError::new(code, e).into_response(),
    };
    if !sql_engine(&info.engine) || !valid_db_name(&name) {
        return crate::core::error::CarbonError::bad_request("invalid database name")
            .into_response();
    }
    let user = pg_user(&info);
    let owned: Vec<String>;
    let args: Vec<&str> = if info.engine == "PostgreSQL" {
        if compress_gz {
            // Temp-file + exit-code check (same reasoning as in
            // `dump_database_to_file`): a pipeline's status is gzip's, so a
            // failed pg_dump must not yield an empty "successful" download.
            owned = vec![
                "sh".into(),
                "-c".into(),
                "tmp=$(mktemp); pg_dump -U \"$1\" -d \"$2\" >\"$tmp\" || { rm -f \"$tmp\"; exit 1; }; gzip -c \"$tmp\"; rc=$?; rm -f \"$tmp\"; exit $rc".into(),
                "sh".into(),
                user.clone(),
                name.clone(),
            ];
        } else {
            owned = vec![
                "pg_dump".into(),
                "-U".into(),
                user.clone(),
                "-d".into(),
                name.clone(),
            ];
        }
        owned.iter().map(|s| s.as_str()).collect()
    } else {
        let script = if compress_gz {
            format!(
                "tmp=$(mktemp); {MYSQLDUMP_PW_SNIPPET} \"$1\" >\"$tmp\" || {{ rm -f \"$tmp\"; exit 1; }}; gzip -c \"$tmp\"; rc=$?; rm -f \"$tmp\"; exit $rc"
            )
        } else {
            format!("{MYSQLDUMP_PW_SNIPPET} \"$1\"")
        };
        owned = vec!["sh".into(), "-c".into(), script, "sh".into(), name.clone()];
        owned.iter().map(|s| s.as_str()).collect()
    };
    let (ctype, ext) = if compress_gz {
        ("application/gzip", "sql.gz")
    } else {
        ("application/sql", "sql")
    };
    match exec_in_container(&id, &args, None, 300).await {
        Ok((true, stdout, _)) if stdout.is_empty() => {
            crate::core::error::CarbonError::internal("database dump produced no output")
                .into_response()
        }
        Ok((true, stdout, _)) => {
            crate::features::observability::activity::record(
                "database",
                &format!("dumped database {name}.{ext} ({} bytes)", stdout.len()),
                "ok",
            );
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, ctype.to_string()),
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{name}.{ext}\""),
                    ),
                ],
                Body::from(stdout),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => {
            crate::core::error::CarbonError::internal(stderr.trim().to_string()).into_response()
        }
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

async fn collect_capped(body: Body, cap: usize) -> Result<Vec<u8>, String> {
    let mut stream = body.into_data_stream();
    let mut out = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        if out.len() + chunk.len() > cap {
            return Err(format!(
                "restore payload exceeds {} MiB cap",
                cap / (1024 * 1024)
            ));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

const MAX_RESTORE_BYTES: usize = 32 * 1024 * 1024;

/// Restore a SQL dump (plain or gzipped) into `name` on the database
/// container `id`. Shared by the HTTP restore endpoint and restoring a
/// `.sql.gz` backup archive from disk.
pub async fn restore_database_from_bytes(
    id: &str,
    name: &str,
    sql: &[u8],
) -> Result<serde_json::Value, (StatusCode, String)> {
    if !valid_db_name(name) {
        return Err((StatusCode::BAD_REQUEST, "invalid database name".into()));
    }
    let info = container_info(id).await?;
    if !sql_engine(&info.engine) {
        return Err((
            StatusCode::BAD_REQUEST,
            "engine does not support SQL restore".into(),
        ));
    }
    if sql.len() > MAX_RESTORE_BYTES {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "restore payload exceeds {} MiB cap",
                MAX_RESTORE_BYTES / (1024 * 1024)
            ),
        ));
    }
    let is_gzip = sql.len() >= 2 && sql[0] == 0x1f && sql[1] == 0x8b;
    // BKP-02: snapshot the database as it exists *before* the restore
    // overwrites it, so a bad dump is itself recoverable. Best-effort - a
    // failed pre-restore dump is logged loudly but does not block the
    // operator's explicitly requested restore.
    let pre_snapshot = crate::features::backups::local::pre_action_db_backup(id, name).await;
    let user = pg_user(&info);
    let owned: Vec<String>;
    let args: Vec<&str> = if info.engine == "PostgreSQL" {
        // Plain `pg_dump` output does not include DROP statements, so restoring
        // into a database that still has the tables fails with "relation
        // already exists". Terminate sessions and recreate the target database
        // (or reset the public schema for `postgres` itself) before loading so
        // restore replaces state exactly.
        let restore = if is_gzip {
            "gzip -dc | psql -U \"$1\" -d \"$2\" -v ON_ERROR_STOP=1"
        } else {
            "psql -U \"$1\" -d \"$2\" -v ON_ERROR_STOP=1"
        };
        let script = if name == "postgres" {
            format!(
                "set -e\npsql -U \"$1\" -d \"$2\" -v ON_ERROR_STOP=1 -c 'DROP SCHEMA public CASCADE; CREATE SCHEMA public;' >/dev/null\n{restore}"
            )
        } else {
            format!(
                "set -e\npsql -U \"$1\" -d postgres -tAc \"SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '$2' AND pid <> pg_backend_pid()\" >/dev/null || true\npsql -U \"$1\" -d postgres -v ON_ERROR_STOP=1 -c \"DROP DATABASE IF EXISTS \\\"$2\\\"\" >/dev/null\npsql -U \"$1\" -d postgres -v ON_ERROR_STOP=1 -c \"CREATE DATABASE \\\"$2\\\"\" >/dev/null\n{restore}"
            )
        };
        owned = vec![
            "sh".into(),
            "-c".into(),
            script,
            "sh".into(),
            user.clone(),
            name.to_string(),
        ];
        owned.iter().map(|s| s.as_str()).collect()
    } else {
        let prefix = if is_gzip { "gzip -dc | " } else { "" };
        owned = vec![
            "sh".into(),
            "-c".into(),
            format!(
                "{MYSQL_PW_SNIPPET} -e \"CREATE DATABASE IF NOT EXISTS $1\" >/dev/null 2>&1 || true; {prefix}{MYSQL_PW_SNIPPET} \"$1\""
            ),
            "sh".into(),
            name.to_string(),
        ];
        owned.iter().map(|s| s.as_str()).collect()
    };
    match exec_in_container(id, &args, Some(sql), 300).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "database",
                &format!("restored dump into {name} ({} bytes)", sql.len()),
                "ok",
            );
            Ok(serde_json::json!({
                "status": "restored",
                "database": name,
                "bytes": sql.len(),
                "pre_restore_snapshot": pre_snapshot,
            }))
        }
        Ok((false, _, stderr)) => {
            Err((StatusCode::INTERNAL_SERVER_ERROR, stderr.trim().to_string()))
        }
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
    }
}

pub async fn restore_database(
    AxumPath(id): AxumPath<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
    body: Body,
) -> impl IntoResponse {
    let Some(name) = q
        .get("database")
        .map(|s| s.trim().to_string())
        .filter(|s| valid_db_name(s))
    else {
        return crate::core::error::CarbonError::bad_request("valid ?database= name required")
            .into_response();
    };
    let sql = match collect_capped(body, MAX_RESTORE_BYTES).await {
        Ok(s) => s,
        Err(e) => {
            return crate::core::error::CarbonError::new(StatusCode::PAYLOAD_TOO_LARGE, e)
                .into_response()
        }
    };
    match restore_database_from_bytes(&id, &name, &sql).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err((code, msg)) => crate::core::error::CarbonError::new(code, msg).into_response(),
    }
}
